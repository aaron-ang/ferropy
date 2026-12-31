//! Call the methods that Python runs once the body of a class statement ends.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{
    Arguments, AtomicNodeIndex, ExprCall, ExprName, PythonVersion, StmtClassDef, StmtFunctionDef,
};
use ruff_text_size::{Ranged, TextRange};
use syn::Index;
use ty_python_semantic::types::KnownClass;

use super::class_values::program_class;
use super::invocation::Receiver;
use super::projection::Consumption;
use super::{Emitter, Mismatch, Unsupported, expr::Typed, imports};
use crate::analysis::{
    aliases::InferredType,
    classes::{Lookup, Role},
    dunder::Dunder,
};
use crate::rust_type::{Receivers, RustType};

// A value that the body of a class statement binds.
pub(super) struct Bound<'c> {
    pub(super) name: &'c ExprName,
    // The attribute's name, after private name mangling.
    pub(super) key: String,
    pub(super) ty: RustType,
}

impl Emitter<'_, '_> {
    // Call `__set_name__` on each value of `bound` whose class has that method.
    // The body of the class at `class` bound them. Python takes every value
    // before the first call, and holds them until the class statement ends, so a
    // hook that rebinds an attribute neither changes a later call nor drops the
    // value. `inherits` says that the statement also calls `__init_subclass__`.
    pub(super) fn set_names(
        &mut self,
        class: usize,
        bound: &[Bound],
        inherits: bool,
    ) -> Result<()> {
        let mut calls = Vec::with_capacity(bound.len());
        for value in bound {
            calls.push(match self.set_name(class, value) {
                Ok(call) => call,
                Err(error) => {
                    self.rejected.push(error.downcast()?);
                    None
                }
            });
        }
        let named = calls.iter().any(Option::is_some);
        let keeps = self.classes.finalizes() && (named || inherits);
        // A tuple drops its values in order.
        let (mut values, mut code) = (Vec::new(), TokenStream::new());
        for (Bound { key, ty, .. }, call) in bound.iter().zip(calls) {
            if call.is_none() && !keeps {
                continue;
            }
            let (value, _) = self.read_class_value(class, key, *ty, Consumption::Typed)?;
            let index = Index::from(values.len());
            values.push(value);
            if let Some(call) = call {
                code.extend(if matches!(ty, RustType::Optional(_)) {
                    quote!(if let Some(named) = &namespace.#index { #call; })
                } else {
                    quote!({ let named = &namespace.#index; #call; })
                });
            }
        }
        if !values.is_empty() {
            let code = quote!(let namespace = (#(#values,)*); #code);
            // The call of `__init_subclass__` runs in the block of the body.
            self.push(if inherits { code } else { quote!({ #code }) });
        }
        Ok(())
    }

    // The call of the `__set_name__` of the value of `bound`, which `named` holds,
    // if the value's class has that method.
    fn set_name(&mut self, class: usize, bound: &Bound) -> Result<Option<TokenStream>> {
        let Bound { name, key, ty } = bound;
        let receivers = match *ty {
            RustType::Optional(inner) => inner.receivers(),
            ty => ty.receivers(),
        };
        let Some(receivers) = receivers else {
            return self.check_unnamed(*name, *ty).map(|()| None);
        };
        let mut family = self.program.classes.concrete(receivers).into_iter();
        if !family.any(|concrete| self.classes.defined(concrete, Dunder::SetName).is_some()) {
            return Ok(None);
        }
        self.name_object(class, key, name.range(), receivers)
            .map(Some)
    }

    // Report whether the `__set_name__` that `def` in the body of the class at
    // `definer` declares takes the class at `owner` and a name. ty does not check
    // the call.
    fn accepts_name(&self, definer: usize, def: &StmtFunctionDef, owner: usize) -> bool {
        let entry = |class: usize| {
            let entry = &self.classes.entries[class];
            (&self.program.modules[entry.module].model, entry.statement)
        };
        let (model, _) = entry(definer);
        let (db, environment) = (model.db(), model.program_environment());
        let (module, statement) = entry(owner);
        let given = [
            statement.inferred_type(module),
            Some(KnownClass::Str.to_instance(db, &environment)),
        ];
        let parameters = def
            .parameters
            .posonlyargs
            .iter()
            .chain(&def.parameters.args);
        parameters.skip(1).zip(given).all(|(parameter, given)| {
            given
                .zip(parameter.inferred_type(model))
                .is_some_and(|(given, taken)| given.is_assignable_to(db, &environment, taken))
        })
    }

    // Call `__set_name__` on the object that `named` holds, for the attribute
    // `key` of the class at `owner`.
    fn name_object(
        &mut self,
        owner: usize,
        key: &str,
        range: TextRange,
        receivers: Receivers,
    ) -> Result<TokenStream> {
        let wraps = self.python() < PythonVersion::PY312;
        let unaccepted = || {
            Unsupported::operation(
                &range,
                "a `__set_name__` whose annotations do not accept the class and the name",
            )
        };
        let (code, _) = self.dispatch(
            range.start(),
            &quote!(named),
            receivers,
            |scope, concrete, object| {
                let nothing = (quote!(()), RustType::None);
                let Some((definer, def)) = scope.classes.defined(concrete, Dunder::SetName) else {
                    return Ok(nothing);
                };
                if !scope.accepts_name(definer, def, owner) {
                    return Err(unaccepted());
                }
                scope.call_later([owner], &range);
                let arguments = vec![
                    (program_class(owner), RustType::Class),
                    (quote!(String::from(#key)), RustType::String),
                ];
                // An annotation can accept the class while its Rust type does not.
                let call = scope
                    .method_call(range, Dunder::SetName, concrete, &object, arguments)
                    .map_err(|error| {
                        if error.is::<Mismatch>() {
                            unaccepted()
                        } else {
                            error
                        }
                    })?;
                let Some((call, _)) = call else {
                    return scope.undeclared_class(&range, RustType::None);
                };
                let code = if wraps {
                    let names = |class: usize| scope.classes.entries[class].statement.name.as_str();
                    let message = format!(
                        "Error calling __set_name__ on '{}' instance '{key}' in '{}'",
                        names(concrete),
                        names(owner)
                    );
                    quote!(rt::Class::name_attribute(#message, || { #call; Ok(()) })?)
                } else {
                    quote!({ #call; })
                };
                Ok((code, RustType::None))
            },
        )?;
        Ok(code)
    }

    // Call `object.__init_subclass__`, which does nothing but reject arguments.
    pub(super) fn end_init_subclass(
        &mut self,
        call: &ExprCall,
        inferred: RustType,
    ) -> Result<Typed> {
        let done = (quote!(()), RustType::None);
        if call.arguments.is_empty() {
            return Ok(done);
        }
        match self.pass_nothing(call, "object.__init_subclass__", 0)? {
            Some(checks) => Ok(imports::guarded(Some(checks), done)),
            None => self.undeclared_class(call, inferred),
        }
    }

    // Reject a value of type `ty` that a class body binds, if it can be an object
    // whose `__set_name__` the type does not show.
    pub(super) fn check_unnamed(&self, node: &impl Ranged, ty: RustType) -> Result<()> {
        if self.classes.names_values() && self.can_hold_named(ty) {
            return Err(Unsupported::planned(
                node,
                "a class attribute whose type does not show whether its value has `__set_name__`",
            ));
        }
        Ok(())
    }

    // Report whether a value of this type, which names no class of the program,
    // can still be an object that has `__set_name__`.
    fn can_hold_named(&self, ty: RustType) -> bool {
        let named_with = |methods: &[Dunder]| {
            (0..self.classes.entries.len()).any(|class| {
                let defines = |name| self.classes.defined(class, name).is_some();
                defines(Dunder::SetName) && methods.iter().any(|&name| defines(name))
            })
        };
        match ty {
            RustType::Optional(inner) => self.can_hold_named(*inner),
            RustType::Value | RustType::Iterable | RustType::Exception => true,
            RustType::Function | RustType::Callable(_) => named_with(&[Dunder::Call]),
            // An object with the methods of an iterator or an awaitable can stand
            // for one.
            RustType::Generator
            | RustType::Coroutine
            | RustType::AsyncGenerator
            | RustType::Future => named_with(&[Dunder::Next, Dunder::ANext, Dunder::Await]),
            _ => false,
        }
    }

    // Report whether the class at `class` inherits an `__init_subclass__`.
    pub(super) fn inherits_init_subclass(&self, class: usize) -> bool {
        let hook = self
            .classes
            .lookup_after(class, class, Dunder::InitSubclass.into());
        matches!(hook, Lookup::Function { .. })
    }

    // Run `body`, the statements of the class statement `class`, and then the
    // `__init_subclass__` that the class inherits. The keyword arguments of the
    // statement run before the body.
    pub(super) fn init_subclass(&mut self, class: &StmtClassDef, body: TokenStream) -> Result<()> {
        let index = self.classes.defined_by(&self.model, class);
        let name = Dunder::InitSubclass.into();
        let Lookup::Function {
            owner,
            role: Role::Class,
            ..
        } = self.classes.lookup_after(index, index, name)
        else {
            self.push(body);
            return Ok(());
        };
        let Some(sig) = self.method_signature(owner, index, name, Role::Class) else {
            self.push(body);
            self.undeclared_class(&class.name, RustType::None)?;
            return Ok(());
        };
        let (parent, arguments) = class
            .bases()
            .first()
            .zip(class.arguments.as_deref())
            .expect("the class has a parent");
        let call = ExprCall {
            node_index: AtomicNodeIndex::NONE,
            range_start: class.name.start(),
            func: Box::new(parent.clone()),
            arguments: Arguments {
                args: [].into(),
                ..arguments.clone()
            },
        };
        let label = format!("{}.{name}", self.classes.entries[owner].statement.name);
        let (code, _): Typed = self.invoke_on(&call, sig, &label, &Receiver::Statement(body))?;
        self.push(code);
        Ok(())
    }
}
