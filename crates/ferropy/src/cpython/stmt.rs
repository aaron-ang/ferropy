use std::slice;

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, Stmt, StmtAssign, StmtAugAssign, StmtIf};
use ruff_text_size::Ranged as _;

use super::function::{Emitter, local_ident};
use super::numbers::binds_in;
use super::sites;
use super::values::{Repr, Value};

impl Emitter<'_, '_> {
    pub(super) fn suite(&mut self, suite: &[Stmt]) -> Result<TokenStream> {
        let mut code = TokenStream::new();
        for stmt in suite {
            code.extend(self.stmt(stmt)?);
        }
        Ok(code)
    }

    fn expression_statement(&mut self, expr: &Expr) -> Result<TokenStream> {
        if matches!(
            expr,
            Expr::StringLiteral(_)
                | Expr::BytesLiteral(_)
                | Expr::NumberLiteral(_)
                | Expr::BooleanLiteral(_)
                | Expr::NoneLiteral(_)
                | Expr::EllipsisLiteral(_)
        ) {
            return Ok(TokenStream::new());
        }
        let value = self.expr(expr)?.code;
        Ok(quote!(let _ = #value;))
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<TokenStream> {
        Ok(match stmt {
            Stmt::Pass(_) => TokenStream::new(),
            Stmt::Expr(expr) => self.expression_statement(&expr.value)?,
            Stmt::Return(ret) => {
                let value = if let Some(value) = &ret.value {
                    self.expr(value)?.into_object()
                } else {
                    quote!(py.None().into_bound(py))
                };
                if self.depth > 0 {
                    quote!(return Ok(Flow::Return(#value));)
                } else {
                    quote!(return Ok(#value);)
                }
            }
            Stmt::Assign(assign) => self.assign(assign)?,
            Stmt::AnnAssign(assign) => match &assign.value {
                // Python evaluates the value before the target's parts.
                Some(value) => {
                    let value = self.assigned(slice::from_ref(&assign.target), value)?;
                    let temporary = self.fresh("v");
                    let repr = value.repr;
                    let code = value.into_binding(repr);
                    let store = self.store(&assign.target, Value::new(quote!(#temporary), repr))?;
                    quote!({ let #temporary = #code; #store })
                }
                // An annotation alone binds nothing in a function.
                None => TokenStream::new(),
            },
            Stmt::AugAssign(assign) => self.aug_assign(assign)?,
            Stmt::If(stmt) => self.if_stmt(stmt)?,
            Stmt::While(stmt) => self.while_stmt(stmt)?,
            Stmt::For(stmt) => self.for_stmt(stmt)?,
            Stmt::Break(_) => {
                let Some(label) = self.labels.last() else {
                    // ty reports it, but notes about a rejected program emit it too.
                    return Err(Self::block(stmt.range(), "`break` outside a loop"));
                };
                let (exit, id) = (&label.exit, label.id);
                if label.depth == self.depth {
                    quote!(break #exit;)
                } else {
                    quote!(return Ok(Flow::Break(#id));)
                }
            }
            Stmt::Continue(_) => {
                let Some(label) = self.labels.last() else {
                    // ty reports it, but notes about a rejected program emit it too.
                    return Err(Self::block(stmt.range(), "`continue` outside a loop"));
                };
                let (repeat, id) = (label.repeat.clone(), label.id);
                if label.depth == self.depth {
                    // `continue` jumps back, where `CPython` checks for
                    // signals.
                    let back = self.site(stmt.range(), sites::JUMP_BACK);
                    let check = back.on(&quote!(eval::back_edge(py)));
                    quote!({ #check; continue #repeat; })
                } else {
                    quote!(return Ok(Flow::Continue(#id));)
                }
            }
            Stmt::Try(stmt) => self.try_stmt(stmt)?,
            // A bare `raise` keeps the traceback that the exception has.
            Stmt::Raise(raise) => match (&raise.exc, &raise.cause) {
                (None, _) => quote!(return Err(errors::reraise(py));),
                (Some(exc), None) => {
                    let exc = self.expr(exc)?.into_object();
                    let site = self.site(raise.range, sites::RAISE).index();
                    quote!(return Err(frame.raise(errors::raise(py, &(#exc)), #site));)
                }
                // Python evaluates the exception before the cause.
                (Some(exc), Some(cause)) => {
                    let exc = self.expr(exc)?.into_object();
                    let cause = self.expr(cause)?.into_object();
                    let site = self.site(raise.range, sites::RAISE).index();
                    quote!({
                        let exc = #exc;
                        let cause = #cause;
                        return Err(frame.raise(errors::raise_from(py, &exc, &cause), #site));
                    })
                }
            },
            Stmt::With(_) => return Err(Self::block(stmt.range(), "a `with` statement")),
            Stmt::Match(_) => return Err(Self::block(stmt.range(), "a `match` statement")),
            Stmt::Delete(_) => return Err(Self::block(stmt.range(), "a `del` statement")),
            Stmt::Assert(_) => return Err(Self::block(stmt.range(), "an `assert` statement")),
            Stmt::Import(_) | Stmt::ImportFrom(_) => {
                return Err(Self::block(stmt.range(), "an import in a function"));
            }
            _ => return Err(Self::block(stmt.range(), "this statement")),
        })
    }

    pub(super) fn store(&mut self, target: &Expr, value: Value) -> Result<TokenStream> {
        Ok(match target {
            Expr::Name(name) => self.bind(name.id.as_str(), value),
            Expr::Attribute(attribute) => {
                let object = self.expr(&attribute.value)?.into_object();
                let name = self.attr_name(&attribute.attr);
                let value = value.into_object();
                let site = self.attribute_site(attribute.range, attribute, sites::STORE_ATTR);
                let store = site.on(&quote!((#object).setattr(intern!(py, #name), #value)));
                quote!(#store;)
            }
            Expr::Subscript(subscript) => {
                let value = match self.native_store(subscript, value)? {
                    Ok(store) => return Ok(store),
                    Err(value) => value,
                };
                let item = self.item(subscript);
                let object = self.expr(&subscript.value)?.into_object();
                let key = item.key(self.expr(&subscript.slice)?);
                let value = value.into_object();
                let site = self.site(subscript.range, sites::STORE_SUBSCRIPT);
                let store = site.on(&item.store(&value));
                // The value was evaluated first, then the container and the
                // key, as `STORE_SUBSCR` expects.
                quote!({ let o = #object; let k = #key; #store; })
            }
            Expr::Tuple(tuple) => self.unpack(tuple.range, &tuple.elts, value)?,
            Expr::List(list) => self.unpack(list.range, &list.elts, value)?,
            _ => return Err(Self::block(target.range(), "this assignment target")),
        })
    }

    /// Bind the local `id` to `value`.
    pub(super) fn bind(&mut self, id: &str, value: Value) -> TokenStream {
        let stored = self.stores.entry(id.to_owned()).or_insert(value.repr);
        *stored = stored.join(value.repr);
        let repr = self.storage[id];
        let local = local_ident(id);
        // A pass may store a value that its storage does not hold yet; the
        // next pass widens the storage.
        let narrow = matches!(repr, Repr::Bool | Repr::List(_));
        let code = if narrow && value.repr != repr {
            quote!(unreachable!())
        } else {
            value.into_binding(repr)
        };
        let forget = self.forget_slots(id);
        let save = self.resave(id);
        quote!(#local = Some(#code); #forget #save)
    }

    fn assign(&mut self, assign: &StmtAssign) -> Result<TokenStream> {
        if let [target] = &*assign.targets
            && let Some(code) = self.assign_items(target, &assign.value)?
        {
            return Ok(code);
        }
        let value = self.assigned(&assign.targets, &assign.value)?;
        let temporary = self.fresh("v");
        let repr = value.repr;
        let code = if assign.targets.len() > 1 {
            value.into_shared()
        } else {
            value.into_binding(repr)
        };
        let mut stores = TokenStream::new();
        let (last, targets) = assign.targets.split_last().expect("a target");
        for target in targets {
            let value = Value::new(quote!(#temporary.clone()), repr);
            stores.extend(self.store(target, value)?);
        }
        // The last target takes the value, so unpacking it lets go of it
        // before the targets are stored.
        stores.extend(self.store(last, Value::new(quote!(#temporary), repr))?);
        Ok(quote!({ let #temporary = #code; #stores }))
    }

    // The value of an assignment to `targets`: a list display that the only
    // target holds natively, or any other value.
    fn assigned(&mut self, targets: &[Expr], value: &Expr) -> Result<Value> {
        if let ([Expr::Name(name)], Expr::List(list)) = (targets, value)
            && let Some(&item) = self.lists.get(name.id.as_str())
        {
            return self.native_display(list, item);
        }
        Ok(self.expr(value)?.unheld_list())
    }

    fn aug_assign(&mut self, assign: &StmtAugAssign) -> Result<TokenStream> {
        let (target, op, value) = (&*assign.target, assign.op, &*assign.value);
        // ty types an augmented target as the result, such as `float` for
        // `x /= 2` on an `int`. The arms check each operand's type at run
        // time, so they stay right when the left shape is wider.
        let shapes = (self.shape(target)?, self.shape(value)?);
        match target {
            Expr::Name(_) => {
                let object = !Self::native_binary(shapes, op);
                let current = self.expr(target)?;
                let operand = self.expr(value)?;
                let current = current.rebinding(|local| binds_in(value, local));
                let (left, right) = (self.fresh("a"), self.fresh("b"));
                // The operation has the statement's positions.
                let site = self.site(assign.range, sites::BINARY);
                let (current, current_value) = current.into_temporary(&left, object, false);
                let (operand, operand_value) = operand.into_temporary(&right, object, false);
                let result = Self::binary(current_value, operand_value, shapes, op, true, site);
                let store = self.store(target, result)?;
                Ok(quote!({ #current #operand #store }))
            }
            Expr::Attribute(attribute) => {
                let native = Self::native_binary(shapes, op);
                let object = self.expr(&attribute.value)?.into_object();
                let name = self.attr_name(&attribute.attr);
                let load = self.attribute_site(attribute.range, attribute, sites::LOAD_ATTR);
                let operand = self.expr(value)?;
                let right = self.fresh("b");
                let site = self.site(assign.range, sites::BINARY);
                let (operand, operand_value) = operand.into_temporary(&right, !native, false);
                let result = Self::binary(
                    Value::object(quote!(current)),
                    operand_value,
                    shapes,
                    op,
                    true,
                    site,
                );
                let store = self.attribute_site(attribute.range, attribute, sites::STORE_ATTR);
                let result = result.into_object();
                let current = load.on(&quote!(o.getattr(intern!(py, #name))));
                let store = store.on(&quote!(o.setattr(intern!(py, #name), result)));
                Ok(quote!({
                    let o = #object;
                    let current = #current;
                    #operand
                    let result = #result;
                    #store;
                }))
            }
            Expr::Subscript(subscript) => {
                if let Some(code) =
                    self.native_aug_store(subscript, shapes, op, value, assign.range)?
                {
                    return Ok(code);
                }
                let native = Self::native_binary(shapes, op);
                let item = self.item(subscript);
                let object = self.expr(&subscript.value)?.into_object();
                let key = item.key(self.expr(&subscript.slice)?);
                let load = self.site(subscript.range, sites::SUBSCRIPT);
                let operand = self.expr(value)?;
                let right = self.fresh("b");
                let site = self.site(assign.range, sites::BINARY);
                let (operand, operand_value) = operand.into_temporary(&right, !native, false);
                let result = Self::binary(
                    Value::object(quote!(current)),
                    operand_value,
                    shapes,
                    op,
                    true,
                    site,
                );
                let store = self.site(subscript.range, sites::STORE_SUBSCRIPT);
                let result = result.into_object();
                let current = load.on(&item.load());
                let store = store.on(&item.store(&quote!(result)));
                Ok(quote!({
                    let o = #object;
                    let k = #key;
                    let current = #current;
                    #operand
                    let result = #result;
                    #store;
                }))
            }
            _ => Err(Self::block(target.range(), "this assignment target")),
        }
    }

    fn if_stmt(&mut self, stmt: &StmtIf) -> Result<TokenStream> {
        let test = self.condition(&stmt.test)?;
        let body = self.suite(&stmt.body)?;
        let mut code = quote!(if #test { #body });
        for clause in &stmt.elif_else_clauses {
            let body = self.suite(&clause.body)?;
            match &clause.test {
                Some(test) => {
                    let test = self.condition(test)?;
                    code.extend(quote!(else if #test { #body }));
                }
                None => code.extend(quote!(else { #body })),
            }
        }
        Ok(code)
    }
}
