//! Emit functions.

use std::{rc::Rc, str::FromStr};

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, Parameter, Parameters, StmtFunctionDef};
use ruff_text_size::Ranged;

use ty_python_semantic::types::Type;

use super::{
    Emitter, Signature, class_values::program_class, classes, expr, scope::Storage, state::Kind,
};
use crate::analysis::{
    self, aliases::InferredType, classes::Role, closure, decorators, dunder::Dunder, flow,
    rebinding,
};

use super::captures::inherited_key;
use crate::rust_type::RustType;

// The type that holds any argument an annotation admits, such as a `bool`
// for `int`. An annotation never coerces the argument.
pub(super) fn boundary(ty: RustType) -> RustType {
    match ty {
        // ty already expands float and complex annotations to numeric unions.
        RustType::Int => RustType::Number,
        RustType::Optional(inner) => boundary(*inner).optional(),
        other => other,
    }
}

// The type of a parameter that keeps the function it receives, instead of
// borrowing it for the call.
pub(super) fn held(ty: RustType) -> RustType {
    match ty {
        RustType::Callable(_) => RustType::Function,
        other => other,
    }
}

// What the class around a function passes as its first parameter.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Implicit {
    None,
    // The class, which has no value: the code names it directly.
    Class,
    Object(RustType),
}

impl Emitter<'_, '_> {
    // Poison unusable parameters so checking can continue after signature failure.
    pub(super) fn check_body(&mut self, def: &StmtFunctionDef) -> Result<TokenStream> {
        let parsed = &self.program.modules[self.module].parsed;
        for free in closure::free_names(&self.model, parsed, def) {
            self.poison(&free.name.id);
        }
        let implicit = self.implicit_parameter(def);
        self.class_parameter = None;
        for (index, param) in def.parameters.iter().enumerate() {
            match implicit {
                Implicit::Object(object) if index == 0 => {
                    self.bind_parameter(param.name(), object);
                    continue;
                }
                Implicit::Class if index == 0 => {
                    self.class_parameter = Some(param.name().clone());
                    self.bound.insert(param.name().to_string());
                    continue;
                }
                _ => {}
            }
            let annotation = param.annotation().filter(|_| !param.is_variadic());
            match annotation.map(|annotation| self.ty(annotation)) {
                Some(Ok(ty)) => self.bind_parameter(param.name(), boundary(ty)),
                _ => self.poison(param.name()),
            }
        }
        let returns = def
            .returns
            .as_deref()
            .and_then(|annotation| self.return_type(annotation).ok());
        self.returns = Some(body_returns(def, returns.map_or(RustType::Value, boundary)));
        self.produces = def.is_async;
        self.declared = rebinding::declared_globals(def);
        let body = self.block(&def.body);
        self.declared.clear();
        self.returns = None;
        self.finish_scope(0);
        body
    }

    // A function that never returns has no value to represent.
    fn return_type(&self, annotation: &Expr) -> Result<RustType> {
        if analysis::never(&self.model, annotation) {
            return Ok(RustType::None);
        }
        self.ty(annotation)
    }

    // A method that can return `NotImplemented` returns `None` for it.
    pub(super) fn declared_result(
        &self,
        def: &StmtFunctionDef,
        annotation: &Expr,
        role: Option<Role>,
    ) -> Result<RustType> {
        let returns = self.return_type(annotation)?;
        let deferrable =
            role == Some(Role::Method) && Dunder::from_str(&def.name).is_ok_and(Dunder::can_defer);
        let defers = deferrable
            && self
                .class
                .zip(self.defining)
                .is_some_and(|(concrete, owner)| {
                    analysis::classes::defers(self.program, self.classes, concrete, owner, def)
                });
        Ok(if defers { returns.optional() } else { returns })
    }

    pub(super) fn implicit_parameter(&self, def: &StmtFunctionDef) -> Implicit {
        let (Some(class), Some(defining)) = (self.class, self.defining) else {
            return Implicit::None;
        };
        let (name, role) = self.classes.role_of(defining, def);
        match role {
            Role::Static => Implicit::None,
            Role::Decorated if decorators::descriptor(&self.model, def).is_some() => Implicit::None,
            Role::Class => Implicit::Class,
            _ if self.classes.is_metaclass(class) => Implicit::Object(RustType::Class),
            Role::Method if class == defining && self.is_shared_method(defining, &name, role) => {
                Implicit::Object(self.program.classes.object(class))
            }
            _ => Implicit::Object(self.program.classes.exact(class)),
        }
    }

    // A tagged return type joins any union, so check ty's type for `None`.
    fn returns_none(&self, def: &StmtFunctionDef) -> bool {
        let db = self.model.db();
        let Some(ty) = def
            .returns
            .as_deref()
            .and_then(|annotation| annotation.inferred_type(&self.model))
        else {
            return false;
        };
        match ty {
            Type::Union(union) => union.elements(db).iter().any(|item| item.is_none(db)),
            _ => ty.is_none(db),
        }
    }

    pub(super) fn function(&mut self, def: &StmtFunctionDef, key: &str) -> Result<TokenStream> {
        let sig = self.functions[key].clone();
        self.function = Some(sig.name.clone());
        let item = self.emit_function(def, &sig, &sig.id(), &sig.params, sig.returns);
        self.function = None;
        item
    }

    // Emit a wide copy only when a library boundary admits non-exact arguments.
    pub(super) fn wide_function(
        &mut self,
        def: &StmtFunctionDef,
        key: &str,
    ) -> Result<TokenStream> {
        let sig = self.functions[key].clone();
        let params = sig.params.iter().copied().map(boundary).collect::<Vec<_>>();
        if params == sig.params {
            return Ok(TokenStream::new());
        }
        self.wide_body = true;
        self.function = Some(sig.name.clone());
        let item = self.emit_function(def, &sig, &wide_id(&sig), &params, boundary(sig.returns));
        self.wide_body = false;
        self.function = None;
        item
    }

    // Report which parameters the emitted body only borrows, and record them
    // for the callers.
    fn borrowed_parameters(&mut self, names: &[String], sig: &Signature) -> Vec<bool> {
        let borrowed = names
            .iter()
            .zip(&sig.borrowed)
            .map(|(name, &passing)| {
                let local = &self.locals[name.as_str()];
                passing
                    && local.borrowable()
                    && !self.ownership.consumes(&local.id())
                    && !self.shared.rejected()
                    && self.rejected.is_empty()
            })
            .collect::<Vec<_>>();
        if borrowed != sig.borrowed {
            let name = self.function.clone().expect("declared function");
            self.update_signature(self.module, &name, |sig| {
                for (passing, &borrowed) in sig.borrowed.iter_mut().zip(&borrowed) {
                    *passing &= borrowed;
                }
            });
        }
        borrowed
    }

    // Bind each of `names`, which are the parameters of the function that `sig`
    // describes, with its type in `params`.
    fn bind_parameters(&mut self, names: &[String], sig: &Signature, params: &[RustType]) {
        for (index, (name, &ty)) in names.iter().zip(params).enumerate() {
            let ty = if self.cells.contains(name) && held(ty) != ty {
                self.update_signature(self.module, &sig.name, |sig| {
                    sig.params[index] = RustType::Function;
                });
                RustType::Function
            } else {
                ty
            };
            if sig.captures.get(index).is_some_and(|capture| capture.cell) {
                self.bind_cell(name, ty);
            } else {
                self.bind_parameter(name, ty);
            }
        }
    }

    fn emit_function(
        &mut self,
        def: &StmtFunctionDef,
        sig: &Signature,
        id: &Ident,
        params: &[RustType],
        returns: RustType,
    ) -> Result<TokenStream> {
        self.class_parameter = match (self.implicit_parameter(def), def.parameters.iter().next()) {
            (Implicit::Class, Some(param)) => {
                self.bound.insert(param.name().to_string());
                Some(param.name().clone())
            }
            _ => None,
        };
        let names = self.parameter_names(def, sig);
        let shared = self.shared_locals(&sig.name);
        self.cells.extend(shared);
        self.bind_parameters(&names, sig, params);
        let yields = analysis::yields(def);
        let result = body_returns(def, returns);
        self.returns = Some(result);
        self.produces = def.is_async;
        self.declared = rebinding::declared_globals(def);
        let widened = self.widen_objects(&names);
        let cells = self.share_parameters(&names);
        let class = self.rebound_class(def)?;
        let mut body = self.block(&def.body)?;
        let ending = (yields && !def.is_async).then(|| self.ending());
        body = quote!(#(#cells)* #class #ending #body);
        if !flow::always_returns(&self.model, &def.body) {
            // Falling off the end returns `None`, when the annotation allows it.
            body.extend(if yields && result == RustType::Value {
                quote!(Ok(Value::None))
            } else if yields {
                quote!(Ok(()))
            } else if let Some(none) = expr::convert((quote!(()), RustType::None), returns)
                .filter(|_| self.returns_none(def))
            {
                quote!(Ok(#none))
            } else {
                // ty can prove more paths unreachable than rustc can.
                expr::mismatch()
            });
        }
        let borrowed = self.borrowed_parameters(&names, sig);
        let args = names
            .iter()
            .zip(&borrowed)
            .zip(params)
            .map(|((name, &borrowed), ty)| {
                let local = &self.locals[name.as_str()];
                if self.widened.contains_key(name) {
                    let id = local.id();
                    quote!(#id: #ty)
                } else {
                    local.argument(borrowed)
                }
            })
            .collect::<Vec<_>>();
        let widened = widened
            .into_iter()
            .map(|(name, value)| {
                let declaration = self.locals[name.as_str()].declaration();
                quote!(let #declaration = #value;)
            })
            .collect::<Vec<_>>();
        let visibility = self.shared.visibility(self.module);
        let places = names
            .iter()
            .map(|name| self.locals[name.as_str()].id())
            .collect::<Vec<_>>();
        let borrowed_places = places
            .iter()
            .zip(&borrowed)
            .filter_map(|(place, &borrowed)| borrowed.then_some(place.clone()))
            .collect::<Vec<_>>();
        let mut body = self.finish_body(&places, &borrowed_places, &body)?;
        self.declared.clear();
        self.returns = None;
        if yields {
            // The body captures only what it uses, and Python keeps every
            // argument until the generator finishes.
            let kept = places
                .iter()
                .zip(params)
                .skip(sig.captures.len())
                .filter(|(_, ty)| !ty.is_copy() && !matches!(ty, RustType::Callable(_)))
                .map(|(place, _)| place);
            body = quote!(#(_ = &#kept;)* #body);
            body = if def.is_async {
                asynchronous(&body, returns, classes::original(&sig.name))
            } else {
                suspended(&body, returns, result)
            };
        }
        let (is_async, channel) = match sig.coroutine {
            Some(_) => (quote!(async), quote!(yields: &rt::Yields,)),
            None => Default::default(),
        };
        Ok(quote! {
            #visibility #is_async fn #id(#channel #(#args),*) -> rt::Result<#returns> {
                #(#widened)*
                #body
            }
        })
    }

    // Declare the guard that finishes a generator when its body ends, if a
    // variable that the body then drops can run the program's code.
    pub(super) fn ending(&self) -> TokenStream {
        if self.classes.finalizes() {
            quote!(let _ending = yields.ending();)
        } else {
            TokenStream::new()
        }
    }

    // The variables that `function` keeps in cells, because nested functions
    // capture them and they may change or be unbound when those read them.
    fn shared_locals(&self, function: &str) -> Vec<String> {
        let prefix = format!("{function}.<locals>.");
        self.functions
            .values()
            .flat_map(|nested| &nested.captures)
            .filter(|capture| {
                capture.cell && capture.id.strip_prefix(&prefix) == Some(&capture.local)
            })
            .map(|capture| capture.local.clone())
            .collect()
    }

    // Store the class in the variable that a class method makes of its `cls` when
    // it assigns the name, for a read that a path without the assignment reaches.
    fn rebound_class(&mut self, def: &StmtFunctionDef) -> Result<TokenStream> {
        let Some(name) = self.class_parameter.clone() else {
            return Ok(TokenStream::new());
        };
        let stores = |stmt| analysis::stored_names(stmt).contains(&name.as_str());
        if !def.body.iter().any(stores) {
            return Ok(TokenStream::new());
        }
        let class = self.class.expect("a class method runs for a class");
        self.capture(|scope| {
            let value = program_class(class);
            scope.bind(name.as_str(), name.range, value, RustType::Class)
        })
    }

    // The names of the locals that the parameters of a function start with.
    fn parameter_names(&self, def: &StmtFunctionDef, sig: &Signature) -> Vec<String> {
        // A capture the body does not read only passes through to sibling
        // calls, so it must not shadow the body's own names.
        sig.captures
            .iter()
            .map(|capture| {
                if capture.direct {
                    capture.local.clone()
                } else {
                    inherited_key(&capture.id)
                }
            })
            .chain(
                parameters(def)
                    .skip(usize::from(self.implicit_parameter(def) == Implicit::Class))
                    .map(|param| param.name.to_string()),
            )
            .collect()
    }

    // Store each parameter that an earlier pass widened at its new type, and
    // return it with its first value.
    fn widen_objects(&mut self, names: &[String]) -> Vec<(String, TokenStream)> {
        names
            .iter()
            .filter_map(|name| {
                let widened = *self.widened.get(name)?;
                let local = self.locals.get_mut(name)?;
                let id = local.id();
                let value = expr::convert((quote!(#id), local.ty), widened)?;
                local.ty = widened;
                Some((name.clone(), value))
            })
            .collect()
    }

    // Move each parameter that a stored generator shares into its cell.
    fn share_parameters(&self, names: &[String]) -> Vec<TokenStream> {
        names
            .iter()
            .map(|name| &self.locals[name.as_str()])
            .filter(|local| local.storage == Storage::Cell)
            .map(|local| {
                let id = local.id();
                quote!(let #id = rt::Cell::new(#id);)
            })
            .collect()
    }

    // A return can widen the signature after callers have already used it.
    // Keep the runtime kind of a bool even when ty accepts it as an int.
    pub(super) fn return_value(&mut self, expr: &Expr, target: RustType) -> Result<TokenStream> {
        if analysis::unreachable(&self.model, expr.range()) {
            return Ok(expr::mismatch());
        }
        // The runtime reads `None` as `NotImplemented`.
        if analysis::builtin(&self.model, expr, "NotImplemented") {
            return Ok(quote!(None));
        }
        let value = if target == RustType::Iterable {
            self.iterable(expr)?
        } else {
            self.expr(expr)?
        };
        let wide = boundary(target);
        if wide != target && target.join(value.1) != target {
            let name = self
                .function
                .clone()
                .expect("only declared functions narrow");
            self.update_signature(self.module, &name, |sig| sig.returns = wide);
            self.returns = Some(wide);
            return self.converted(value, wide, expr.start());
        }
        self.converted(value, target, expr.start())
    }

    // Widen parameter `index` of the function being emitted to hold `ty`, and
    // return its new storage. Return `None` if its boundary type cannot.
    pub(super) fn widen_parameter(&mut self, index: usize, ty: RustType) -> Option<RustType> {
        let name = self.function.clone()?;
        let sig = &self.functions[&name];
        let declared = sig.params[index];
        let wide = match sig.captures.get(index) {
            // A def passes the cell of a captured variable, which every
            // function that shares it widens.
            Some(capture) if capture.cell => held(declared.join(ty)),
            _ => held(boundary(declared)),
        };
        if wide == declared || wide.join(ty) != wide {
            return None;
        }
        self.update_signature(self.module, &name, |sig| sig.params[index] = wide);
        self.retry = true;
        Some(wide)
    }

    // Bind the name that a def defines, once it has evaluated its defaults.
    // Calling by Rust path must not expose a function before Python's def,
    // so module state records a def that may not run, or one in a cycle.
    pub(super) fn define(&mut self, def: &StmtFunctionDef, key: &str) -> Result<()> {
        let name = def.name.as_str();
        if let Some(sig) = self.functions.get(key).cloned() {
            self.define_value(def, sig)?;
        }
        if self.returns.is_some() {
            self.bound.insert(name.to_owned());
            return Ok(());
        }
        if self.functions.get(key).is_some_and(|sig| sig.block) {
            self.global(self.module, name, RustType::None);
        }
        self.bind_import(name);
        Ok(())
    }

    // Keep local calls and calls from other modules on the same signature.
    pub(super) fn update_signature(
        &mut self,
        module: usize,
        name: &str,
        update: impl Fn(&mut Signature),
    ) {
        if module == self.module {
            let functions = Rc::make_mut(&mut self.functions);
            update(functions.get_mut(name).expect("declared function"));
        }
        update(
            Rc::make_mut(&mut self.shared.signatures)[module]
                .get_mut(name)
                .expect("declared function"),
        );
        self.shared.retry = true;
    }
}

/// The kind of the parameter at `index` among those that are not variadic.
pub(super) fn kind(parameters: &Parameters, index: usize) -> Kind {
    if index < parameters.posonlyargs.len() {
        Kind::PositionalOnly
    } else if index < parameters.posonlyargs.len() + parameters.args.len() {
        Kind::Positional
    } else {
        Kind::KeywordOnly
    }
}

// The parameters of `def` in the order of its signature: those that take
// one argument each, then `*args` and `**kwargs`.
pub(super) fn parameters(def: &StmtFunctionDef) -> impl Iterator<Item = &Parameter> {
    let parameters = &def.parameters;
    parameters
        .iter_non_variadic_params()
        .map(|param| &param.parameter)
        .chain(parameters.vararg.as_deref())
        .chain(parameters.kwarg.as_deref())
}

pub(super) fn wide_id(sig: &Signature) -> Ident {
    format_ident!("f{}_wide", sig.index)
}

// The type of the values that the `return` statements of `def` give, where a
// call returns `returns`. A generator hands its value over as a tagged one.
fn body_returns(def: &StmtFunctionDef, returns: RustType) -> RustType {
    if !analysis::yields(def) {
        returns
    } else if analysis::returns_value(def) {
        RustType::Value
    } else {
        RustType::None
    }
}

// Make the body of an `async` function that yields, whose name is `name`, the
// asynchronous generator that a call returns.
fn asynchronous(body: &TokenStream, returns: RustType, name: &str) -> TokenStream {
    let generator = quote!(rt::AsyncGenerator::new(#name, move |yields| async move {
        let yields = &yields;
        #body
    }));
    if returns == RustType::AsyncGenerator {
        quote!(Ok(#generator))
    } else {
        // An `AsyncIterator` can be an object too.
        quote!(Ok(Value::from(#generator)))
    }
}

// Make the body of a function that yields, whose `return` statements give
// `result`, the generator that a call returns.
fn suspended(body: &TokenStream, returns: RustType, result: RustType) -> TokenStream {
    let constructor = if result == RustType::Value {
        quote!(returning)
    } else {
        quote!(suspended)
    };
    let generator = quote!(rt::Generator::#constructor(move |yields| async move { #body }));
    if returns == RustType::Iterable {
        quote!(Ok(rt::Iterable::from(#generator)))
    } else {
        quote!(Ok(#generator))
    }
}
