//! Classes as values: the reads that give them, the function that builds an
//! object for a call of one, and the calls of a class that a variable, a
//! container or a call result holds.

use std::rc::Rc;

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprCall, ExprName};
use ruff_text_size::Ranged;

use super::classes::{self, ClassGuard};
use super::dispatch::{Callee, Passed, Selector};
use super::expr::{self, Typed};
use super::functions::boundary;
use super::operands::Operand;
use super::projection::Consumption;
use super::{Emitter, Shared, stmt};
use crate::analysis::{
    self,
    aliases::InferredType,
    classes::{Lookup, Role, specializes},
    dunder::Dunder,
};
use crate::hir::resolve::{
    Model,
    classes::{self as resolve_classes, BuiltinClass},
};
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // The class value that `name` reads where it names a class rather than a
    // variable.
    pub(super) fn class_reference(&mut self, name: &ExprName) -> Result<Option<Typed>> {
        if self.names_class_parameter(name) {
            let class = self.class.expect("a class method runs for a class");
            self.call_later([class], name);
            return Ok(Some((program_class(class), RustType::Class)));
        }
        // A variable made of `cls` can still hold the class.
        let parsed = &self.program.modules[self.module].parsed;
        if let Some((parameter, class)) = self.class_parameter.as_ref().zip(self.class)
            && analysis::can_read_parameter(
                &self.model,
                parsed,
                name,
                &ruff_python_ast::Identifier::new(parameter.name.clone(), parameter.range),
            )
        {
            self.call_later([class], name);
        }
        self.class_expr_value(&Expr::Name(name.clone()))
    }

    // The class value that `expr` names where it names a class of the program,
    // a built-in class or a built-in exception, rather than a variable.
    pub(super) fn class_expr_value(&mut self, expr: &Expr) -> Result<Option<Typed>> {
        if let Some(class) = builtin_class(&self.model, expr) {
            self.builtin_called_later(self.module, expr, expr);
            return Ok(Some((class, RustType::Class)));
        }
        let poisoned = matches!(expr, Expr::Name(name) if self.poisoned.contains(name.id.as_str()));
        if poisoned || !self.program.names_class_statically(self.module, expr) {
            return Ok(None);
        }
        if let Some((module, builtin)) = self.program.aliased_builtin(self.module, expr) {
            let model = &self.program.modules[module].model;
            let class = builtin_class(model, builtin).expect("the alias names a built-in class");
            self.builtin_called_later(module, builtin, expr);
            let guard = self.alias_guard(expr)?;
            return Ok(Some((quote!({ #guard #class }), RustType::Class)));
        }
        let Some((class, true)) = self.class_of(expr)? else {
            return Ok(None);
        };
        let guard = match self.class_guard(expr, "reading")? {
            ClassGuard::Declared(guard) => guard,
            ClassGuard::Undeclared => {
                return self.undeclared_class(expr, RustType::Class).map(Some);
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
    pub(super) fn alias_guard(&mut self, expr: &Expr) -> Result<Option<TokenStream>> {
        match expr {
            Expr::Name(name) => self.guard(name),
            Expr::Attribute(attr) => self.attribute_checks(attr).map(Some),
            _ => Ok(None),
        }
    }

    // Report whether `name` is the `cls` of the class method being emitted,
    // which means the class whose copy of the method this is.
    fn names_class_parameter(&self, name: &ExprName) -> bool {
        let parsed = &self.program.modules[self.module].parsed;
        self.class_parameter.as_ref().is_some_and(|parameter| {
            analysis::names_parameter(&self.model, parsed, name, parameter.range)
        })
    }

    // Report whether `expr` gives a class that only a run of the program
    // decides, because a variable, a container or a call result holds it.
    pub(super) fn held_class(&self, expr: &Expr) -> bool {
        // A call of an alias of a built-in class goes through its value.
        let named = specializes(&self.model, expr)
            || self.builtin_function(expr)
            || self.names_class_statically(expr)
                && self.program.aliased_builtin(self.module, expr).is_none();
        !named && matches!(self.ty(expr), Ok(RustType::Class))
    }

    // Report whether `expr` names a class that the emitter knows.
    pub(super) fn names_class_statically(&self, expr: &Expr) -> bool {
        matches!(expr, Expr::Name(name) if self.names_class_parameter(name))
            || builtin_class(&self.model, expr).is_some()
            || self.program.names_class_statically(self.module, expr)
    }

    // The classes that `expr`, which holds one, can hold.
    pub(super) fn held_classes(&self, expr: &Expr) -> Option<Vec<usize>> {
        if !self.held_class(expr) {
            return None;
        }
        let ty = expr.inferred_type(&self.model)?;
        self.classes
            .held(&self.program.classes, &self.model, ty, self.class)
    }

    // The class that `expr` holds, for a use that does not call it.
    pub(super) fn inspected(&mut self, expr: &Expr) -> Result<TokenStream> {
        self.only_inspects([expr]);
        let value = self.borrowed(expr)?;
        self.converted(value, RustType::Class, expr.start())
    }

    // Read the attribute `name` of the class at `class`, one of `classes`.
    pub(super) fn read_through_class(
        &mut self,
        node: &impl Ranged,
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
        node: &impl Ranged,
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
        call: &ExprCall,
        attr: &ExprAttribute,
        classes: &[usize],
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let name = self.classes.mangled(self.defining, &attr.attr);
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
                let class = self.inspected(&attr.value)?;
                let guard = (!self.stable(&attr.value)).then(|| quote!(let _ = #class;));
                return self
                    .unbound_call(call, guard, classes[0], &name, inferred)
                    .map(Some);
            }
            let Some(sig) = self.method_signature(owner, class, &name, role) else {
                return self.undeclared_class(call, inferred).map(Some);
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
        let class = self.inspected(&attr.value)?;
        let object = (attr.value.as_ref(), (class, Selector::Class(classes)));
        if targets.len() < classes.len() {
            return self.call_decorated(call, &name, object, inferred).map(Some);
        }
        let label = classes::original(&targets[0].sig.name).to_owned();
        self.invoke_dispatched(call, &label, object, &targets)
            .map(Some)
    }

    // Note that code can call each of `classes` through the value that `at`
    // gives, unless the code around it cannot.
    pub(super) fn call_later(
        &mut self,
        classes: impl IntoIterator<Item = usize>,
        at: &impl Ranged,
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

    // Note the same for the built-in class that `name` names in the module at
    // `module`. A call of `type` gives any class, which code can call in turn.
    fn builtin_called_later(&mut self, module: usize, name: &Expr, at: &impl Ranged) {
        let model = &self.program.modules[module].model;
        if analysis::builtin(model, name, "type") {
            self.type_called_later(at);
        } else if analysis::builtin_class(model, name) == Some("Dict") {
            self.dict_called_later(at);
        }
    }

    fn type_called_later(&mut self, at: &impl Ranged) {
        self.dict_called_later(at);
        self.call_later(0..self.classes.entries.len(), at);
    }

    // Emit a call of `type` with one argument, whose class code can call.
    pub(super) fn class_of_value(&mut self, call: &impl Ranged, arg: &Operand) -> Result<Typed> {
        if let Operand::Expr(expr) = arg {
            self.check_origin(expr)?;
        }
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
                .map_or_default(|receivers| self.program.classes.concrete(receivers)),
        }
    }

    // Note that no call reaches a class through the values of `exprs`, or
    // through the items of those that are displays.
    pub(super) fn only_inspects<'e>(&mut self, exprs: impl IntoIterator<Item = &'e Expr>) {
        for expr in exprs {
            Rc::make_mut(&mut self.uncalled).insert(expr.range());
            if let Expr::Tuple(_) | Expr::List(_) | Expr::Set(_) = expr {
                let items = match expr {
                    Expr::Tuple(tuple) => &tuple.elts,
                    Expr::List(list) => &list.elts,
                    Expr::Set(set) => &set.elts,
                    _ => unreachable!("a display"),
                };
                self.only_inspects(items);
            }
        }
    }

    // Emit the function that makes an object of `class` from tagged arguments,
    // as a call of the class through a value passes them.
    pub(super) fn constructor(&mut self, class: usize) -> Result<TokenStream> {
        let statement = self.classes.entries[class].statement;
        let (name, at) = (statement.name.as_str(), statement.name.start());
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
        let object = expr::boxed((quote!(object), self.program.classes.exact(class)));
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
    pub(super) fn call_held_class(&mut self, call: &ExprCall, inferred: RustType) -> Result<Typed> {
        // An item typed `Callable` that ty narrows to a class gives a function,
        // which a call uses in the same way.
        let class = match self.borrowed(&call.func)? {
            (code, RustType::Class | RustType::Function) => code,
            value => self.converted(value, RustType::Class, call.func.start())?,
        };
        let passing = self.passing(call)?;
        expr::checked(passing.evaluated(&class), boundary(inferred))
    }
}

// The value of a class of the program.
pub(super) fn program_class(class: usize) -> TokenStream {
    let description = classes::description(class);
    quote!(rt::Class::Program(&#description))
}

// The value of the built-in class that `expr` names, in the module of `model`.
fn builtin_class(model: &Model, expr: &Expr) -> Option<TokenStream> {
    match resolve_classes::builtin_class(model, expr)? {
        BuiltinClass::Builtin(class) => {
            let class = format_ident!("{class}");
            Some(quote!(rt::Class::#class))
        }
        BuiltinClass::Exception(kind) => {
            let kind = format_ident!("{kind}");
            Some(quote!(rt::Class::Program(rt::ExceptionKind::#kind.class())))
        }
    }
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
    classes: &analysis::classes::Classes,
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
