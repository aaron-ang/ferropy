//! Emit the program's classes: a Rust struct for the attributes of each
//! class's instances, and the code that builds, reads and changes objects.
//!
//! A struct also holds the attributes its class inherits, and each class has
//! its own copy of the methods it inherits, so code for an object of a known
//! class reads a field and calls a function directly. A value that can also
//! hold objects of subclasses is an enum with a variant for each class.
//!
//! The values a class body binds are module state of the class's module,
//! under names that no Python name can spell. Methods are functions like
//! any other, which take the instance first.

mod attributes;
mod calls;
mod definition;
mod descriptors;
mod hooks;
pub(super) mod shared;
mod structs;

use std::rc::Rc;

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprName};
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::types::Type;

pub(super) use structs::define;

use super::{
    Emitter, Signature, Unsupported, calls as call_ops, comparisons,
    dispatch::{Callee, Passed},
    expr::{self, Typed},
    module::identifiers,
    operands::Operand,
    projection::Consumption,
    stmt,
};
use crate::{
    analysis::{
        aliases::{self, InferredType},
        classes::{Lookup, Role, Scope},
        ownership::Operations,
    },
    rust_type::{self, Class, Receivers, RustType, Union},
};

// The method that a call of an object runs.
pub(super) const CALL: &str = "__call__";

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

// The key of the copy of a method that objects of the class `concrete` run,
// given its key in the class `owner` that defines it.
pub(super) fn copy_key(key: String, owner: usize, concrete: usize) -> String {
    if concrete == owner {
        key
    } else {
        format!("{key}@{concrete}")
    }
}

// The name of a function without the class its copy is for.
pub(super) fn original(key: &str) -> &str {
    key.split('@').next().unwrap_or(key)
}

// The variant that holds the objects whose own class is `class`.
fn variant(class: usize) -> Ident {
    format_ident!("V{class}")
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
        // A value of a union with `Self` has the class that `rust_type` gives it,
        // also in a copy of the method for a subclass, which other members of
        // the union may not inherit from.
        let ty = aliases::expand(self.model.db(), ty);
        let enclosing = match ty {
            Type::Union(_) => self.defining.or(self.class),
            _ => self.class,
        };
        Ok(self.classes.exact(&self.model, ty, enclosing))
    }

    // Report whether `name` stands in the class that it names.
    pub(super) fn enclosed(&self, name: &ExprName) -> bool {
        self.class_body.is_none() && self.names_class(self.defining, name)
    }

    // Report whether `name` means the class that the class body being
    // emitted defines, which is not bound yet.
    pub(super) fn unbound(&self, name: &ExprName) -> bool {
        self.names_class(self.class_body, name)
    }

    fn names_class(&self, class: Option<usize>, name: &ExprName) -> bool {
        class.is_some_and(|class| {
            let class = &self.classes.entries[class];
            class.module == self.module
                && class.statement.name.as_str() == name.id.as_str()
                && class.statement.range().contains_range(name.range())
        })
    }

    // A class that did not declare, or whose name a rejected statement binds,
    // is in a rejected program, which reported it. Go on with ty's type.
    pub(super) fn undeclared_class(&self, node: &impl Ranged, inferred: RustType) -> Result<Typed> {
        if self.shared.rejected() || !self.poisoned.is_empty() {
            return Ok((quote!(unreachable!()), inferred));
        }
        bail!("{}: undeclared class", self.location(node.start()))
    }

    // Find the check for the class `expr` names. `cls` always holds a class.
    pub(super) fn class_guard(&mut self, expr: &Expr, verb: &str) -> Result<ClassGuard> {
        if let Expr::Subscript(subscript) = expr {
            let guard = self.class_guard(&subscript.value, verb)?;
            let arguments = self.check_bound(&subscript.slice)?;
            return Ok(match guard {
                ClassGuard::Declared(guard) if !arguments.is_empty() => {
                    ClassGuard::Declared(Some(quote!(#guard #arguments)))
                }
                guard => guard,
            });
        }
        if matches!(expr.inferred_type(&self.model), Some(Type::SubclassOf(_))) {
            return Ok(ClassGuard::Declared(None));
        }
        let Some((class, true)) = self.class_of(expr)? else {
            bail!("{}: not a class", self.location(expr.start()));
        };
        let class = &self.classes.entries[class];
        let declared = &self.shared.signatures;
        let name = class.key.as_str();
        let known = match declared.get(class.module) {
            Some(functions) => functions.contains_key(name),
            None => self.functions.contains_key(name),
        };
        if !known && self.shared.rejected() {
            return Ok(ClassGuard::Undeclared);
        }
        if matches!(class.scope, Scope::Function)
            && let Expr::Name(name) = expr
        {
            if self.poisoned.contains(name.id.as_str()) {
                return Ok(ClassGuard::Undeclared);
            }
            if self.locals.contains_key(name.id.as_str())
                || self.comprehension_variable(name.id.as_str()).is_some()
            {
                return Err(Unsupported::operation(
                    name,
                    format!("{verb} `{}` where a local variable shadows it", name.id),
                ));
            }
            let own = self.function.as_deref().is_some_and(|enclosing| {
                class.key == format!("{enclosing}.<locals>.{}", class.statement.name)
            });
            if own && !self.bound.contains(name.id.as_str()) {
                return Err(call_ops::unrun(name, verb));
            }
            return Ok(ClassGuard::Declared(None));
        }
        // The type gives the class that an alias names, so only the alias itself
        // needs a check.
        match expr {
            Expr::Name(name) if self.program.reads_alias_name(self.module, name) => {
                if self.poisoned.contains(name.id.as_str()) {
                    return Ok(ClassGuard::Undeclared);
                }
                return Ok(ClassGuard::Declared(self.guard(name)?));
            }
            Expr::Attribute(attr) => {
                let owner = self.program.module_of(self.module, &attr.value);
                if owner.is_some_and(|owner| self.program.names_alias(owner, &attr.attr)) {
                    return Ok(ClassGuard::Declared(Some(self.attribute_checks(attr)?)));
                }
            }
            _ => {}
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

    // The signature of the function `name` in the body of the class `owner`,
    // in the copy for objects of the class `concrete`.
    pub(super) fn method_signature(
        &mut self,
        owner: usize,
        concrete: usize,
        name: &str,
        role: Role,
    ) -> Option<Signature> {
        let class = &self.classes.entries[owner];
        let shared = self.is_shared_method(owner, name, role);
        let key = method_key(&class.key, name, role);
        let key = if shared {
            key
        } else {
            copy_key(key, owner, concrete)
        };
        let sig = if class.module == self.module {
            self.functions.get(&key).cloned()
        } else {
            self.shared.signatures[class.module].get(&key).cloned()
        }?;
        // A copy that no code has called yet is not emitted.
        let copy = (class.module, key);
        if !shared && owner != concrete && !self.shared.inherited.contains(&copy) {
            Rc::make_mut(&mut self.shared.inherited).insert(copy);
            self.shared.retry = true;
        }
        Some(sig)
    }

    // The method `name` of each class that an object of `receivers` can have, or
    // `None` when a class does not have it or decorates it.
    pub(super) fn receiver_targets(
        &mut self,
        receivers: Receivers,
        name: &str,
    ) -> Option<Vec<Callee>> {
        let targets = match receivers {
            Receivers::Class(class) => self.targets(class, name, |concrete| concrete),
            Receivers::Union(union) => self.union_targets(union, name),
        }?;
        let decorated = |target: &Callee| {
            matches!(
                self.classes.lookup(target.class, name),
                Lookup::Function { owner, role, .. }
                    if self.classes.is_dynamic_method(owner, role, name)
            )
        };
        (!targets.iter().any(decorated)).then_some(targets)
    }

    // The function that `name` names on each class that an object of `class`
    // can have, for a call of the attribute `name` of `from` or its
    // subclasses.
    fn targets(
        &mut self,
        class: &'static Class,
        name: &str,
        lookup: impl Fn(usize) -> usize,
    ) -> Option<Vec<Callee>> {
        let classes: Vec<_> = if class.extended {
            self.program.classes.family(class.index).collect()
        } else {
            vec![class.index]
        };
        classes
            .into_iter()
            .map(|concrete| {
                let Lookup::Function { owner, role, .. } =
                    self.classes.lookup(lookup(concrete), name)
                else {
                    return None;
                };
                let sig = self.method_signature(owner, concrete, name, role)?;
                let passed = if role == Role::Method {
                    Passed::Bound
                } else {
                    Passed::Unused
                };
                Some(Callee {
                    class: concrete,
                    sig,
                    passed,
                })
            })
            .collect()
    }

    // The method `name` of each class of `union`, once per class and in index
    // order, or `None` when a class does not have it.
    fn union_targets(&mut self, union: &'static Union, name: &str) -> Option<Vec<Callee>> {
        let mut targets = Vec::new();
        for member in &union.members {
            targets.extend(self.targets(member, name, |concrete| concrete)?);
        }
        targets.sort_by_key(|target| target.class);
        targets.dedup_by_key(|target| target.class);
        Some(targets)
    }

    // Emit `emit` for the class of `object`, given the receivers and the handle.
    pub(super) fn dispatch(
        &mut self,
        at: TextSize,
        object: &TokenStream,
        receivers: Receivers,
        emit: impl FnMut(&mut Self, usize, TokenStream) -> Result<Typed>,
    ) -> Result<Typed> {
        match receivers {
            Receivers::Class(class) => self.dispatch_class(at, object, class, emit),
            Receivers::Union(union) => self.dispatch_union(at, object, union, emit),
        }
    }

    // Emit `emit` for each class of the families of the members of `union`,
    // testing the object's class in index order. A value of none of them
    // raises a type error.
    fn dispatch_union(
        &mut self,
        at: TextSize,
        object: &TokenStream,
        union: &'static Union,
        mut emit: impl FnMut(&mut Self, usize, TokenStream) -> Result<Typed>,
    ) -> Result<Typed> {
        let mut arms = Vec::new();
        for index in self.program.classes.concrete(Receivers::Union(union)) {
            arms.push((index, emit(self, index, quote!(object))?));
        }
        let ty = arms
            .iter()
            .map(|(_, (_, ty))| *ty)
            .reduce(RustType::join)
            .expect("a union has members");
        let mut chain = TokenStream::new();
        for (index, value) in arms {
            let binding = if mentions(&value.0, "object") {
                quote!(object)
            } else {
                quote!(_)
            };
            let class = format_ident!("C{index}");
            let value = stmt::ungroup(self.converted(value, ty, at)?);
            chain.extend(quote! {
                if let Some(#binding) = tagged.downcast::<rt::Object<crate::classes::#class>>() {
                    #value
                } else
            });
        }
        let mismatch = expr::mismatch();
        Ok((quote!({ let tagged = &#object; #chain #mismatch }), ty))
    }

    // Emit `emit` for the class of `object`, given the class and the handle.
    fn dispatch_class(
        &mut self,
        at: TextSize,
        object: &TokenStream,
        class: &'static Class,
        mut emit: impl FnMut(&mut Self, usize, TokenStream) -> Result<Typed>,
    ) -> Result<Typed> {
        if !class.extended {
            return emit(self, class.index, object.clone());
        }
        let family = format_ident!("E{}", class.index);
        let mut arms = Vec::new();
        // Two overrides can have results that share no single type but the one
        // that the class itself gives, so the join starts there.
        let mut ty = None;
        for concrete in self.program.classes.family(class.index).collect::<Vec<_>>() {
            let value = emit(self, concrete, quote!(object))?;
            if concrete == class.index {
                ty = Some(value.1);
            }
            arms.push((variant(concrete), value));
        }
        let ty = arms
            .iter()
            .map(|(_, (_, ty))| *ty)
            .fold(ty.expect("a class is in its own family"), RustType::join);
        let arms = arms
            .into_iter()
            .map(|(variant, value)| {
                let binding = if mentions(&value.0, "object") {
                    quote!(object)
                } else {
                    quote!(_)
                };
                let value = stmt::ungroup(self.converted(value, ty, at)?);
                Ok(quote!(crate::classes::#family::#variant(#binding) => #value,))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((quote!((match &#object { #(#arms)* })), ty))
    }

    // The object or union of objects that `expr` evaluates to, borrowed. An
    // expression of a union type holds a tagged value, which a value stored as
    // one of its classes is tagged into, cloning the handle of a stored place.
    pub(super) fn object_receivers(&mut self, expr: &Expr) -> Result<(TokenStream, Receivers)> {
        let union = self.union_of(expr);
        match (self.borrowed(expr)?, union) {
            ((code, ty), Some(union)) => {
                let tagged = match ty {
                    ty if ty.is_tagged() => code,
                    RustType::Optional(inner) => {
                        expr::boxed((quote!(#code.clone().unwrap()), *inner))
                    }
                    _ => expr::boxed((quote!(#code.clone()), ty)),
                };
                Ok((tagged, Receivers::Union(union)))
            }
            ((value, RustType::Object(class)), None) => Ok((value, Receivers::Class(class))),
            ((value, RustType::Union(union)), None) => Ok((value, Receivers::Union(union))),
            _ => bail!("{}: expected an object", self.location(expr.start())),
        }
    }

    // An object whose attributes or methods the code uses. A local that
    // holds `None` too gives a reference, which spares a copy of the handle.
    pub(super) fn object(&mut self, expr: &Expr) -> Result<(TokenStream, &'static Class)> {
        let narrowed = self.ty(expr)?;
        if let Expr::Name(name) = expr
            && let Some((place, storage @ RustType::Optional(&RustType::Object(class)))) =
                self.stored(name)
            && !expr::casts(storage, narrowed)
            && matches!(narrowed, RustType::Object(_))
        {
            return Ok((quote!(#place.as_ref().unwrap()), class));
        }
        match self.borrowed(expr)? {
            (value, RustType::Object(class)) => Ok((value, class)),
            _ => bail!("{}: expected an object", self.location(expr.start())),
        }
    }

    // The union that the object of `expr` is one of, when its type is a union
    // of classes.
    pub(super) fn union_of(&self, expr: &Expr) -> Option<&'static Union> {
        match self.ty(expr) {
            Ok(RustType::Union(union)) => Some(union),
            _ => None,
        }
    }

    // The storage of an attribute of the instances of `class`, widened to
    // also hold `ty`, with the field that holds it.
    pub(super) fn attribute_storage(
        &mut self,
        class: usize,
        name: &str,
        ty: RustType,
    ) -> (Ident, RustType) {
        let home = self.classes.home(class, name);
        let shared = &mut *self.shared;
        let count = shared.attributes.len();
        let key = (home, name.to_owned());
        let stored = shared.attributes.get(&key).copied();
        let (slot, storage) = stored.unwrap_or((count, ty));
        let joined = storage.join(ty);
        if stored != Some((slot, joined)) {
            shared.retry |= stored.is_some();
            Rc::make_mut(&mut shared.attributes).insert(key, (slot, joined));
        }
        (format_ident!("a{slot}"), joined)
    }

    // The path and storage of the value that the body of `class` gives
    // `name`, widened to also hold `ty`.
    pub(super) fn class_value(&mut self, class: usize, name: &str, ty: RustType) -> Typed {
        let class = &self.classes.entries[class];
        let key = format!("{}.{name}", class.key);
        let (path, _) = self.global(class.module, &key, ty);
        let storage = self.widen_global(class.module, &key, ty);
        (path, storage)
    }

    // Reject a value that no attribute can store.
    pub(super) fn storable(node: &impl Ranged, ty: RustType) -> Result<()> {
        if matches!(ty, RustType::Callable(_) | RustType::Iterable) {
            return Err(Unsupported::planned(
                node,
                "storing a borrowed function or an `Iterable` in an attribute",
            ));
        }
        Ok(())
    }

    // Report whether an operand can only be an object of the program's
    // classes, an exception, or `None`.
    fn only_objects(&self, operand: &Operand) -> Result<bool> {
        let Operand::Expr(expr) = operand else {
            return Ok(self.operand_type(operand)?.is_object_or_none());
        };
        let Some(ty) = expr.inferred_type(&self.model) else {
            return Ok(false);
        };
        let classes = self.program.classes.scope(self.defining.or(self.class));
        let environment = self.model.program_environment();
        Ok(rust_type::holds_only_objects(
            self.model.db(),
            &environment,
            classes,
            ty,
        ))
    }

    // Emit an identity test where an operand is an object, or return `None`
    // when neither can be one.
    pub(super) fn identity(
        &mut self,
        left: &Operand,
        right: &Operand,
    ) -> Result<Option<TokenStream>> {
        let none = |operand: &Operand| matches!(operand, Operand::Expr(Expr::NoneLiteral(_)));
        let (l, r) = (self.operand_type(left)?, self.operand_type(right)?);
        let objects = self.only_objects(left)? || self.only_objects(right)?;
        if none(left) || none(right) || !objects {
            return Ok(None);
        }
        if comparisons::same_object(l, left, r, right) {
            let ((a, _), (b, _)) = (self.borrowed_operand(left)?, self.borrowed_operand(right)?);
            return Ok(Some(quote!(#a.is(&#b))));
        }
        let (a, b) = (self.tagged_operand(left)?, self.tagged_operand(right)?);
        Ok(Some(quote!(#a.is(&#b))))
    }

    // Emit code from the body of the class `defining` with `Self` as the class
    // `concrete`, which inherits it.
    pub(super) fn in_class<T>(
        &mut self,
        defining: usize,
        concrete: usize,
        emit: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let outer = (
            self.class.replace(concrete),
            self.defining.replace(defining),
        );
        let result = emit(self);
        (self.class, self.defining) = outer;
        result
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

// Report whether code can read a method of `role` as a value.
pub(super) fn reads_as_value(role: Role) -> bool {
    matches!(
        role,
        Role::Method | Role::Static | Role::Class | Role::Decorated
    )
}

// Report whether `code` uses the identifier `name`.
fn mentions(code: &TokenStream, name: &str) -> bool {
    identifiers(code).contains(name)
}

// A new object without attributes.
pub(super) fn new(class: usize) -> TokenStream {
    let class = path(class);
    Operations::owned(quote!(rt::Object::new(#class::default())))
}

// Read an attribute's value at the type ty gives it, where the storage also
// holds the values of other specializations and subclasses.
pub(super) fn narrow(
    (code, storage): Typed,
    narrowed: RustType,
    consumption: Consumption,
) -> Result<Typed> {
    if storage.join(narrowed) == narrowed || matches!(consumption, Consumption::Tagged) {
        return Ok((code, storage));
    }
    let value = match (storage, narrowed) {
        (RustType::Optional(_), RustType::None) => {
            (quote!(rt::object::absent(#code)?), RustType::None)
        }
        (RustType::Optional(_), RustType::Optional(_)) => (code, storage),
        (RustType::Optional(inner), _) => (quote!(rt::object::present(#code)?), *inner),
        (RustType::Value | RustType::Union(_), _) => expr::unbox(code, narrowed)?,
        _ => (code, storage),
    };
    expr::cast(value, narrowed)
}
