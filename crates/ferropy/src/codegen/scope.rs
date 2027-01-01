//! Assign stable slots and emit declarations for Python function locals.

use std::{
    collections::{HashMap, HashSet},
    mem,
    rc::Rc,
};

use crate::hir::span::{Span, Spanned};
use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::comprehensions::Variable;
use super::{
    Emitter, Unsupported, classes,
    expr::{self, Typed, casts},
    functions, stmt, unwind,
};
use crate::analysis::{self, ownership::Operations};
use crate::hir::{
    nodes::{ExprNode, LambdaNode, NameNode, NamedExprNode},
    resolve,
};
use crate::rust_type::RustType;

// How code reads a module-level name kept as state, which decides the
// exception Python raises while the name is unbound.
#[derive(Clone, Copy)]
pub(super) enum Access {
    // A name in its own module's code.
    Name,
    // `module.name`.
    Attribute,
    // `from module import name`.
    Import,
}

// How a `lazy from` reads an already-bound value when the source module is
// already loaded.
pub(super) enum BoundGlobal {
    Constant(Typed),
    Slot { path: TokenStream, value: Typed },
}

fn narrow_global(load: TokenStream, storage: RustType, narrowed: RustType) -> Result<Typed> {
    let value = match storage {
        RustType::Optional(_) if narrowed == RustType::None => {
            (expr::discard(&load, quote!(())), RustType::None)
        }
        RustType::Optional(inner) if !matches!(narrowed, RustType::Optional(_)) => {
            (quote!(#load.unwrap()), *inner)
        }
        RustType::Value | RustType::Union(_) if narrowed != storage => expr::unbox(load, narrowed)?,
        // An iterable that holds a generator passes over its items.
        RustType::Iterable if narrowed == RustType::Generator => {
            (quote!(#load.iter()), RustType::Generator)
        }
        _ => (load, storage),
    };
    expr::cast(value, narrowed)
}

#[derive(Clone)]
pub(super) struct Local {
    slot: usize,
    pub(super) ty: RustType,
    mutable: bool,
    parameter: bool,
    pub(super) storage: Storage,
}

// Where a local keeps its value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Storage {
    Plain,
    // An `rt::Cell` that a stored generator or a nested function shares. A
    // parameter moves into its cell when the function starts.
    Cell,
    // The cell of a captured variable, which the caller passes.
    Handed,
}

impl Storage {
    fn shared(cell: bool) -> Self {
        if cell { Storage::Cell } else { Storage::Plain }
    }
}

impl Local {
    pub(super) fn id(&self) -> Ident {
        format_ident!("v{}", self.slot)
    }

    pub(super) fn cell(&self) -> bool {
        self.storage != Storage::Plain
    }

    // Whether dropping the value can close a generator, which runs its
    // `finally` clauses.
    pub(super) fn closes(&self) -> bool {
        matches!(
            self.ty,
            RustType::Generator
                | RustType::Iterable
                | RustType::Coroutine
                | RustType::AsyncGenerator
                | RustType::Future
        )
    }

    pub(super) fn borrowable(&self) -> bool {
        !self.cell() && !self.mutable && !self.ty.is_copy()
    }

    // Read the value of a shared variable named `name`.
    fn shared(&self, name: &str) -> TokenStream {
        let id = self.id();
        quote!(#id.get(#name)?)
    }

    pub(super) fn argument(&self, borrowed: bool) -> TokenStream {
        if borrowed {
            let (id, ty) = (self.id(), self.ty);
            quote!(#id: &#ty)
        } else {
            self.declaration()
        }
    }

    pub(super) fn declaration(&self) -> TokenStream {
        let (id, ty) = (self.id(), self.ty);
        if self.cell() && !self.parameter {
            return quote!(#id: rt::Cell<#ty> = rt::Cell::default());
        }
        if self.storage == Storage::Handed {
            return quote!(#id: rt::Cell<#ty>);
        }
        let qualifier = (self.mutable && !self.cell()).then(|| quote!(mut));
        quote!(#qualifier #id: #ty)
    }
}

// Report whether storage can be read at a narrowed type. Stores decide the
// kind of a stored number exactly, while ty widens a `float` result to
// `int | float`, so any numeric read fits numeric storage.
fn holds(storage: RustType, narrowed: RustType) -> bool {
    match (storage, narrowed) {
        _ if storage.join(narrowed) == storage => true,
        _ if storage.is_numeric() && narrowed.is_numeric() => true,
        (RustType::Object(_), RustType::Object(_) | RustType::Union(_)) => true,
        (RustType::Optional(inner), RustType::Optional(narrowed)) => holds(*inner, *narrowed),
        (RustType::Optional(inner), narrowed) => holds(*inner, narrowed),
        _ => false,
    }
}

fn unbound(name: NameNode<'_>) -> anyhow::Error {
    Unsupported::unbound(
        &name,
        format!("reading `{}` before every path assigns it", name.id()),
    )
}

// Read stored `place` at the type ty narrows it to. `read` emits the
// place for a read that takes the value, or with `false` borrows it.
fn load(
    place: &TokenStream,
    storage: RustType,
    narrowed: RustType,
    owned: bool,
    mut read: impl FnMut(bool) -> TokenStream,
) -> Result<Typed> {
    let owned = owned || casts(storage, narrowed);
    let value = if storage.is_copy() {
        place.clone()
    } else {
        read(owned)
    };
    let value = match storage {
        // ty proves a narrowed local holds a value, and the strict gate
        // rejects a read that a call could make stale.
        RustType::Optional(_) if narrowed == RustType::None => Ok((quote!(()), RustType::None)),
        RustType::Optional(inner) if !matches!(narrowed, RustType::Optional(_)) => {
            let value = if inner.is_copy() {
                quote!(#place.unwrap())
            } else {
                let value = if owned { value } else { read(true) };
                quote!(#value.unwrap())
            };
            Ok((value, *inner))
        }
        RustType::Value | RustType::Union(_) if narrowed != storage => {
            expr::unbox(if owned { value } else { read(true) }, narrowed)
        }
        RustType::Iterable if narrowed == RustType::Generator => {
            Ok((quote!(#value.iter()), RustType::Generator))
        }
        // A tagged number stays tagged when ty narrows it.
        _ => Ok((value, storage)),
    }?;
    expr::cast(value, narrowed)
}

// What a lambda's body needs bound at its start: its parameters and any
// locals that assignment expressions in its body bind.
pub(super) struct LambdaScope {
    pub(super) params: Vec<(Ident, RustType, bool)>,
    pub(super) locals: TokenStream,
}

impl Emitter<'_, '_> {
    // Re-emit when local storage widens. Each retry ascends a finite type lattice.
    pub(super) fn scope(
        &mut self,
        emit: impl Fn(&mut Self) -> Result<TokenStream>,
    ) -> Result<TokenStream> {
        let rejected = self.rejected.len();
        let silenced = self.silenced.len();
        self.widened.clear();
        self.cells.clear();
        self.shared_targets.clear();
        loop {
            self.retry = false;
            self.ownership = Operations::default();
            self.tries = 0;
            self.unwind_frames.clear();
            self.unwind_loops = 0;
            // Each pass checks the whole scope again.
            self.rejected.truncate(rejected);
            self.silenced.truncate(silenced);
            self.poisoned.clear();
            let item = emit(self)?;
            if !self.retry {
                return Ok(item);
            }
        }
    }

    // Bind the names that `expr`, evaluated where `before` was bound, binds
    // on every path, or on every path to `outcome`.
    pub(super) fn bind_named(
        &mut self,
        before: &HashSet<String>,
        expr: ExprNode<'_>,
        outcome: Option<bool>,
    ) {
        self.bound.clone_from(before);
        let names: Vec<_> = self
            .resolve()
            .named_bound(expr, outcome)
            .into_iter()
            .map(str::to_owned)
            .collect();
        self.bound.extend(names);
    }

    // Emit `name := value`, which produces the value it assigns.
    pub(super) fn named(&mut self, named: NamedExprNode<'_>) -> Result<Typed> {
        let Some(name) = named.target().as_name() else {
            bail!(
                "{}: unsupported assignment target",
                self.location(named.start())
            );
        };
        let (value, ty) = self.expr(named.value().as_ast())?;
        let value = stmt::ungroup(value);
        let assigned = if ty.is_copy() {
            quote!(value)
        } else {
            quote!(value.clone())
        };
        let assign = self.capture(|scope| scope.assign(name, assigned, ty))?;
        Ok((quote!(({ let value = #value; #assign value })), ty))
    }

    // Bind a name whose type is wrong because rejected code assigned it.
    pub(super) fn poison(&mut self, name: &str) {
        self.bound.insert(name.to_owned());
        self.poisoned.insert(name.to_owned());
    }

    pub(super) fn bind_parameter(&mut self, name: &str, ty: RustType) {
        let slot = self.locals.len();
        self.locals.insert(
            name.to_owned(),
            Local {
                slot,
                ty,
                mutable: false,
                parameter: true,
                storage: Storage::shared(self.cells.contains(name)),
            },
        );
        self.bound.insert(name.to_owned());
    }

    // Bind a captured variable that the caller passes as its cell.
    pub(super) fn bind_cell(&mut self, name: &str, ty: RustType) {
        self.cells.insert(name.to_owned());
        self.bind_parameter(name, ty);
        if let Some(local) = self.locals.get_mut(name) {
            local.storage = Storage::Handed;
        }
    }

    // Emit the body of a lambda with its parameters and assignment-expression
    // targets bound to fresh locals, shadowing any outer binding of the same
    // names until the body ends.
    pub(super) fn lambda_scope<T>(
        &mut self,
        lambda: LambdaNode<'_>,
        params: &[(&str, RustType)],
        emit: impl Fn(&mut Self) -> Result<T>,
    ) -> Result<(T, LambdaScope)> {
        let targets = self.resolve().lambda_walrus_targets(lambda);
        let mut walrus_names = Vec::new();
        for &name in &targets {
            if !params.iter().any(|&(param, _)| param == name) && !walrus_names.contains(&name) {
                walrus_names.push(name);
            }
        }
        let depth = self.comprehensions.len();
        let all_names = params
            .iter()
            .map(|&(name, _)| name)
            .chain(walrus_names.iter().copied())
            .collect::<Vec<_>>();

        let mut saved = Vec::with_capacity(all_names.len());
        let mut saved_widened = Vec::with_capacity(all_names.len());
        for &name in &all_names {
            let shadowed = self.locals.remove(name);
            let bound = self.bound.remove(name);
            let poisoned = self.poisoned.remove(name);
            saved.push((name, shadowed, bound, poisoned));
            saved_widened.push((name, self.widened.remove(name)));
            self.lambda_locals.push((name.to_owned(), depth));
        }
        let outer_rebinding = mem::replace(
            &mut self.rebinding,
            targets.iter().copied().map(str::to_owned).collect(),
        );
        let rejected = self.rejected.len();
        let silenced = self.silenced.len();

        let mut param_types: Vec<RustType> = params.iter().map(|&(_, ty)| ty).collect();
        let mut local_widened: HashMap<String, RustType> = HashMap::new();
        let result = loop {
            let ids = self.prepare_lambda_pass(params, &param_types, &walrus_names, &local_widened);
            let prev_retry = self.retry;
            self.retry = false;
            self.rejected.truncate(rejected);
            self.silenced.truncate(silenced);

            let emitted = emit(self);

            let mut retry_lambda = false;
            for (index, &(name, _)) in params.iter().enumerate() {
                if let Some(local) = self.locals.get(name)
                    && local.ty != param_types[index]
                {
                    param_types[index] = local.ty;
                    retry_lambda = true;
                }
            }
            for &name in &walrus_names {
                if let Some(&ty) = self.widened.get(name)
                    && local_widened.get(name) != Some(&ty)
                {
                    local_widened.insert(name.to_owned(), ty);
                    retry_lambda = true;
                }
            }
            if emitted.is_ok() && retry_lambda {
                self.retry = prev_retry;
                continue;
            }
            self.retry |= prev_retry;
            let scope = self.finish_lambda_scope(params, &ids, &walrus_names);
            break emitted.map(|value| (value, scope));
        };

        self.rebinding = outer_rebinding;
        for (name, previous) in saved_widened {
            match previous {
                Some(ty) => self.widened.insert(name.to_owned(), ty),
                None => self.widened.remove(name),
            };
        }
        for (name, shadowed, bound, poisoned) in saved.into_iter().rev() {
            self.lambda_locals.pop();
            match shadowed {
                Some(local) => self.locals.insert(name.to_owned(), local),
                None => self.locals.remove(name),
            };
            if bound {
                self.bound.insert(name.to_owned());
            } else {
                self.bound.remove(name);
            }
            if poisoned {
                self.poisoned.insert(name.to_owned());
            } else {
                self.poisoned.remove(name);
            }
        }
        result
    }

    fn prepare_lambda_pass(
        &mut self,
        params: &[(&str, RustType)],
        param_types: &[RustType],
        walrus_names: &[&str],
        local_widened: &HashMap<String, RustType>,
    ) -> Vec<Ident> {
        for &name in walrus_names {
            self.locals.remove(name);
            self.bound.remove(name);
            self.poisoned.remove(name);
        }
        let first = self.next_slot();
        let mut ids = Vec::with_capacity(params.len());
        for (offset, (&(name, _), &ty)) in params.iter().zip(param_types).enumerate() {
            let local = Local {
                slot: first + offset,
                ty,
                mutable: false,
                parameter: true,
                storage: Storage::Plain,
            };
            ids.push(local.id());
            self.locals.insert(name.to_owned(), local);
            self.bound.insert(name.to_owned());
            self.poisoned.remove(name);
        }
        for (name, &ty) in local_widened {
            self.widened.insert(name.clone(), ty);
        }
        ids
    }

    fn finish_lambda_scope(
        &self,
        params: &[(&str, RustType)],
        ids: &[Ident],
        walrus_names: &[&str],
    ) -> LambdaScope {
        let param_info = params
            .iter()
            .zip(ids)
            .map(|(&(name, _), id)| {
                let local = &self.locals[name];
                (id.clone(), local.ty, local.mutable)
            })
            .collect();
        let mut walrus_locals: Vec<&Local> = walrus_names
            .iter()
            .filter_map(|&name| self.locals.get(name))
            .collect();
        walrus_locals.sort_by_key(|local| local.slot);
        let declarations = walrus_locals
            .into_iter()
            .map(Local::declaration)
            .collect::<Vec<_>>();
        LambdaScope {
            params: param_info,
            locals: quote!(#(let #declarations;)*),
        }
    }

    fn next_slot(&self) -> usize {
        let slots = self.locals.values().map(|local| local.slot + 1);
        slots.max().unwrap_or(0)
    }

    // Report whether `name` is a local of a lambda that is nearer than any
    // comprehension binding the same name.
    fn lambda_local(&self, name: &str) -> bool {
        let frame = self.frame(name);
        self.lambda_locals
            .iter()
            .rfind(|(local, _)| local == name)
            .is_some_and(|&(_, depth)| frame.is_none_or(|frame| depth > frame))
    }

    // Return a bound local's storage, ignoring narrowing. A runtime test
    // reads the stored value directly.
    pub(super) fn stored(&self, name: NameNode<'_>) -> Option<Typed> {
        let key = name.id();
        if !self.lambda_local(key)
            && let Some(variable) = self.comprehension_variable(key)
        {
            return match variable {
                Variable::Bound(_) if !matches!(self.shared_variable(name), Ok(None)) => None,
                Variable::Bound(stored) => Some(stored),
                Variable::Unbound => None,
            };
        }
        let local = self.locals.get(key).filter(|local| {
            !local.cell()
                && self.bound.contains(key)
                && !self.poisoned.contains(key)
                && !self.rebinding.contains(key)
        })?;
        let id = local.id();
        Some((quote!(#id), local.ty))
    }

    // Read the first parameter of the function being emitted for the code at
    // `range`, unless the function shares or deletes it.
    pub(super) fn first_parameter(&mut self, range: Span, owned: bool) -> Option<Typed> {
        let (name, local) = self
            .locals
            .iter()
            .find(|(_, local)| local.slot == 0 && local.parameter)?;
        if !self.bound.contains(name) || local.cell() || self.poisoned.contains(name) {
            return None;
        }
        let (id, ty) = (local.id(), local.ty);
        let value = if owned && self.outlives(local, ty) {
            quote!(#id.clone())
        } else if owned {
            self.ownership.read(id, range.into_text_range())
        } else {
            self.ownership.borrow(id, range.into_text_range())
        };
        Some((value, ty))
    }

    // Report whether `local` keeps its value after the last read. Moving the
    // value out would run a generator's `finally` clauses or a `__del__` while
    // Python still keeps it.
    fn outlives(&self, local: &Local, storage: RustType) -> bool {
        local.closes() || self.classes.finalizes() && classes::nests(storage)
    }

    // Read the value of a local that a nested function reads, at its
    // storage type.
    pub(super) fn captured(&self, name: &str) -> Option<Typed> {
        let local = self
            .locals
            .get(name)
            .filter(|_| self.bound.contains(name) && !self.poisoned.contains(name))?;
        let id = local.id();
        let value = if local.cell() {
            local.shared(name)
        } else if local.ty.is_copy() {
            quote!(#id)
        } else {
            quote!(#id.clone())
        };
        Some((value, local.ty))
    }

    // Read a local at the type ty narrows it to. A borrowed read returns the
    // local itself when no conversion is needed, so the caller must not move it.
    pub(super) fn read(&mut self, name: NameNode<'_>, owned: bool) -> Result<Typed> {
        let key = name.id();
        let parameter = self.lambda_local(key);
        if !parameter && let Some(variable) = self.comprehension_variable(key) {
            let Variable::Bound((place, storage)) = variable else {
                return Err(unbound(name));
            };
            let narrowed = self.ty(&name)?;
            if !holds(storage, narrowed) {
                bail!(
                    "{}: `{key}` narrowed to {narrowed}",
                    self.location(name.start())
                );
            }
            if let Some(value) = self.shared_variable(name)? {
                return load(&value, storage, narrowed, owned, |_| value.clone());
            }
            return load(&place, storage, narrowed, owned, |owned| {
                if owned {
                    quote!(#place.clone())
                } else {
                    place.clone()
                }
            });
        }
        if !parameter && let Some(value) = self.class_name(name)? {
            return Ok(value);
        }
        if !parameter && let Some(value) = self.class_reference_name(name)? {
            return Ok(value);
        }
        if !parameter && analysis::implicit(&self.model, name.as_ast()) {
            return self.module_attribute(name);
        }
        // The gate rejected the read. Continue with ty's type to collect
        // further rejections.
        if !parameter && self.program.reads_alias_name(self.module, name.as_ast()) {
            return Ok((quote!(unreachable!()), self.ty(&name)?));
        }
        // A lambda's parameter is a local, even in module code.
        let function = parameter || self.returns.is_some();
        // Functions can bind a name that the module's own code has not, or
        // has deleted.
        let state = if function {
            self.declared.contains(key)
                || !self.bound.contains(key) && self.resolve().is_module_level(name)
        } else {
            !self.bound.contains(key) && self.rebound.contains(key)
        };
        if !parameter && state && !self.poisoned.contains(key) {
            self.check_builtin_fallback(name)?;
            let narrowed = self.ty(&name)?;
            return self.read_global(self.module, key, narrowed, Access::Name);
        }
        // A stored generator's step checks a shared variable when it runs.
        let live = !parameter && self.generating > 0 && self.cells.contains(key);
        if !self.bound.contains(key) && !live {
            return Err(unbound(name));
        }
        let narrowed = self.ty(&name)?;
        // Continue with ty's type to collect further rejections.
        if self.poisoned.contains(key) {
            return Ok((quote!(unreachable!()), narrowed));
        }
        if !function && let Some(constant) = self.read_constant(self.module, key, narrowed) {
            return Ok(constant);
        }
        if !function && self.is_global(key) {
            return self.read_global(self.module, key, narrowed, Access::Name);
        }
        if live && !self.locals.contains_key(key) {
            self.add_local(key, narrowed);
        }
        let Some(local) = self.locals.get(key) else {
            return self.read_unstored(name, narrowed);
        };
        let storage = local.ty;
        let storage = if holds(storage, narrowed) {
            storage
        } else {
            self.widen(key, name.range(), narrowed)?
        };
        let local = &self.locals[key];
        if local.cell() {
            let place = local.shared(key);
            return load(&place, storage, narrowed, owned, |_| place.clone());
        }
        let id = local.id();
        // Take the value out before the statement binds the name again.
        if self.rebinding.contains(key) {
            let place = if storage.is_copy() {
                quote!(({ #id }))
            } else {
                quote!(#id.clone())
            };
            return load(&place, storage, narrowed, owned, |_| place.clone());
        }
        let range = name.range();
        let kept = self.outlives(local, storage);
        load(&quote!(#id), storage, narrowed, owned, |owned| {
            if owned && kept {
                quote!(#id.clone())
            } else if owned {
                self.ownership.read(id.clone(), range.into_text_range())
            } else {
                self.ownership.borrow(id.clone(), range.into_text_range())
            }
        })
    }

    // Report whether the code being emitted keeps the name it binds as module
    // state.
    fn binds_global(&self, name: &str) -> bool {
        if self.lambda_local(name) {
            return false;
        }
        if self.returns.is_some() {
            self.declared.contains(name)
        } else {
            self.is_global(name) || self.rebound.contains(name)
        }
    }

    // Python looks a global up in the module and then in `builtins`. A
    // function can run before the module binds a global, so it may read a
    // module-level name that a builtin shares only if the module binds the
    // name before any code that could call the function. The caller checks
    // that the name is module-level and read in a function.
    pub(super) fn check_builtin_fallback(&self, name: NameNode<'_>) -> Result<()> {
        let key = name.id();
        if self.early.contains(key) || !resolve::is_python_builtin(key, self.python().minor) {
            return Ok(());
        }
        Err(Unsupported::unbound(
            &name,
            format!(
                "reading `{key}`, which shadows a builtin, in a function that can run before the module binds it"
            ),
        ))
    }

    // Read a module attribute that Python sets before the module's code runs.
    // Native code checks every `assert`, so `__debug__` is true.
    fn module_attribute(&self, name: NameNode<'_>) -> Result<Typed> {
        match name.id() {
            "__name__" => {
                let module = &self.program.modules[self.module].name;
                Ok((quote!(String::from(#module)), RustType::String))
            }
            "__debug__" => Ok((quote!(true), RustType::Bool)),
            _ => Err(Unsupported::operation(
                &name,
                format!("reading `{}`", name.id()),
            )),
        }
    }

    // Read a bound name that has no storage. It names a class of an import that
    // the gate rejected, or one that several statements can bind.
    fn read_unstored(&self, name: NameNode<'_>, narrowed: RustType) -> Result<Typed> {
        if narrowed != RustType::Class {
            bail!(
                "{}: `{}` has no storage",
                self.location(name.start()),
                name.id()
            );
        }
        // The import is already reported.
        if self.shared.rejected() {
            return Ok((quote!(unreachable!()), narrowed));
        }
        Err(Unsupported::operation(
            &name,
            format!(
                "reading the class `{}`, which several statements can bind",
                name.id()
            ),
        ))
    }

    // Imported modules retain every name. The entry retains globals read by
    // functions or bound by a lazy import.
    pub(super) fn is_global(&self, name: &str) -> bool {
        self.module != 0
            || self
                .shared
                .globals
                .contains_key(&(self.module, name.to_owned()))
            || self.program.modules[self.module].lazy_names.contains(name)
    }

    // Return the path and storage of a module-level name kept as state,
    // creating it with storage for `ty` on first use.
    pub(super) fn global(&mut self, module: usize, name: &str, ty: RustType) -> Typed {
        let shared = &mut *self.shared;
        let key = (module, name.to_owned());
        let (slot, storage) = shared.globals.get(&key).copied().unwrap_or_else(|| {
            // A module binds a name without a value only once a slot
            // exists, so emit an earlier module again.
            shared.retry |= module < self.module && ty == RustType::None;
            // The entry kept the name in a local, so nothing stores it
            // here. Emit the entry again to store it.
            shared.retry |= module == 0 && shared.unshared.contains(name);
            let slots = shared.slots.entry(module).or_default();
            *slots += 1;
            let global = (*slots - 1, ty);
            Rc::make_mut(&mut shared.globals).insert(key, global);
            global
        });
        let id = format_ident!("G{slot}");
        let path = if module == self.module {
            quote!(#id)
        } else {
            self.shared.path(module, &id)
        };
        (path, storage)
    }

    // Widen a global's storage so it also holds `ty`, and return the storage.
    // Other modules may have read it already, so the program emits again.
    pub(super) fn widen_global(&mut self, module: usize, name: &str, ty: RustType) -> RustType {
        let key = (module, name.to_owned());
        let (slot, stored) = self.shared.globals[&key];
        // A `del` or a check that a name is bound creates storage before any
        // value is known. The strict gate rejects a name that holds both
        // `None` and an iterable.
        let joined = match (stored, ty) {
            (RustType::None, RustType::Iterable) => ty,
            (storage, _) => storage.join(ty),
        };
        if joined != stored {
            Rc::make_mut(&mut self.shared.globals).insert(key, (slot, joined));
            self.shared.retry = true;
        }
        joined
    }

    // Read a module-level name kept as state at the type ty narrows it to.
    // The strict gate rejects a read that a call could make stale after ty's
    // narrowing test.
    pub(super) fn read_global(
        &mut self,
        module: usize,
        name: &str,
        narrowed: RustType,
        access: Access,
    ) -> Result<Typed> {
        // A function can read `module.name` before the import runs, which
        // only module state detects. Elsewhere the module has run unless an
        // import cycle is still initializing it. Cyclic modules never
        // register constants, so their reads always check module state.
        let checked = matches!(access, Access::Attribute) && self.returns.is_some();
        if !checked && let Some(constant) = self.read_constant(module, name, narrowed) {
            return Ok(constant);
        }
        let (path, storage) = self.global(module, name, narrowed);
        let storage = if holds(storage, narrowed) {
            storage
        } else {
            self.widen_global(module, name, narrowed)
        };
        let target = &self.program.modules[module];
        let owner = &target.name;
        let load = match access {
            Access::Name => quote!(rt::Global::name(&#path, #name)?),
            Access::Attribute => quote!(rt::Global::attribute(&#path, #owner, #name)?),
            Access::Import => quote!(rt::Global::import(&#path, #owner, #name)?),
        };
        narrow_global(load, storage, narrowed)
    }

    // Read an already-bound value from `module`'s state for a `lazy from`
    // statement when `module` is already loaded.
    pub(super) fn read_bound_global(
        &mut self,
        module: usize,
        name: &str,
        narrowed: RustType,
    ) -> Result<BoundGlobal> {
        if let Some(constant) = self.read_constant(module, name, narrowed) {
            return Ok(BoundGlobal::Constant(constant));
        }
        let (path, storage) = self.global(module, name, narrowed);
        let storage = if holds(storage, narrowed) {
            storage
        } else {
            self.widen_global(module, name, narrowed)
        };
        let value = narrow_global(quote!(bound), storage, narrowed)?;
        Ok(BoundGlobal::Slot { path, value })
    }

    // Widen a local's storage so it also holds `ty`, and return the storage.
    pub(super) fn widen(&mut self, key: &str, node: Span, ty: RustType) -> Result<RustType> {
        let local = &self.locals[key];
        let joined = local.ty.join(ty);
        if joined == local.ty {
            return Ok(joined);
        }
        if self.lambda_local(key) {
            self.locals.get_mut(key).expect("local exists").ty = joined;
            self.widened.insert(key.to_owned(), joined);
            self.retry = true;
            return Ok(joined);
        }
        // A method takes `self` as an object of one class, while another object
        // of type `Self` can have any subclass.
        let object = matches!(
            (local.ty, joined),
            (RustType::Object(_), RustType::Object(_))
        );
        if local.parameter && !(object && local.storage != Storage::Handed) {
            // Parameters take the first slots, in order.
            if let Some(storage) = self.widen_parameter(local.slot, ty) {
                self.locals.get_mut(key).expect("local exists").ty = storage;
                return Ok(storage);
            }
            return Err(Unsupported::operation(
                &node,
                format!("changing the type of parameter `{key}`"),
            ));
        }
        self.locals.get_mut(key).expect("local exists").ty = joined;
        self.widened.insert(key.to_owned(), joined);
        self.retry = true;
        Ok(joined)
    }

    pub(super) fn assign(
        &mut self,
        name: NameNode<'_>,
        value: TokenStream,
        ty: RustType,
    ) -> Result<()> {
        self.bind(name.id(), name.range(), value, ty)
    }

    pub(super) fn bind(
        &mut self,
        key: &str,
        node: Span,
        value: TokenStream,
        ty: RustType,
    ) -> Result<()> {
        let lambda_local = self.lambda_local(key);
        if !lambda_local && self.bind_comprehension(key, &value, ty) {
            return Ok(());
        }
        if self.binds_global(key) {
            let (path, _) = self.global(self.module, key, ty);
            let storage = self.widen_global(self.module, key, ty);
            let value =
                expr::convert((value, ty), storage).expect("storage holds every assigned type");
            self.bound.insert(key.to_owned());
            self.poisoned.remove(key);
            let value = stmt::ungroup(value);
            self.push(quote!(rt::Global::store(&#path, #value);));
            return Ok(());
        }
        let reassigned = self.locals.contains_key(key);
        let repeated = self.loop_depth > 0 || !self.comprehensions.is_empty();
        if !lambda_local && self.returns.is_none() && !self.shared.unshared.contains(key) {
            Rc::make_mut(&mut self.shared.unshared).insert(key.to_owned());
        }
        if !reassigned {
            self.add_local(key, ty);
        }
        let storage = self.widen(key, node, ty)?;
        let value = expr::convert((value, ty), storage).expect("storage holds every assigned type");
        let local = self.locals.get_mut(key).expect("local exists");
        local.mutable |= repeated || reassigned;
        let (id, cell) = (local.id(), local.cell());
        self.bound.insert(key.to_owned());
        self.poisoned.remove(key);
        let value = Operations::owned(value);
        let value = stmt::ungroup(value);
        if cell {
            self.push(quote!(#id.set(#value);));
        } else {
            self.push(quote!(#id = #value;));
        }
        Ok(())
    }

    // Add a local at the storage an earlier pass widened it to, or else `ty`.
    pub(super) fn add_local(&mut self, key: &str, ty: RustType) {
        let ty = self.widened.get(key).copied().unwrap_or(ty);
        let cell = !self.lambda_local(key) && self.cells.contains(key);
        // A wide copy shares cells with the wide copies of the functions it
        // calls, which take every parameter wide.
        let ty = if cell && self.wide_body {
            functions::boundary(ty)
        } else {
            ty
        };
        let local = Local {
            slot: self.next_slot(),
            ty,
            mutable: false,
            parameter: false,
            storage: Storage::shared(cell),
        };
        self.locals.insert(key.to_owned(), local);
    }

    // Bind the exception that an `except` clause names, and unbind the name
    // wherever control leaves the clause. Rust tells where a local that no
    // other code shares is bound.
    pub(super) fn bind_caught(
        &mut self,
        key: &str,
        range: Span,
        value: TokenStream,
        ty: RustType,
    ) -> Result<()> {
        self.bind(key, range, value, ty)?;
        let clear = if self.binds_global(key) {
            let (path, _) = self.global(self.module, key, ty);
            quote!(rt::Global::clear(&#path))
        } else {
            self.release_deleted(key);
            let local = &self.locals[key];
            if !local.cell() {
                return Ok(());
            }
            let id = local.id();
            quote!(#id.clear())
        };
        self.push(quote!(let _unbind = rt::Unbind(|| #clear);));
        Ok(())
    }

    // Unbind a name that every path has bound. Reads of a local then fail
    // to emit, while module state keeps a global unbound for functions.
    pub(super) fn unbind(&mut self, name: NameNode<'_>) -> Result<()> {
        let key = name.id();
        let global = self.binds_global(key);
        // Another function can bind or delete the name first.
        let rebound = global && self.rebound.contains(key);
        if !self.bound.contains(key) && !rebound {
            return Err(Unsupported::unbound(
                &name,
                format!("deleting `{key}` before every path assigns it"),
            ));
        }
        // Python reads the builtin again once the module's name is gone.
        if (global || self.returns.is_none())
            && resolve::is_python_builtin(key, self.python().minor)
        {
            return Err(Unsupported::operation(
                &name,
                format!("deleting `{key}`, which shadows a builtin,"),
            ));
        }
        if global {
            let (path, _) = self.global(self.module, key, RustType::None);
            if rebound {
                self.push(quote!(rt::Global::delete(&#path, #key)?;));
            } else {
                self.push(quote!(rt::Global::clear(&#path);));
            }
        } else if let Some(local) = self.locals.get(key) {
            let id = local.id();
            if local.cell() {
                self.push(quote!(#id.clear();));
            } else if local.closes() && !local.parameter {
                self.push(quote!(drop(#id);));
            }
        }
        self.release_deleted(key);
        self.bound.remove(key);
        Ok(())
    }

    // Emit `name = name + right` or `name += right` on a `str` local as an
    // append, and report whether it applies. Python builds a new string, but
    // each local owns its `String`, so no other name sees the change, and an
    // exception while evaluating `right` leaves the local as it was.
    pub(super) fn append(
        &mut self,
        name: NameNode<'_>,
        left: ExprNode<'_>,
        right: ExprNode<'_>,
    ) -> Result<bool> {
        let key = name.id();
        if self.binds_global(key) {
            return Ok(false);
        }
        let Some((id, RustType::String)) = self.stored(name) else {
            return Ok(false);
        };
        if self.ty(&left)? != RustType::String || self.ty(&right)? != RustType::String {
            return Ok(false);
        }
        // Reading the local itself borrows it, which the append cannot.
        let text = match right.as_name() {
            Some(other) if other.id() == name.id() => {
                let (value, _) = self.expr(right.as_ast())?;
                quote!(&#value)
            }
            _ => self.text(right.as_ast())?,
        };
        self.locals
            .get_mut(key)
            .expect("a stored name is a local")
            .mutable = true;
        self.push(quote!(#id.push_str(#text);));
        Ok(true)
    }

    pub(super) fn finish_body(
        &mut self,
        parameters: &[Ident],
        borrowed: &[Ident],
        body: &TokenStream,
    ) -> Result<TokenStream> {
        let locals = self.finish_scope(parameters.len());
        let operations = mem::take(&mut self.ownership);
        let body = operations.finish(
            parameters,
            borrowed,
            quote!(#locals #body),
            // The analysis does not follow an exception to the code that
            // handles it.
            self.tries == 0
                && !self.shared.rejected()
                && self.rejected.is_empty()
                && !self.retry
                && !self.shared.retry,
        )?;
        if self.tries == 0 {
            return Ok(body);
        }
        unwind::route(&body)
    }

    pub(super) fn return_expr(&self, value: &TokenStream) -> TokenStream {
        for frame in self.unwind_frames.iter().rev() {
            if let unwind::ActiveFrame::Finally(label) = frame {
                return quote!(break #label rt::Exit::Return(#value));
            }
        }
        quote!(return Ok(#value))
    }

    pub(super) fn raise_expr(&self, error: &TokenStream) -> TokenStream {
        for frame in self.unwind_frames.iter().rev() {
            match frame {
                unwind::ActiveFrame::Try(label) => return quote!(break #label #error),
                unwind::ActiveFrame::Finally(label) => {
                    return quote!(break #label rt::Exit::Raise(#error));
                }
                unwind::ActiveFrame::Loop => {}
            }
        }
        quote!(return Err(#error))
    }

    pub(super) fn break_expr(&self) -> TokenStream {
        for frame in self.unwind_frames.iter().rev() {
            match frame {
                unwind::ActiveFrame::Finally(label) => {
                    return quote!(break #label rt::Exit::Break);
                }
                unwind::ActiveFrame::Loop => break,
                unwind::ActiveFrame::Try(_) => {}
            }
        }
        let label = &self.exits.after;
        quote!(break #label)
    }

    pub(super) fn continue_expr(&self) -> TokenStream {
        for frame in self.unwind_frames.iter().rev() {
            match frame {
                unwind::ActiveFrame::Finally(label) => {
                    return quote!(break #label rt::Exit::Continue);
                }
                unwind::ActiveFrame::Loop => break,
                unwind::ActiveFrame::Try(_) => {}
            }
        }
        let label = &self.exits.next;
        quote!(continue #label)
    }

    // Hoist declarations because Python locals have function scope.
    pub(super) fn finish_scope(&mut self, parameters: usize) -> TokenStream {
        let mut locals = self.locals.values().collect::<Vec<_>>();
        locals.sort_by_key(|local| local.slot);
        let declarations = locals
            .into_iter()
            .skip(parameters)
            .map(Local::declaration)
            .collect::<Vec<_>>();
        self.locals.clear();
        self.bound.clear();
        self.poisoned.clear();
        quote!(#(let #declarations;)*)
    }
}
