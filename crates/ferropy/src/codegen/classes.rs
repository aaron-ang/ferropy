//! Emit the program's classes: a Rust struct for the attributes of each
//! class's instances, and the code that builds, reads and changes objects.
//!
//! The values a class body binds are module state of the class's module,
//! under names that no Python name can spell. Methods are functions like
//! any other, which take the instance first.

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprName, Stmt, StmtAugAssign, StmtClassDef, StmtFunctionDef,
};
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::{HasType, types::Type};

use super::{
    Crate, Emitter, Shared, Signature, Unsupported, comparisons,
    expr::{self, Typed},
    functions::Receiver,
    imports,
    module::{identifiers, runtime_imports},
    operands::Operand,
    projection::Consumption,
    stmt::{self, Source},
};
use crate::analysis::{
    self,
    classes::{Classes, Lookup, MemberKind, Role},
    ownership::Operations,
};
use crate::program::Program;
use crate::rust_type::RustType;

// The path of the struct that holds the attributes of a class's instances.
pub(super) fn path(class: usize) -> TokenStream {
    let id = format_ident!("C{class}");
    quote!(crate::classes::#id)
}

pub(super) fn description(class: usize) -> TokenStream {
    let id = format_ident!("D{class}");
    quote!(crate::classes::#id)
}

// The key of a function in the body of the class `class`, whose signature
// the class's module holds. Each accessor of a property has its own.
pub(super) fn method_key(class: &str, name: &str, role: Role) -> String {
    match role {
        Role::Setter => format!("{class}.{name}.setter"),
        Role::Deleter => format!("{class}.{name}.deleter"),
        _ => format!("{class}.{name}"),
    }
}

// Emit the module that holds the struct of each class.
pub(super) fn define(program: &Program, classes: &Classes, shared: &Shared) -> TokenStream {
    if classes.classes.is_empty() {
        return TokenStream::new();
    }
    let mut items = TokenStream::new();
    for (index, class) in classes.classes.iter().enumerate() {
        let mut attributes: Vec<_> = shared
            .attributes
            .iter()
            .filter(|((owner, _), _)| *owner == index)
            .map(|((_, name), (slot, ty))| (*slot, name, *ty))
            .collect();
        attributes.sort_by_key(|(slot, ..)| *slot);
        let fields = attributes.iter().map(|(slot, name, ty)| {
            let (id, name) = (format_ident!("a{slot}"), format!(" {name}"));
            quote!(#[doc = #name] pub(crate) #id: rt::Attribute<#ty>)
        });
        // Values release in the order they are popped, last first.
        let released: Vec<_> = attributes
            .iter()
            .rev()
            .filter(|(.., ty)| nests(*ty))
            .map(|(slot, ..)| format_ident!("a{slot}"))
            .collect();
        let release = (!released.is_empty()).then(|| {
            quote! {
                fn release(&self, values: &mut Vec<Value>) {
                    #(self.#released.release(values);)*
                }
            }
        });
        let finalizer = classes.finalizer(index).and_then(|(owner, _)| {
            let owner = &classes.classes[owner];
            let key = method_key(&owner.statement.name, "__del__", Role::Method);
            shared.signatures[owner.module].get(&key)
        });
        let finalize = finalizer.map(|sig| {
            let id = if sig.module == 0 && shared.kind == Crate::Binary {
                let id = sig.id();
                quote!(crate::#id)
            } else {
                sig.path(usize::MAX, false)
            };
            let object = if sig.borrowed[0] {
                quote!(object)
            } else {
                quote!(object.clone())
            };
            quote! {
                fn finalizer(&self) -> Option<&rt::Finalizer> {
                    Some(&self.finalizer)
                }
                fn finalize(object: &rt::Object<Self>) -> rt::Result<()> {
                    #id(#object)
                }
            }
        });
        let finalizer = finalizer.map(|_| quote!(finalizer: rt::Finalizer,));
        let (id, description) = (format_ident!("C{index}"), format_ident!("D{index}"));
        let name = class.statement.name.as_str();
        let module = &program.modules[class.module].name;
        let doc = format!(" `{module}.{name}`");
        items.extend(quote! {
            pub(crate) static #description: rt::Description = rt::Description {
                name: #name,
                module: #module,
            };
            #[doc = #doc]
            #[derive(Default)]
            pub(crate) struct #id { #(#fields,)* #finalizer }
            impl rt::Instance for #id {
                const CLASS: &'static rt::Description = &#description;
                #release
                #finalize
            }
        });
    }
    let imports = runtime_imports(&identifiers(&items));
    quote!(mod classes { #imports #items })
}

// Report whether a value of type `ty` can hold objects, so that dropping it
// can recurse or run a `__del__`.
pub(super) fn nests(ty: RustType) -> bool {
    match ty {
        RustType::Optional(inner) => nests(*inner),
        RustType::String | RustType::None => false,
        ty => !ty.is_numeric(),
    }
}

// The check that a class the code names is bound, if it needs one.
pub(super) enum ClassGuard {
    Declared(Option<TokenStream>),
    // The class is in a rejected program, which reported it.
    Undeclared,
}

impl Emitter<'_, '_> {
    // The class of the program that `expr` is an instance of, or that it
    // names when the flag is set.
    pub(super) fn class_of(&self, expr: &Expr) -> Result<Option<(usize, bool)>> {
        let ty = expr
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(expr.start())))?;
        Ok(self.classes.exact(&self.model, ty, self.class))
    }

    // Report whether `name` stands in the class that it names.
    pub(super) fn enclosed(&self, name: &ExprName) -> bool {
        self.class_body.is_none() && self.names_class(self.class, name)
    }

    // Report whether `name` means the class that the class body being
    // emitted defines, which is not bound yet.
    pub(super) fn unbound(&self, name: &ExprName) -> bool {
        self.names_class(self.class_body, name)
    }

    fn names_class(&self, class: Option<usize>, name: &ExprName) -> bool {
        class.is_some_and(|class| {
            let class = &self.classes.classes[class];
            class.module == self.module
                && class.statement.name.as_str() == name.id.as_str()
                && class.statement.range().contains_range(name.range())
        })
    }

    // A class that did not declare is in a rejected program, which reported
    // it. Go on with ty's type.
    fn undeclared_class(&self, node: &impl Ranged, inferred: RustType) -> Result<Typed> {
        if self.shared.rejected() {
            return Ok((quote!(unreachable!()), inferred));
        }
        bail!("{}: undeclared class", self.location(node.start()))
    }

    // Find the check for the class `expr` names. `cls` always holds a class.
    pub(super) fn class_guard(&mut self, expr: &Expr, verb: &str) -> Result<ClassGuard> {
        if matches!(expr.inferred_type(&self.model), Some(Type::SubclassOf(_))) {
            return Ok(ClassGuard::Declared(None));
        }
        let Some((class, true)) = self.class_of(expr)? else {
            bail!("{}: not a class", self.location(expr.start()));
        };
        let class = &self.classes.classes[class];
        let declared = &self.shared.signatures;
        let name = class.statement.name.as_str();
        let known = match declared.get(class.module) {
            Some(functions) => functions.contains_key(name),
            None => self.functions.contains_key(name),
        };
        if !known && self.shared.rejected() {
            return Ok(ClassGuard::Undeclared);
        }
        let found = match expr {
            Expr::Name(name) => self.named_function(name, name, verb)?,
            Expr::Attribute(attr) => self.module_attribute_function(attr, attr, verb)?,
            _ => None,
        };
        Ok(found.map_or(ClassGuard::Undeclared, |(_, guard)| {
            ClassGuard::Declared(guard)
        }))
    }

    fn method_signature(&self, class: usize, name: &str, role: Role) -> Option<Signature> {
        let class = &self.classes.classes[class];
        let key = method_key(&class.statement.name, name, role);
        if class.module == self.module {
            self.functions.get(&key).cloned()
        } else {
            self.shared.signatures[class.module].get(&key).cloned()
        }
    }

    // Emit a call that builds an object or calls a method the program
    // defines, or return `None` for any other call.
    pub(super) fn class_call(
        &mut self,
        call: &ExprCall,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        if let Some((class, true)) = self.class_of(&call.func)? {
            let ClassGuard::Declared(guard) = self.class_guard(&call.func, "calling")? else {
                return self.undeclared_class(call, inferred).map(Some);
            };
            let object = self.construct(call, class, inferred)?;
            return Ok(Some(imports::guarded(guard, object)));
        }
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return Ok(None);
        };
        let Some((class, on_class)) = self.class_of(&attr.value)? else {
            return Ok(None);
        };
        let name = self.classes.mangled(self.class, &attr.attr);
        let sig = match self.classes.lookup(class, &name) {
            Lookup::Function { owner, role, .. } => self
                .method_signature(owner, &name, role)
                .map(|sig| (sig, role)),
            _ => None,
        };
        let Some((sig, role)) = sig else {
            return self.undeclared_class(call, inferred).map(Some);
        };
        let label = sig.name.clone();
        if role == Role::Method && !on_class {
            let receiver = Receiver::Object(&attr.value);
            return self.invoke_on(call, sig, &label, receiver).map(Some);
        }
        let guard = if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(&attr.value, "reading")? else {
                return self.undeclared_class(call, inferred).map(Some);
            };
            guard
        } else {
            self.evaluated(&attr.value)?
        };
        let called = self.invoke(call, sig, &label)?;
        Ok(Some(imports::guarded(guard, called)))
    }

    // The statement that evaluates `expr` for its effects, if it has any.
    fn evaluated(&mut self, expr: &Expr) -> Result<Option<TokenStream>> {
        if self.stable(expr) {
            return Ok(None);
        }
        let (value, _) = self.expr(expr)?;
        Ok(Some(quote!(#value;)))
    }

    fn construct(&mut self, call: &ExprCall, class: usize, inferred: RustType) -> Result<Typed> {
        let (owner, role) = match self.classes.lookup(class, "__init__") {
            Lookup::Function { owner, role, .. } => (owner, role),
            Lookup::Instance if call.arguments.is_empty() => {
                return Ok((new(class), self.program.classes.object(class)));
            }
            Lookup::Instance => {
                let name = self.classes.classes[class].statement.name.as_str();
                let Some(checks) = self.pass_nothing(call, name, 0)? else {
                    return self.undeclared_class(call, inferred);
                };
                let object = (new(class), self.program.classes.object(class));
                return Ok(imports::guarded(Some(checks), object));
            }
            _ => return self.undeclared_class(call, inferred),
        };
        let Some(sig) = self.method_signature(owner, "__init__", role) else {
            return self.undeclared_class(call, inferred);
        };
        let label = self.classes.classes[class].statement.name.to_string();
        self.invoke_on(call, sig, &label, Receiver::New(class))
    }

    // An object whose attributes or methods the code uses. A local that
    // holds `None` too gives a reference, which spares a copy of the handle.
    pub(super) fn object(&mut self, expr: &Expr) -> Result<Typed> {
        let narrowed = self.ty(expr)?;
        if !matches!(narrowed, RustType::Object(_)) {
            bail!("{}: expected an object", self.location(expr.start()));
        }
        if let Expr::Name(name) = expr
            && let Some((place, RustType::Optional(inner))) = self.stored(name)
            && *inner == narrowed
        {
            return Ok((quote!(#place.as_ref().unwrap()), narrowed));
        }
        self.borrowed(expr)
    }

    // The storage of an attribute of the instances of `class`, widened to
    // also hold `ty`, with the field that holds it.
    fn attribute_storage(&mut self, class: usize, name: &str, ty: RustType) -> (Ident, RustType) {
        let count = self
            .shared
            .attributes
            .keys()
            .filter(|(owner, _)| *owner == class)
            .count();
        let shared = &mut *self.shared;
        let entry = shared
            .attributes
            .entry((class, name.to_owned()))
            .or_insert((count, ty));
        let joined = entry.1.join(ty);
        if joined != entry.1 {
            entry.1 = joined;
            shared.retry = true;
        }
        (format_ident!("a{}", entry.0), joined)
    }

    // The path and storage of the value that the body of `class` gives
    // `name`, widened to also hold `ty`.
    fn class_value(&mut self, class: usize, name: &str, ty: RustType) -> Typed {
        let class = &self.classes.classes[class];
        let key = format!("{}.{name}", class.statement.name);
        let (path, _) = self.global(class.module, &key, ty);
        let storage = self.widen_global(class.module, &key, ty);
        (path, storage)
    }

    // Read the attribute `name` of an instance of `class` at `receiver`, or
    // of the class itself without one.
    fn read_member(
        &mut self,
        node: &impl Ranged,
        class: usize,
        name: &str,
        receiver: Option<&TokenStream>,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let description = description(class);
        let stored = match (self.classes.lookup(class, name), receiver) {
            (Lookup::Instance, Some(receiver)) => {
                let (id, storage) = self.attribute_storage(class, name, narrowed);
                (quote!(#receiver.#id.get(&#description, #name)?), storage)
            }
            (Lookup::Value { owner, instance }, receiver) => {
                let (path, storage) = self.class_value(owner, name, narrowed);
                if let Some(receiver) = receiver.filter(|_| instance) {
                    let (id, storage) = self.attribute_storage(class, name, storage);
                    let (path, _) = self.class_value(owner, name, storage);
                    (quote!(#receiver.#id.or_class(&#path)), storage)
                } else {
                    (quote!(rt::Global::get(&#path)), storage)
                }
            }
            (Lookup::Property { owner }, Some(receiver)) => {
                let Some(sig) = self.method_signature(owner, name, Role::Getter) else {
                    return self.undeclared_class(node, narrowed);
                };
                return self.accessor(node.start(), sig, receiver, class, None);
            }
            _ => return self.undeclared_class(node, narrowed),
        };
        narrow(stored, narrowed, consumption)
    }

    // Call an accessor of a property with the instance at `receiver`.
    fn accessor(
        &mut self,
        at: TextSize,
        sig: Signature,
        receiver: &TokenStream,
        class: usize,
        value: Option<Typed>,
    ) -> Result<Typed> {
        let object = if sig.borrowed[0] {
            receiver.clone()
        } else {
            quote!(#receiver.clone())
        };
        let object = (object, self.program.classes.object(class));
        let arguments: Vec<_> = [Some(object), value]
            .into_iter()
            .flatten()
            .map(|value| Some((at, value)))
            .collect();
        let count = arguments.len();
        if sig.params.len() != count {
            bail!("{}: accessor with other parameters", self.location(at));
        }
        self.call_copy(sig, arguments, &vec![true; count], &vec![None; count])
    }

    // Read an attribute of an object or a class, or return `None` when
    // `attr` reads neither.
    pub(super) fn member(
        &mut self,
        attr: &ExprAttribute,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Option<Typed>> {
        let Some((class, on_class)) = self.class_of(&attr.value)? else {
            return Ok(None);
        };
        let name = self.classes.mangled(self.class, &attr.attr);
        if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(&attr.value, "reading")? else {
                return self.undeclared_class(attr, narrowed).map(Some);
            };
            let read = self.read_member(attr, class, &name, None, narrowed, consumption)?;
            return Ok(Some(imports::guarded(guard, read)));
        }
        if let Lookup::Value {
            instance: false, ..
        } = self.classes.lookup(class, &name)
        {
            let effects = self.evaluated(&attr.value)?;
            let read = self.read_member(attr, class, &name, None, narrowed, consumption)?;
            return Ok(Some(imports::guarded(effects, read)));
        }
        let (receiver, _) = self.object(&attr.value)?;
        self.read_member(attr, class, &name, Some(&receiver), narrowed, consumption)
            .map(Some)
    }

    // Set the attribute `name` of an instance of `class` at `receiver`, or
    // of the class itself without one.
    fn write_member(
        &mut self,
        node: &impl Ranged,
        class: usize,
        name: &str,
        receiver: Option<&TokenStream>,
        value: Typed,
    ) -> Result<()> {
        if matches!(
            value.1,
            RustType::Callable(_) | RustType::Generator | RustType::Iterable
        ) {
            return Err(Unsupported::error(
                node,
                "unsupported-operation",
                "storing a function or an iterator in an attribute",
                true,
            ));
        }
        let mut lookup = self.classes.lookup(class, name);
        // An instance's own value hides the one its class has.
        if let (Lookup::Value { owner, .. }, Some(_)) = (&lookup, receiver) {
            self.class_value(*owner, name, value.1);
            lookup = Lookup::Instance;
        }
        let code = match (lookup, receiver) {
            (Lookup::Instance, Some(receiver)) => {
                let (id, storage) = self.attribute_storage(class, name, value.1);
                let value = stmt::ungroup(self.converted(value, storage, node.start())?);
                quote!(#receiver.#id.set(#value);)
            }
            (Lookup::Value { owner, .. }, None) => {
                let (path, storage) = self.class_value(owner, name, value.1);
                let value = stmt::ungroup(self.converted(value, storage, node.start())?);
                quote!(rt::Global::store(&#path, #value);)
            }
            (Lookup::Property { owner }, Some(receiver)) => {
                let Some(sig) = self.method_signature(owner, name, Role::Setter) else {
                    self.undeclared_class(node, RustType::None)?;
                    return Ok(());
                };
                let (code, _) = self.accessor(node.start(), sig, receiver, class, Some(value))?;
                quote!(#code;)
            }
            _ => {
                self.undeclared_class(node, RustType::None)?;
                return Ok(());
            }
        };
        self.push(code);
        Ok(())
    }

    // The class and name an attribute target sets, and the instance, unless
    // the target sets the class itself.
    fn target(
        &mut self,
        attr: &ExprAttribute,
    ) -> Result<Option<(usize, String, Option<TokenStream>)>> {
        let Some((class, on_class)) = self.class_of(&attr.value)? else {
            bail!(
                "{}: unsupported assignment target",
                self.location(attr.start())
            );
        };
        let name = self.classes.mangled(self.class, &attr.attr);
        if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(&attr.value, "reading")? else {
                return Ok(None);
            };
            self.push(quote!(#guard));
            return Ok(Some((class, name, None)));
        }
        let (receiver, _) = self.object(&attr.value)?;
        Ok(Some((class, name, Some(receiver))))
    }

    // Assign `value`, which the code before has evaluated, to an attribute.
    pub(super) fn set_attribute(
        &mut self,
        attr: &ExprAttribute,
        value: TokenStream,
        source: Source,
    ) -> Result<()> {
        let value = match source {
            Source::Typed(ty) => (value, ty),
            Source::Boxed => expr::unbox(value, self.ty(attr)?)?,
        };
        let Some((class, name, receiver)) = self.target(attr)? else {
            return Ok(());
        };
        self.write_member(attr, class, &name, receiver.as_ref(), value)
    }

    // Python evaluates the object once, reads the attribute, then evaluates
    // the right side.
    pub(super) fn augment_attribute(
        &mut self,
        assign: &StmtAugAssign,
        attr: &ExprAttribute,
    ) -> Result<()> {
        let block = self.capture(|scope| {
            let Some((class, name, receiver)) = scope.target(attr)? else {
                return Ok(());
            };
            let receiver = receiver.map(|object| {
                let object = if scope.stable(&attr.value) {
                    quote!(#object.clone())
                } else {
                    object
                };
                scope.push({
                    let object = Operations::owned(object);
                    quote!(let target = #object;)
                });
                quote!(target)
            });
            let narrowed = scope.ty(attr)?;
            let place = receiver.as_ref();
            let left =
                scope.read_member(attr, class, &name, place, narrowed, Consumption::Typed)?;
            let right = scope.expr(&assign.value)?;
            let (value, ty) =
                scope.augmented([&assign.target, &assign.value], left, assign.op, right)?;
            let value = stmt::ungroup(value);
            scope.push(quote!(let value = #value;));
            scope.write_member(attr, class, &name, place, (quote!(value), ty))
        })?;
        self.push(quote!({ #block }));
        Ok(())
    }

    pub(super) fn delete_attribute(&mut self, attr: &ExprAttribute) -> Result<()> {
        let Some((class, name, receiver)) = self.target(attr)? else {
            return Ok(());
        };
        let Some(receiver) = receiver else {
            return Err(Unsupported::error(
                attr,
                "unsupported-operation",
                format!("deleting the class attribute `{name}`"),
                false,
            ));
        };
        let code = if let Lookup::Property { owner } = self.classes.lookup(class, &name) {
            let Some(sig) = self.method_signature(owner, &name, Role::Deleter) else {
                self.undeclared_class(attr, RustType::None)?;
                return Ok(());
            };
            let (code, _) = self.accessor(attr.start(), sig, &receiver, class, None)?;
            quote!(#code;)
        } else {
            let ty = self.ty(attr).unwrap_or(RustType::None);
            let (id, _) = self.attribute_storage(class, &name, ty);
            let description = description(class);
            quote!(#receiver.#id.delete(&#description, #name)?;)
        };
        self.push(code);
        Ok(())
    }

    // Emit an identity test where an operand is an object, or return `None`
    // when neither can be one.
    pub(super) fn identity(
        &mut self,
        left: &Operand,
        right: &Operand,
    ) -> Result<Option<TokenStream>> {
        let object = |ty| match ty {
            RustType::Object(_) => true,
            RustType::Optional(inner) => matches!(inner, RustType::Object(_)),
            _ => false,
        };
        let none = |operand: &Operand| matches!(operand, Operand::Expr(Expr::NoneLiteral(_)));
        let (l, r) = (self.operand_type(left)?, self.operand_type(right)?);
        if none(left) || none(right) || !(object(l) || object(r)) {
            return Ok(None);
        }
        if comparisons::same_object(l, left, r, right) {
            let ((a, _), (b, _)) = (self.borrowed_operand(left)?, self.borrowed_operand(right)?);
            return Ok(Some(quote!(#a.is(&#b))));
        }
        let (a, b) = (self.tagged_operand(left)?, self.tagged_operand(right)?);
        Ok(Some(quote!(#a.is(&#b))))
    }

    // Read a name in a class body that the body binds, or return `None` for
    // any other name. Only the body's own code sees its names, so a lambda
    // or comprehension in it reads past them.
    pub(super) fn class_name(&mut self, name: &ExprName) -> Result<Option<Typed>> {
        let Some(class) = self.class_body else {
            return Ok(None);
        };
        let key = self.classes.mangled(Some(class), &name.id);
        let member = self.classes.classes[class]
            .members
            .iter()
            .filter(|member| member.name == key)
            .min_by_key(|member| matches!(member.kind, MemberKind::Declaration));
        let Some(member) = member else {
            return Ok(None);
        };
        if !matches!(member.kind, MemberKind::Value(value) if value.end() <= name.start())
            || !self.lambda_parameters.is_empty()
            || !self.comprehensions.is_empty()
        {
            return Err(Unsupported::error(
                name,
                "unsupported-operation",
                format!(
                    "reading `{}` where the class body that also binds it cannot give its value",
                    name.id
                ),
                false,
            ));
        }
        let narrowed = self.ty(name)?;
        self.read_member(name, class, &key, None, narrowed, Consumption::Typed)
            .map(Some)
    }

    // Run a class statement: bind what its body binds, in order, then its
    // name.
    pub(super) fn class_definition(&mut self, class: &StmtClassDef) -> Result<()> {
        let index = self.classes.defined_by(&self.model, class);
        let outer = (self.class.replace(index), self.class_body.replace(index));
        let result = class
            .body
            .iter()
            .try_for_each(|stmt| self.class_statement(index, stmt));
        (self.class, self.class_body) = outer;
        result?;
        self.bind_import(&class.name);
        Ok(())
    }

    fn class_statement(&mut self, class: usize, stmt: &Stmt) -> Result<()> {
        if self.gated(stmt) || analysis::unreachable(&self.model, stmt.range()) {
            return Ok(());
        }
        let (target, value) = match stmt {
            Stmt::FunctionDef(def) => {
                let (name, role) = self.classes.role_of(class, def);
                let owner = &self.classes.classes[class].statement.name;
                return self.store_defaults(def, &method_key(owner, &name, role));
            }
            Stmt::Assign(assign) if let [target] = assign.targets.as_slice() => {
                (target, &assign.value)
            }
            Stmt::AnnAssign(assign) => match &assign.value {
                Some(value) => (assign.target.as_ref(), value),
                None => return Ok(()),
            },
            Stmt::Pass(_) => return Ok(()),
            Stmt::Expr(s) if s.value.is_string_literal_expr() => return Ok(()),
            _ => bail!("{}: unsupported statement", self.location(stmt.start())),
        };
        let Expr::Name(name) = target else {
            bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            );
        };
        let key = self.classes.mangled(Some(class), &name.id);
        if key == "__slots__" {
            return Ok(());
        }
        let value = self.expr(value)?;
        self.write_member(name, class, &key, None, value)
    }

    // Emit the body of a method with `Self` as its class.
    pub(super) fn in_class<T>(&mut self, class: usize, emit: impl FnOnce(&mut Self) -> T) -> T {
        let outer = self.class.replace(class);
        let result = emit(self);
        self.class = outer;
        result
    }

    // The functions to declare and emit for the class that `class` defines,
    // each with its key.
    pub(super) fn methods<'c>(
        &self,
        index: usize,
        class: &'c StmtClassDef,
    ) -> Vec<(&'c StmtFunctionDef, String, Role)> {
        class
            .body
            .iter()
            .filter(|stmt| !analysis::unreachable(&self.model, stmt.range()))
            .filter_map(Stmt::as_function_def_stmt)
            .map(|def| {
                let (name, role) = self.classes.role_of(index, def);
                (def, method_key(&class.name, &name, role), role)
            })
            .collect()
    }

    // Free a local whose value `del` drops, when a `__del__` could run then:
    // Rust otherwise drops it only at the end of the function.
    pub(super) fn release_deleted(&mut self, name: &str) {
        if self.classes.finalizes()
            && let Some(local) = self.locals.get(name)
            && !local.cell()
            && nests(local.ty)
        {
            self.cells.insert(name.to_owned());
            self.retry = true;
        }
    }
}

// A new object without attributes.
pub(super) fn new(class: usize) -> TokenStream {
    let class = path(class);
    Operations::owned(quote!(rt::Object::new(#class::default())))
}

// Read an attribute's value at the type ty narrows it to. A call after the
// test that narrowed it can have assigned another value, so the read checks.
fn narrow((code, storage): Typed, narrowed: RustType, consumption: Consumption) -> Result<Typed> {
    if storage.join(narrowed) == narrowed || matches!(consumption, Consumption::Tagged) {
        return Ok((code, storage));
    }
    Ok(match (storage, narrowed) {
        (RustType::Optional(_), RustType::None) => {
            (quote!(rt::object::absent(#code)?), RustType::None)
        }
        (RustType::Optional(_), RustType::Optional(_)) => (code, storage),
        (RustType::Optional(inner), _) => (quote!(rt::object::present(#code)?), *inner),
        (RustType::Value, _) => expr::unbox(code, narrowed)?,
        _ => (code, storage),
    })
}
