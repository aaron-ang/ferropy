//! Emit assignments to several targets.

use std::collections::BTreeSet;

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, PythonVersion, helpers};
use ruff_text_size::{Ranged as _, TextRange};

use super::function::{Emitter, local_ident};
use super::sites::{self, ConstantUse};
use super::values::{Repr, Shape, Value};

impl Emitter<'_, '_> {
    /// Store the items of `value` in `targets`, which the tuple or list at
    /// `range` displays.
    pub(super) fn unpack(
        &mut self,
        range: TextRange,
        targets: &[Expr],
        value: Value,
    ) -> Result<TokenStream> {
        let (iterable, object) = (self.fresh("v"), value.into_object());
        let site = self.site(range, sites::UNPACK);
        let star = targets.iter().position(Expr::is_starred_expr);
        let items = site.on(&star.map_or_else(
            || quote!(unpack::sequence(&#iterable)),
            |star| quote!(unpack::starred(&#iterable, #star)),
        ));
        let mut names = Vec::new();
        let mut stores = TokenStream::new();
        for target in targets {
            let target = match target {
                Expr::Starred(starred) => &starred.value,
                target => target,
            };
            let name = self.fresh("v");
            let item = Value::object(quote!(#name));
            // A number stays the object it is until an operation gives a
            // native one, which the target then holds too.
            let repr = match target {
                Expr::Name(_) => self.shape(target).map_or(Repr::Obj, Shape::incoming),
                _ => Repr::Obj,
            };
            stores.extend(self.store(target, Value::new(item.into_repr(repr), repr))?);
            names.push(name);
        }
        names.reverse();
        // The value drops before the stores.
        Ok(quote!({
            let [#(#names),*] = { let #iterable = #object; #items };
            #stores
        }))
    }

    /// `target = value` where a tuple or list displays an item for each of
    /// several targets, which stores the items without building the tuple or
    /// list, or `None` for any other assignment.
    pub(super) fn assign_items(
        &mut self,
        target: &Expr,
        value: &Expr,
    ) -> Result<Option<TokenStream>> {
        let (Some(targets), Some(items)) = (elements(target), elements(value)) else {
            return Ok(None);
        };
        if targets.len() != items.len() || targets.iter().chain(items).any(Expr::is_starred_expr) {
            return Ok(None);
        }
        // `CPython` swaps two or three items of a tuple on its stack rather
        // than building the tuple. Before 3.14 it unpacks a constant tuple.
        let swaps = value.is_tuple_expr() && matches!(items.len(), 2 | 3);
        let db = self.model.db();
        let version = self.model.program_file().program(db).python_version(db);
        let constant = !items.iter().any(varies);
        if constant && !swaps {
            return Ok(None);
        }
        let names = names(targets);
        let mut code = TokenStream::new();
        let mut moves = TokenStream::new();
        let mut values = Vec::new();
        for item in items {
            let value = self.expr(item)?.unheld_list();
            let (name, repr) = (self.fresh("v"), value.repr);
            if let (Some(names), Expr::Name(local)) = (&names, item)
                && self.moves(&local.id, items, names)
            {
                let id = local.id.as_str();
                let local = local_ident(id);
                let check = self.site(item.range(), sites::LOCAL).on(&quote!(
                    #local.as_ref().ok_or_else(|| errors::unbound_local(py, #id))
                ));
                code.extend(quote!(let _ = #check;));
                moves.extend(quote!(let Some(#name) = #local.take() else { unreachable!() };));
            } else {
                let value = value.into_binding(repr);
                code.extend(quote!(let #name = #value;));
            }
            values.push((name, repr));
        }
        let mut stores = targets
            .iter()
            .zip(&values)
            .map(|(target, (name, repr))| self.store(target, Value::new(quote!(#name), *repr)))
            .collect::<Result<Vec<_>>>()?;
        if let Some(names) = names {
            let line = |target: &Expr| self.span(target.range()).line;
            let distinct = names.iter().collect::<BTreeSet<_>>().len() == names.len();
            // `CPython` swaps the stores to distinct locals on one line
            // instead of the items, which decides which old value it drops
            // first.
            if swaps
                && distinct
                && targets
                    .iter()
                    .all(|target| line(target) == line(&targets[0]))
            {
                stores.reverse();
            }
        } else {
            // If a store fails, the items left drop from the first to the
            // last, as in [`Emitter::unpack`].
            let names: Vec<_> = values.iter().rev().map(|(name, _)| name).collect();
            code.extend(quote!(let (#(#names,)*) = (#(#names,)*);));
        }
        let code = quote!({ #code #moves #(#stores)* });
        if !constant || version >= PythonVersion::PY314 {
            return Ok(Some(code));
        }
        let site = self.constant_site(value.range(), ConstantUse::Value);
        let index = site.index();
        let unpacked = self.store(target, Value::object(quote!(value)))?;
        Ok(Some(quote!(match frame.constant(#index)? {
            Some(value) => #unpacked,
            None => #code,
        })))
    }

    // Whether the assignment of `items` to the locals `targets` can move the
    // number that the local `name` holds out of it, once it has evaluated
    // every item. The assignment stores another value in the local, so the
    // number keeps one holder, and needs no object for two to share.
    fn moves(&self, name: &str, items: &[Expr], targets: &[&str]) -> bool {
        let reads = items
            .iter()
            .filter(|item| item.as_name_expr().is_some_and(|item| item.id == name));
        matches!(self.storage.get(name), Some(Repr::Int | Repr::Float))
            && targets.contains(&name)
            && reads.count() == 1
            // A loop target may hold a copy of a list's item.
            && !self.targets.contains_key(name)
    }
}

fn elements(expr: &Expr) -> Option<&[Expr]> {
    match expr {
        Expr::Tuple(tuple) => Some(&tuple.elts),
        Expr::List(list) => Some(&list.elts),
        _ => None,
    }
}

// The names that `targets` are, if every one is a name.
fn names(targets: &[Expr]) -> Option<Vec<&str>> {
    targets
        .iter()
        .map(|target| Some(target.as_name_expr()?.id.as_str()))
        .collect()
}

// Whether `expr` reads a variable or calls code, so that `CPython` never
// folds it into a constant.
fn varies(expr: &Expr) -> bool {
    helpers::any_over_expr(expr, |expr| match expr {
        Expr::Name(name) => name.id != "__debug__",
        expr => expr.is_call_expr() || expr.is_attribute_expr(),
    })
}
