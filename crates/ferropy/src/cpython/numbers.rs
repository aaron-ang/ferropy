//! Lists of numbers that a local builds from a display and holds natively,
//! as `list::Numbers`, until code needs the list as an object.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens as _, quote};
use ruff_python_ast::{
    ExceptHandler, Expr, ExprContext, ExprList, ExprSubscript, Operator, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged as _, TextRange};

use super::function::{Emitter, local_ident};
use super::ident;
use super::sites::{self, ConstantUse};
use super::values::{self, Item, Repr, Reshare, Shape, Slot, Value};

impl Emitter<'_, '_> {
    /// The locals of `def` that hold their lists natively, and how each
    /// holds its items. Every binding of such a local is the only target of
    /// an assignment from a list display, and every item that the function
    /// puts in the list, by the display, `append` or a store, is a number.
    /// Any other use of the list takes it as an object, so the choice only
    /// decides where native code runs, never what it does.
    pub(super) fn native_lists(&self, def: &StmtFunctionDef) -> BTreeMap<String, Item> {
        let mut find = Find {
            emitter: self,
            displays: BTreeSet::new(),
            excluded: def
                .parameters
                .iter_non_variadic_params()
                .map(|param| param.name().to_string())
                .collect(),
            items: BTreeMap::new(),
        };
        find.visit_body(&def.body);
        let Find {
            displays,
            excluded,
            items,
            ..
        } = find;
        displays
            .into_iter()
            .filter(|name| !excluded.contains(name))
            .filter_map(|name| {
                let shapes = items.get(&name)?;
                let mut item = Item::Int;
                for shape in shapes {
                    match shape {
                        Some(Shape::Bool | Shape::Int) => {}
                        Some(Shape::Float) => item = Item::Float,
                        _ => return None,
                    }
                }
                Some((name, item))
            })
            .collect()
    }

    // The local that `expr` names, if it holds its list natively, how it
    // holds its items, and code that raises `UnboundLocalError` where
    // `expr` reads it if it is unbound.
    fn native_list<'e>(&mut self, expr: &'e Expr) -> Option<(&'e str, Item, TokenStream)> {
        let Expr::Name(name) = expr else {
            return None;
        };
        let Some(&Repr::List(item)) = self.storage.get(name.id.as_str()) else {
            return None;
        };
        let local = local_ident(&name.id);
        let id = name.id.as_str();
        let site = self.site(name.range, sites::LOCAL);
        let check = site.on(&quote!(
            #local.as_ref().map(|_| ()).ok_or_else(|| errors::unbound_local(py, #id))
        ));
        Some((id, item, quote!(#check;)))
    }

    // The list that the local `name` holds natively, once code has checked
    // that it is bound.
    fn list(name: &str) -> TokenStream {
        let local = local_ident(name);
        quote!(#local.as_mut().ok_or_else(|| errors::unbound_local(py, #name))?)
    }

    /// `[...]` assigned to a local that holds its list natively, with items
    /// held as `item`.
    pub(super) fn native_display(&mut self, list: &ExprList, item: Item) -> Result<Value> {
        let mut items = Vec::new();
        for element in &list.elts {
            if element.is_starred_expr() {
                return Err(Self::block(element.range(), "a starred item"));
            }
            items.push(self.expr(element)?.into_binding(item.repr()));
        }
        // `CPython` folds a display of enough constants into one constant
        // tuple, whose items the list then shares.
        let site = self.constant_site(list.range, ConstantUse::List);
        let index = site.index();
        let copy = site.on(&quote!(list::Numbers::copy(&value)));
        Ok(Value::new(
            quote!({
                match frame.constant(#index)? {
                    Some(value) => #copy,
                    None => list::Numbers::new(vec![#(#items),*]),
                }
            }),
            Repr::List(item),
        ))
    }

    /// `xs.append(item)` on a local that holds its list natively, or `None`
    /// for any other call.
    pub(super) fn native_append(
        &mut self,
        list: &Expr,
        args: &[Expr],
        range: TextRange,
    ) -> Result<Option<Value>> {
        let [arg] = args else {
            return Ok(None);
        };
        let Some((name, item, check)) = self.native_list(list) else {
            return Ok(None);
        };
        let name = name.to_owned();
        let value = self.expr(arg)?.into_binding(item.repr());
        let list = Self::list(&name);
        let call = self
            .site(range, sites::CALL)
            .on(&quote!(#list.append(py, x)));
        Ok(Some(Value::object(
            quote!({ #check let x = #value; #call }),
        )))
    }

    /// `len(xs)` of a local that holds its list natively, where `len` is
    /// the code that loads `len`, or `None` for any other argument.
    pub(super) fn native_len(
        &mut self,
        len: &TokenStream,
        arg: &Expr,
        range: TextRange,
    ) -> Option<Value> {
        let (name, _, check) = self.native_list(arg)?;
        let list = Self::list(name);
        // Any `len` but the builtin takes the list as an object.
        let copies = self.share_copies(name);
        let copies = (!copies.is_empty()).then(|| quote!(if !list::is_len(&f) { #copies }));
        let call = self.site(range, sites::CALL).on(&quote!(#list.len(&f)));
        Some(Value::new(
            quote!({ let f = #len; #check #copies #call }),
            Repr::Int,
        ))
    }

    // The native list and the key of `subscript`, an item of a local that
    // holds its list natively with an `int` key.
    fn native_item(
        &mut self,
        subscript: &ExprSubscript,
    ) -> Result<Option<(String, Item, TokenStream, TokenStream)>> {
        if !self.shape(&*subscript.slice).is_ok_and(Shape::integral) {
            return Ok(None);
        }
        let Some((name, item, check)) = self.native_list(&subscript.value) else {
            return Ok(None);
        };
        let name = name.to_owned();
        let key = self.expr(&subscript.slice)?.into_repr(Repr::Int);
        Ok(Some((name, item, check, key)))
    }

    /// `xs[k]` on a local that holds its list natively, or `None` for any
    /// other subscript.
    pub(super) fn native_subscript(&mut self, subscript: &ExprSubscript) -> Result<Option<Value>> {
        let Some((name, item, check, key)) = self.native_item(subscript)? else {
            return Ok(None);
        };
        let list = Self::list(&name);
        let site = self.site(subscript.range, sites::SUBSCRIPT);
        let get = site.on(&quote!(#list.get(py, &k)));
        let share = site.on(&quote!(#list.get_shared(py, &k)));
        let load = site.on(&quote!(#list.get_slot(py, &k)));
        let slot = Slot {
            load: quote!({ #check let k = #key; #load }),
            list: local_ident(&name).into_token_stream(),
            local: name,
        };
        Ok(Some(Value::item(
            quote!({ #check let k = #key; #get }),
            item.repr(),
            quote!({ #check let k = #key; #share }),
            slot,
        )))
    }

    /// `xs[k] = value` on a local that holds its list natively, with
    /// `value` already evaluated, or `value` back for any other target.
    pub(super) fn native_store(
        &mut self,
        subscript: &ExprSubscript,
        value: Value,
    ) -> Result<Result<TokenStream, Value>> {
        let Some((name, item, check, key)) = self.native_item(subscript)? else {
            return Ok(Err(value));
        };
        let value = value.into_binding(item.repr());
        let list = Self::list(&name);
        let site = self.site(subscript.range, sites::STORE_SUBSCRIPT);
        let guards = self.guard_copies(&name);
        let store = site.on(&quote!(#list.set(py, &k, v)));
        Ok(Ok(
            quote!({ let v = #value; #check let k = #key; #guards #store; }),
        ))
    }

    /// `xs[k] op= value` on a local that holds its list natively, or `None`
    /// for any other target.
    pub(super) fn native_aug_store(
        &mut self,
        subscript: &ExprSubscript,
        shapes: (Shape, Shape),
        op: Operator,
        value: &Expr,
        range: TextRange,
    ) -> Result<Option<TokenStream>> {
        let Some((name, item, check, key)) = self.native_item(subscript)? else {
            return Ok(None);
        };
        let list = Self::list(&name);
        let load = self.site(subscript.range, sites::SUBSCRIPT);
        let native = Self::native_binary(shapes, op);
        // A list's item that the operation takes as an object is shared, as
        // `CPython` passes the list's own object. Any other is read with its
        // slot, to share it if the operation may call Python code with it.
        let (current, left, shared) = if native {
            let current = load.on(&quote!(#list.get_slot(py, &k)));
            let local = local_ident(&name).into_token_stream();
            let reshare = Reshare::slot(&name, local.clone(), quote!(current_slot), None);
            let left = Value::new(quote!(current), item.repr()).resharing(reshare);
            self.pending.push(Pending {
                list: name.clone(),
                share: quote!(list::share_item(py, #local.as_mut(), &mut current, current_slot);),
                shared: Cell::new(false),
            });
            let operand = self.expr(value)?;
            let shared = self.unpend(true);
            (current, left, Some((operand, shared)))
        } else {
            let current = load.on(&quote!(#list.get_shared(py, &k)));
            (current, Value::object(quote!(current)), None)
        };
        let (operand, current) = match shared {
            Some((operand, shared)) => {
                let binding = if shared {
                    quote!(mut current)
                } else {
                    quote!(current)
                };
                (operand, quote!(let (#binding, current_slot) = #current;))
            }
            None => (self.expr(value)?, quote!(let current = #current;)),
        };
        let right = self.fresh("b");
        let site = self.site(range, sites::BINARY);
        let (operand, operand_value) = operand.into_temporary(&right, !native, false);
        let result = Self::binary(left, operand_value, shapes, op, true, site);
        let store = self.site(subscript.range, sites::STORE_SUBSCRIPT);
        let result = result.into_repr(item.repr());
        let guards = self.guard_copies(&name);
        let store = store.on(&quote!(#list.set(py, &k, result)));
        Ok(Some(quote!({
            #check
            let k = #key;
            #current
            #operand
            let result = #result;
            #guards
            #store;
        })))
    }

    /// The steps of `for target in xs` over a local that holds its list
    /// natively, when `body` never binds the local, so that each step reads
    /// the list the loop began with: code that starts the loop, code that
    /// gives the next item as an `Option`, how the items are held, and a
    /// statement that records the slot of a target that copies its item.
    pub(super) fn native_steps(
        &mut self,
        iterable: &Expr,
        target: &Expr,
        body: &[Stmt],
    ) -> Option<(TokenStream, TokenStream, Repr, Option<TokenStream>)> {
        let Expr::Name(name) = iterable else {
            return None;
        };
        if binds(body, &name.id) {
            return None;
        }
        let (name, item, check) = self.native_list(iterable)?;
        let list = Self::list(name);
        // A target that holds its item natively, never escapes and only
        // takes items of this list copies it, and records its slot to share
        // it later. Any other shares the list's item, as in `CPython`.
        let target = target.as_name_expr().map(|target| target.id.as_str());
        let copy = target.filter(|target| self.copied_from(target) == Some(name));
        let shared = copy.is_none();
        let slot = copy.map(|target| {
            let slot = slot_ident(target);
            quote!(#slot = iterator - 1;)
        });
        Some((
            quote!({ #check 0usize }),
            quote!(#list.next(py, &mut iterator, #shared)),
            item.repr(),
            slot,
        ))
    }

    /// The local whose native list the loop target `target` copies its
    /// items from, if it does: every loop that binds it steps through that
    /// list, it holds the list's items natively, and it never escapes.
    pub(super) fn copied_from(&self, target: &str) -> Option<&str> {
        let list = self.targets.get(target)?;
        let item = self.lists.get(list)?;
        let escapes = self
            .escapes
            .get(target)
            .is_some_and(|escapes| escapes.get());
        (self.storage.get(target) == Some(&item.repr()) && !escapes).then_some(list.as_str())
    }

    // The loop targets that copy items of the native list of `local`.
    fn copies_of<'s>(&'s self, local: &'s str) -> impl Iterator<Item = &'s str> {
        self.targets
            .keys()
            .filter(move |target| self.copied_from(target) == Some(local))
            .map(String::as_str)
    }

    /// Statements that reset the slot of every loop target that copies its
    /// items from a list when `local` is bound: of `local` itself, or of
    /// each target that copies from the list of `local`.
    pub(super) fn forget_slots(&self, local: &str) -> TokenStream {
        let own = self.copied_from(local).map(|_| local);
        let slots = own.into_iter().chain(self.copies_of(local)).map(slot_ident);
        quote!(#(#slots = usize::MAX;)*)
    }

    /// Declarations of the slots of the loop targets that copy their items.
    pub(super) fn slot_declarations(&self) -> TokenStream {
        let slots = self
            .targets
            .keys()
            .filter(|target| self.copied_from(target).is_some())
            .map(|target| slot_ident(target));
        quote!(#(let mut #slots: usize = usize::MAX;)*)
    }

    // Statements that share each loop target's copy of the item at `k` of
    // the native list of `local`, before the item is replaced.
    fn guard_copies(&self, local: &str) -> TokenStream {
        let list = Self::list(local);
        let guards = self.copies_of(local).map(|target| {
            let (copy, slot) = (local_ident(target), slot_ident(target));
            quote!(if let Some(copy) = #copy.as_mut() { #list.guard(py, &k, copy, #slot); })
        });
        quote!(#(#guards)*)
    }
}

/// The slot that the loop target `target` copied its item from.
pub(super) fn slot_ident(target: &str) -> Ident {
    ident("slot", target)
}

/// The loop targets of `def` that step through native `lists`, and the
/// local of the list each steps through, for those that step through one.
pub(super) fn loop_targets(
    def: &StmtFunctionDef,
    lists: &BTreeMap<String, Item>,
) -> BTreeMap<String, String> {
    let mut find = Targets {
        lists,
        targets: BTreeMap::new(),
    };
    find.visit_body(&def.body);
    find.targets
        .into_iter()
        .filter_map(|(target, list)| Some((target, list?)))
        .collect()
}

struct Targets<'l> {
    lists: &'l BTreeMap<String, Item>,
    // `None` for a target of loops over different lists.
    targets: BTreeMap<String, Option<String>>,
}

impl<'b> Visitor<'b> for Targets<'_> {
    fn visit_stmt(&mut self, stmt: &'b Stmt) {
        if let Stmt::For(stmt) = stmt
            && let (Expr::Name(target), Expr::Name(list)) = (&*stmt.target, &*stmt.iter)
            && self.lists.contains_key(list.id.as_str())
        {
            let list = Some(list.id.to_string());
            self.targets
                .entry(target.id.to_string())
                .and_modify(|found| {
                    if *found != list {
                        *found = None;
                    }
                })
                .or_insert(list);
        }
        visitor::walk_stmt(self, stmt);
    }
}

/// A native copy of an item of a native list, which code that runs before
/// the copy's consumer shares with the list first if it may give the list
/// to Python code.
pub(super) struct Pending {
    // The local that holds the list.
    list: String,
    // A statement that shares the copy with the list.
    share: TokenStream,
    // Whether any code shares the copy before its consumer.
    shared: Cell<bool>,
}

impl Emitter<'_, '_> {
    /// Registers `value`, if it is an item that [`Value::into_temporary`]
    /// binds to `name` with its slot rather than as an `object`, as pending
    /// while code that runs before its consumer is emitted. Gives whether
    /// it did, for [`Emitter::unpend`].
    pub(super) fn pend(&mut self, value: &Value, name: &Ident, object: bool) -> bool {
        let Some(list) = value.slot_local().filter(|_| !object) else {
            return false;
        };
        let (local, slot) = (local_ident(list), values::slot_ident(name));
        self.pending.push(Pending {
            list: list.to_owned(),
            share: quote!(list::share_item(py, #local.as_mut(), &mut #name, #slot);),
            shared: Cell::new(false),
        });
        true
    }

    /// Ends what [`Emitter::pend`] registered, if it did, and gives whether
    /// code shares the copy before its consumer.
    pub(super) fn unpend(&mut self, pended: bool) -> bool {
        pended && self.pending.pop().expect("a copy is pending").shared.get()
    }

    /// Code that shares each pending copy, and each loop target's copy, of
    /// an item of the native list of `local` with the list, before code
    /// that may give the list to Python code, which may move its items.
    pub(super) fn share_copies(&self, local: &str) -> TokenStream {
        let pending = self
            .pending
            .iter()
            .filter(|pending| pending.list == local)
            .map(|pending| {
                pending.shared.set(true);
                pending.share.clone()
            });
        let list = local_ident(local);
        let targets = self.copies_of(local).map(|target| {
            let (copy, slot) = (local_ident(target), slot_ident(target));
            quote!(if let Some(copy) = #copy.as_mut() {
                list::share_item(py, #list.as_mut(), copy, #slot);
            })
        });
        quote!(#(#pending)* #(#targets)*)
    }
}

/// Whether `expr` binds the local `name`.
pub(super) fn binds_in(expr: &Expr, name: &str) -> bool {
    let mut find = Binds { name, found: false };
    find.visit_expr(expr);
    find.found
}

/// Whether `body` binds the local `name`.
fn binds(body: &[Stmt], name: &str) -> bool {
    let mut find = Binds { name, found: false };
    find.visit_body(body);
    find.found
}

struct Binds<'n> {
    name: &'n str,
    found: bool,
}

impl<'a> Visitor<'a> for Binds<'_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(found) = expr
            && found.ctx != ExprContext::Load
            && found.id == self.name
        {
            self.found = true;
        }
        visitor::walk_expr(self, expr);
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        if clause.name.as_ref().is_some_and(|found| found == self.name) {
            self.found = true;
        }
        visitor::walk_except_handler(self, handler);
    }
}

struct Find<'e, 'a, 'db> {
    emitter: &'e Emitter<'a, 'db>,
    displays: BTreeSet<String>,
    excluded: BTreeSet<String>,
    // The shapes of the items put in each list, `None` for one that
    // ty cannot prove.
    items: BTreeMap<String, Vec<Option<Shape>>>,
}

impl Find<'_, '_, '_> {
    fn put(&mut self, list: &Expr, item: &Expr) {
        if let Expr::Name(name) = list {
            let shape = self.emitter.shape(item).ok();
            self.items
                .entry(name.id.to_string())
                .or_default()
                .push(shape);
        }
    }
}

impl<'b> Visitor<'b> for Find<'_, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'b Stmt) {
        let display = match stmt {
            Stmt::Assign(assign) => match (&*assign.targets, &*assign.value) {
                ([Expr::Name(name)], Expr::List(list)) => Some((name, list)),
                ([Expr::Subscript(subscript)], value) => {
                    self.put(&subscript.value, value);
                    None
                }
                _ => None,
            },
            // An annotation alone binds nothing in a function.
            Stmt::AnnAssign(assign) if assign.value.is_none() => return,
            Stmt::AnnAssign(assign) => match (&*assign.target, assign.value.as_deref()) {
                (Expr::Name(name), Some(Expr::List(list))) => Some((name, list)),
                _ => None,
            },
            Stmt::AugAssign(assign) => {
                if let Expr::Subscript(subscript) = &*assign.target {
                    self.put(&subscript.value, &assign.target);
                }
                None
            }
            _ => None,
        };
        let Some((name, list)) = display else {
            return visitor::walk_stmt(self, stmt);
        };
        self.displays.insert(name.id.to_string());
        for item in &list.elts {
            if item.is_starred_expr() {
                self.excluded.insert(name.id.to_string());
            }
            self.put(&Expr::Name(name.clone()), item);
        }
        self.visit_expr(&Expr::List(list.clone()));
    }

    fn visit_expr(&mut self, expr: &'b Expr) {
        match expr {
            Expr::Name(name) if name.ctx != ExprContext::Load => {
                self.excluded.insert(name.id.to_string());
            }
            Expr::Call(call) => {
                if let Expr::Attribute(attribute) = &*call.func
                    && attribute.attr.as_str() == "append"
                    && call.arguments.keywords.is_empty()
                    && let [item] = &*call.arguments.args
                    && !item.is_starred_expr()
                {
                    self.put(&attribute.value, item);
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }

    fn visit_except_handler(&mut self, handler: &'b ExceptHandler) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        if let Some(name) = &clause.name {
            self.excluded.insert(name.to_string());
        }
        visitor::walk_except_handler(self, handler);
    }
}
