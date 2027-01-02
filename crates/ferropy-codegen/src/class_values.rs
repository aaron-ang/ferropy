//! Classes as values: the reads that give them, the function that builds an
//! object for a call of one, and the calls of a class that a variable, a
//! container or a call result holds.

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::classes::{self, ClassGuard};
use super::dispatch::{Callee, Passed, Selector};
use super::expr::{self, Typed};
use super::functions::boundary;
use super::operands::{CallSite, Operand};
use super::projection::Consumption;
use super::{Emitter, Shared, stmt};
use ferropy_hir::dunder::Dunder;
use ferropy_hir::metadata::ClassTable as Classes;
use ferropy_hir::query::{HirLookup as Lookup, Role};
use ferropy_hir::rust_type::RustType;
use ferropy_hir::span::Spanned;

impl Emitter<'_> {
    // The class value that `name` reads where it names a class rather than a
    // variable.
    pub(super) fn class_reference(&mut self, name: &Operand) -> Result<Option<Typed>> {
        if self.names_class_parameter_operand(name) {
            let class = self.class.expect("a class method runs for a class");
            self.call_later([class], name);
            return Ok(Some((program_class(class), RustType::Class)));
        }
        // A variable made of `cls` can still hold the class.
        if let Some(class) = self.class
            && self.can_read_class_parameter_operand(name)
        {
            self.call_later([class], name);
        }
        self.class_expr_value(name)
    }

    // The class value that `expr` names where it names a class of the program,
    // a built-in class or a built-in exception, rather than a variable.
    pub(super) fn class_expr_value(&mut self, expr: &Operand) -> Result<Option<Typed>> {
        if let Some((class, kind)) = self.builtin_class_operand(expr) {
            self.note_builtin_class(kind, expr);
            return Ok(Some((class, RustType::Class)));
        }
        if self.is_poisoned_name_operand(expr) || !self.program_names_class_statically(expr) {
            return Ok(None);
        }
        if let Some((class, kind)) = self.aliased_builtin_class_operand(expr) {
            self.note_builtin_class(kind, expr);
            let guard = self.alias_guard(expr)?;
            return Ok(Some((quote!({ #guard #class }), RustType::Class)));
        }
        let Some((class, true)) = self.class_of_operand(expr)? else {
            return Ok(None);
        };
        let guard = match self.class_guard_operand(expr, "reading")? {
            ClassGuard::Declared(guard) => guard,
            ClassGuard::Undeclared => {
                return self
                    .undeclared_class_value_operand(expr, RustType::Class)
                    .map(Some);
            }
        };
        self.call_later([class], expr);
        let class = program_class(class);
        let value = match guard {
            Some(guard) => quote!({ #guard #class }),
            None => class,
        };
        Ok(Some((value, RustType::Class)))
    }

    // The check that `expr`, an alias of a built-in class, is assigned.
    pub(super) fn alias_guard(&mut self, expr: &Operand) -> Result<Option<TokenStream>> {
        self.alias_guard_operand(expr)
    }

    // Report whether `expr` gives a class that only a run of the program
    // decides, because a variable, a container or a call result holds it.
    pub(super) fn held_class(&self, expr: &Operand) -> bool {
        // A call of an alias of a built-in class goes through its value.
        let named = self.specializes_operand(expr)
            || self.builtin_function_operand(expr)
            || self.names_class_statically(expr) && !self.has_aliased_builtin_operand(expr);
        !named && matches!(self.operand_type(expr), Ok(RustType::Class))
    }

    // Report whether `expr` names a class that the emitter knows.
    pub(super) fn names_class_statically(&self, expr: &Operand) -> bool {
        self.names_class_parameter_operand(expr)
            || self.builtin_class_operand(expr).is_some()
            || self.program_names_class_statically(expr)
    }

    // The classes that `expr`, which holds one, can hold.
    pub(super) fn held_classes(&self, expr: &Operand) -> Option<Vec<usize>> {
        if !self.held_class(expr) {
            return None;
        }
        self.held_classes_operand(expr)
    }

    // The class that `expr` holds, for a use that does not call it.
    pub(super) fn inspected(&mut self, expr: &Operand) -> Result<TokenStream> {
        self.only_inspects_operand(expr);
        let value = self.borrowed_operand(expr)?;
        self.converted(value, RustType::Class, expr.start())
    }

    // Read the attribute `name` of the class at `class`, one of `classes`.
    pub(super) fn read_through_class(
        &mut self,
        node: &impl Spanned,
        (class, classes): (&TokenStream, &[usize]),
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let read = self.select(
            node.start(),
            class,
            Selector::Class(classes),
            |scope, concrete, _| {
                scope.read_class(node, concrete, name, narrowed, Consumption::Tagged)
            },
        )?;
        classes::narrow(read, narrowed, consumption)
    }

    // Set the attribute `name` of the class at `class`, one of `classes`.
    pub(super) fn write_through_class(
        &mut self,
        node: &impl Spanned,
        (class, classes): (&TokenStream, &[usize]),
        name: &str,
        (value, ty): Typed,
    ) -> Result<()> {
        Self::storable(node, ty)?;
        let (code, _) = self.select(
            node.start(),
            class,
            Selector::Class(classes),
            |scope, concrete, _| {
                let written = (quote!(written.clone()), ty);
                let block =
                    scope.capture(|scope| scope.write_class(node, concrete, name, written))?;
                Ok((quote!({ #block }), RustType::None))
            },
        )?;
        let (value, code) = (stmt::ungroup(value), stmt::ungroup(code));
        self.push(quote!({ let written = #value; #code; }));
        Ok(())
    }

    // Call the function `attr` of the class that its value holds, one of
    // `classes`. Return `None` when each of them holds the function as a value.
    pub(super) fn call_through_class(
        &mut self,
        call: CallSite<'_>,
        receiver: &Operand,
        attr_name: &str,
        classes: &[usize],
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let name = self.classes.mangled(self.defining, attr_name);
        let mut targets = Vec::new();
        let mut held = 0;
        for &class in classes {
            let Lookup::Function { owner, role, .. } = self.classes.lookup(class, &name) else {
                held += 1;
                continue;
            };
            if self.classes.is_dynamic_method(owner, role, &name) {
                continue;
            }
            if role == Role::Method {
                // The gate accepts the call only if every class has this method.
                let class = self.inspected(receiver)?;
                let guard = (!self.stable_operand(receiver)).then(|| quote!(let _ = #class;));
                return self
                    .unbound_call_site(call, guard, classes[0], &name, inferred)
                    .map(Some);
            }
            let Some(sig) = self.method_signature(owner, class, &name, role) else {
                return self.undeclared_class(&call, inferred).map(Some);
            };
            targets.push(Callee {
                class,
                sig,
                passed: Passed::Unused,
            });
        }
        if held == classes.len() {
            return Ok(None);
        }
        let class = self.inspected(receiver)?;
        let selector = Selector::Class(classes);
        if targets.len() < classes.len() {
            return self
                .call_decorated_site(call, &name, receiver, class, selector, inferred)
                .map(Some);
        }
        let label = classes::original(&targets[0].sig.name).to_owned();
        self.invoke_dispatched_site(call, &label, receiver, class, selector, &targets)
            .map(Some)
    }

    // Note that code can call each of `classes` through the value that `at`
    // gives, unless the code around it cannot.
    pub(super) fn call_later(
        &mut self,
        classes: impl IntoIterator<Item = usize>,
        at: &impl Spanned,
    ) {
        if self.uncalled.contains(&at.range()) {
            return;
        }
        for class in classes {
            if self.shared.constructed.insert(class) {
                self.shared.retry = true;
            }
        }
    }

    fn note_builtin_class(&mut self, kind: BuiltinClassAction, at: &impl Spanned) {
        match kind {
            BuiltinClassAction::Type => self.type_called_later(at),
            BuiltinClassAction::Dict => self.dict_called_later(at),
            BuiltinClassAction::Other => {}
        }
    }

    fn type_called_later(&mut self, at: &impl Spanned) {
        self.dict_called_later(at);
        self.call_later(0..self.classes.entries.len(), at);
    }

    // Emit a call of `type` with one argument, whose class code can call.
    pub(super) fn class_of_value(&mut self, call: &impl Spanned, arg: &Operand) -> Result<Typed> {
        self.check_origin_operand(arg)?;
        let ty = self.operand_type(arg)?;
        let held = if let RustType::Optional(held) = ty {
            *held
        } else {
            ty
        };
        match held {
            // The class of a class is `type`.
            RustType::Class | RustType::Value => self.type_called_later(call),
            RustType::Dict | RustType::Iterable => self.dict_called_later(call),
            _ => self.call_later(self.possible_classes(held), call),
        }
        let value = self.tagged_operand(arg)?;
        Ok((quote!(#value.class_of()), RustType::Class))
    }

    // The classes of the program that `type` can give for a value of type `ty`.
    pub(super) fn possible_classes(&self, ty: RustType) -> Vec<usize> {
        let all = 0..self.classes.entries.len();
        match ty {
            RustType::Optional(inner) => self.possible_classes(*inner),
            // An iterator may be an object of the program.
            RustType::Value | RustType::Generator => all.collect(),
            RustType::Exception => all
                .filter(|&class| !self.classes.exceptions(class).is_empty())
                .collect(),
            _ => ty
                .receivers()
                .map_or_default(|receivers| self.classes.concrete(receivers)),
        }
    }

    // Emit the function that makes an object of `class` from tagged arguments,
    // as a call of the class through a value passes them.
    pub(super) fn constructor(&mut self, class: usize) -> Result<TokenStream> {
        let entry = &self.classes.entries[class];
        let (name, at) = (entry.name.as_str(), entry.name_range.start());
        let new = classes::new(class);
        let init = self.classes.lookup(class, Dunder::Init.into());
        let body = match init {
            _ if self.classes.entries[class].enumeration.is_some() => {
                let found = self.found_by_value(class, &quote!(value));
                quote! {
                    let [value] = rt::function::exact(#name, ["value"], arguments)?;
                    let object = #found;
                }
            }
            Lookup::Function { owner, role, .. } => {
                let Some(sig) = self.method_signature(owner, class, Dunder::Init.into(), role)
                else {
                    return Ok(TokenStream::new());
                };
                let (bindings, call) = self.initialize_tagged(sig, name, class, at)?;
                let arguments = if self.classes.is_group(class) {
                    let is_exception_group = self.classes.is_exception_group(class);
                    Some(quote! {
                        object.group.initialize(
                            &object.raisable,
                            #is_exception_group,
                            arguments.positional(),
                        )?;
                    })
                } else {
                    self.keeps_arguments(class).then(
                        || quote!(object.raisable.set_args(PyTuple::new(arguments.positional()));),
                    )
                };
                quote! {
                    let object = #new;
                    #arguments
                    #bindings
                    #call;
                }
            }
            Lookup::Exception(builtin) => {
                let kind = format_ident!("{builtin}");
                if self.classes.is_group(class) {
                    let is_exception_group = self.classes.is_exception_group(class);
                    quote! {
                        let arguments = rt::ExceptionKind::#kind.arguments(#name, &arguments)?;
                        let object = #new;
                        object.group.initialize(&object.raisable, #is_exception_group, arguments)?;
                    }
                } else {
                    quote! {
                        let arguments = rt::ExceptionKind::#kind.arguments(#name, &arguments)?;
                        let object = #new;
                        object.raisable.initialize(rt::ExceptionKind::#kind, arguments);
                    }
                }
            }
            _ => quote! {
                let [] = rt::function::exact(#name, [], arguments)?;
                let object = #new;
            },
        };
        let object = expr::boxed((quote!(object), self.classes.exact(class)));
        let id = constructor_id(class);
        let visibility = self.shared.visibility(self.module);
        if let Some(meta) = self.classes.metaclass(class)
            && let Lookup::Function { owner, role, .. } =
                self.classes.lookup(meta, Dunder::Call.into())
        {
            let Some(sig) = self.method_signature(owner, meta, Dunder::Call.into(), role) else {
                return Ok(TokenStream::new());
            };
            let plain_id = type_constructor_id(class);
            let (bindings, call) = self.meta_call_tagged(sig, name, class, at)?;
            return Ok(quote! {
                #visibility fn #plain_id(arguments: rt::function::Passed<'_>) -> rt::Result<Value> {
                    #body
                    Ok(#object)
                }
                #visibility fn #id(arguments: rt::function::Passed<'_>) -> rt::Result<Value> {
                    #bindings
                    Ok(#call)
                }
            });
        }
        Ok(quote! {
            #visibility fn #id(arguments: rt::function::Passed<'_>) -> rt::Result<Value> {
                #body
                Ok(#object)
            }
        })
    }

    // Call the class that the callee of `call` holds.
    pub(super) fn call_held_class(
        &mut self,
        call: CallSite<'_>,
        func: &Operand,
        inferred: RustType,
    ) -> Result<Typed> {
        // An item typed `Callable` that ty narrows to a class gives a function,
        // which a call uses in the same way.
        let class = match self.borrowed_operand(func)? {
            (code, RustType::Class | RustType::Function) => code,
            value => self.converted(value, RustType::Class, func.start())?,
        };
        let passing = self.passing_site(call)?;
        expr::checked(passing.evaluated(&class), boundary(inferred))
    }
}

#[derive(Clone, Copy)]
pub(super) enum BuiltinClassAction {
    Type,
    Dict,
    Other,
}

// The value of a class of the program.
pub(super) fn program_class(class: usize) -> TokenStream {
    let description = classes::description(class);
    quote!(rt::Class::Program(&#description))
}

// The function that makes an object of `class`, in the module at `module`, if
// the program can call the class through a value.
pub(super) fn constructor_path(shared: &Shared, module: usize, class: usize) -> TokenStream {
    if !shared.constructed.contains(&class) {
        return quote!(None);
    }
    let path = shared.path(module, &constructor_id(class));
    quote!(Some(#path))
}

// The name of the function that makes an object of `class`.
pub(super) fn constructor_id(class: usize) -> Ident {
    format_ident!("construct{class}")
}

// The function that makes an object of `class` bypassing a metaclass's
// `__call__`, if `class`'s metaclass defines `__call__`.
pub(super) fn type_constructor_path(
    shared: &Shared,
    classes: &Classes,
    module: usize,
    class: usize,
) -> TokenStream {
    let has_meta_call = classes.metaclass(class).is_some_and(|meta| {
        matches!(
            classes.lookup(meta, Dunder::Call.into()),
            Lookup::Function { .. }
        )
    });
    if !shared.constructed.contains(&class) || !has_meta_call {
        return quote!(None);
    }
    let path = shared.path(module, &type_constructor_id(class));
    quote!(Some(#path))
}

pub(super) fn type_constructor_id(class: usize) -> Ident {
    format_ident!("type_construct{class}")
}
