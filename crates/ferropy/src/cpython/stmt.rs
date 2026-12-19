//! Emit statements.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, Stmt, StmtAugAssign, StmtFor, StmtIf, StmtWhile};
use ruff_text_size::Ranged as _;

use super::function::{Emitter, local_ident};
use super::sites::{self, Candidate};
use super::values::{Repr, Value};

impl Emitter<'_, '_> {
    pub(super) fn suite(&mut self, suite: &[Stmt]) -> Result<TokenStream> {
        let mut code = TokenStream::new();
        for stmt in suite {
            code.extend(self.stmt(stmt)?);
        }
        Ok(code)
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<TokenStream> {
        Ok(match stmt {
            Stmt::Pass(_) => TokenStream::new(),
            Stmt::Expr(expr) => {
                let value = self.expr(&expr.value)?.code;
                quote!(let _ = #value;)
            }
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
            Stmt::Assign(assign) => {
                let value = self.expr(&assign.value)?;
                let temporary = self.fresh("v");
                let repr = value.repr;
                let code = value.code;
                let mut stores = TokenStream::new();
                for target in &assign.targets {
                    let value = Value::new(quote!(#temporary.clone()), repr);
                    stores.extend(self.store(target, value)?);
                }
                quote!({ let #temporary = #code; #stores })
            }
            Stmt::AnnAssign(assign) => match &assign.value {
                // Python evaluates the value before the target's parts.
                Some(value) => {
                    let value = self.expr(value)?;
                    let temporary = self.fresh("v");
                    let (repr, code) = (value.repr, value.code);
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
                let label = self
                    .labels
                    .last()
                    .expect("ty rejects `break` outside a loop");
                let (exit, id) = (&label.exit, label.id);
                if label.depth == self.depth {
                    quote!(break #exit;)
                } else {
                    quote!(return Ok(Flow::Break(#id));)
                }
            }
            Stmt::Continue(_) => {
                let label = self
                    .labels
                    .last()
                    .expect("ty rejects `continue` outside a loop");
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
                    quote!(return Err(frame.place(errors::raise(py, &(#exc)), #site));)
                }
                // Python evaluates the exception before the cause.
                (Some(exc), Some(cause)) => {
                    let exc = self.expr(exc)?.into_object();
                    let cause = self.expr(cause)?.into_object();
                    let site = self.site(raise.range, sites::RAISE).index();
                    quote!({
                        let exc = #exc;
                        let cause = #cause;
                        return Err(frame.place(errors::raise_from(py, &exc, &cause), #site));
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

    /// Store `value` in `target`, after evaluating the target's own parts.
    fn store(&mut self, target: &Expr, value: Value) -> Result<TokenStream> {
        Ok(match target {
            Expr::Name(name) => self.bind(name.id.as_str(), value),
            Expr::Attribute(attribute) => {
                let object = self.expr(&attribute.value)?.into_object();
                let name = attribute.attr.as_str();
                let value = value.into_object();
                let site = self.attribute_site(attribute.range, attribute, sites::STORE_ATTR);
                let store = site.on(&quote!((#object).setattr(intern!(py, #name), #value)));
                quote!(#store;)
            }
            Expr::Subscript(subscript) => {
                let object = self.expr(&subscript.value)?.into_object();
                let key = self.expr(&subscript.slice)?.into_object();
                let value = value.into_object();
                let site = self.site(subscript.range, sites::STORE_SUBSCRIPT);
                let store = site.on(&quote!(o.set_item(k, #value)));
                // The value was evaluated first, then the container and the
                // key, as `STORE_SUBSCR` expects.
                quote!({ let o = #object; let k = #key; #store; })
            }
            // Tuples, lists and starred targets unpack.
            _ => return Err(Self::block(target.range(), "an assignment that unpacks")),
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
        let code = if repr == Repr::Bool && value.repr != Repr::Bool {
            quote!(unreachable!())
        } else {
            value.into_repr(repr)
        };
        quote!(#local = Some(#code);)
    }

    fn aug_assign(&mut self, assign: &StmtAugAssign) -> Result<TokenStream> {
        let (target, op, value) = (&*assign.target, assign.op, &*assign.value);
        // ty types an augmented target as the result, such as `float` for
        // `x /= 2` on an `int`. The arms check each operand's type at run
        // time, so they stay right when the left shape is wider.
        let shapes = (self.shape(target)?, self.shape(value)?);
        match target {
            Expr::Name(_) => {
                let current = self.expr(target)?;
                let operand = self.expr(value)?;
                let (left, right) = (self.fresh("a"), self.fresh("b"));
                // The operation has the statement's positions.
                let site = self.site(assign.range, sites::BINARY);
                let result = Self::binary(
                    Value::new(quote!(#left), current.repr),
                    Value::new(quote!(#right), operand.repr),
                    shapes,
                    op,
                    true,
                    site,
                );
                let (current, operand) = (current.code, operand.code);
                let store = self.store(target, result)?;
                Ok(quote!({ let #left = #current; let #right = #operand; #store }))
            }
            Expr::Attribute(attribute) => {
                let object = self.expr(&attribute.value)?.into_object();
                let name = attribute.attr.as_str();
                let load = self.attribute_site(attribute.range, attribute, sites::LOAD_ATTR);
                let operand = self.expr(value)?;
                let right = self.fresh("b");
                let site = self.site(assign.range, sites::BINARY);
                let result = Self::binary(
                    Value::object(quote!(current)),
                    Value::new(quote!(#right), operand.repr),
                    shapes,
                    op,
                    true,
                    site,
                );
                let store = self.attribute_site(attribute.range, attribute, sites::STORE_ATTR);
                let (operand, result) = (operand.code, result.into_object());
                let current = load.on(&quote!(o.getattr(intern!(py, #name))));
                let store = store.on(&quote!(o.setattr(intern!(py, #name), result)));
                Ok(quote!({
                    let o = #object;
                    let current = #current;
                    let #right = #operand;
                    let result = #result;
                    #store;
                }))
            }
            Expr::Subscript(subscript) => {
                let object = self.expr(&subscript.value)?.into_object();
                let key = self.expr(&subscript.slice)?.into_object();
                let load = self.site(subscript.range, sites::SUBSCRIPT);
                let operand = self.expr(value)?;
                let right = self.fresh("b");
                let site = self.site(assign.range, sites::BINARY);
                let result = Self::binary(
                    Value::object(quote!(current)),
                    Value::new(quote!(#right), operand.repr),
                    shapes,
                    op,
                    true,
                    site,
                );
                let store = self.site(subscript.range, sites::STORE_SUBSCRIPT);
                let (operand, result) = (operand.code, result.into_object());
                let current = load.on(&quote!(o.get_item(&k)));
                let store = store.on(&quote!(o.set_item(k, result)));
                Ok(quote!({
                    let o = #object;
                    let k = #key;
                    let current = #current;
                    let #right = #operand;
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

    fn while_stmt(&mut self, stmt: &StmtWhile) -> Result<TokenStream> {
        let (exit, repeat) = self.enter_loop(stmt.range, &stmt.body);
        let back = self.labels.last().expect("the loop was entered").back;
        let test = self.condition(&stmt.test)?;
        let body = self.suite(&stmt.body);
        self.labels.pop();
        let body = body?;
        let back = back.on(&quote!(eval::back_edge(py)));
        let orelse = self.suite(&stmt.orelse)?;
        // `CPython` checks for signals where a loop jumps back.
        Ok(quote! {
            #exit: {
                #repeat: loop {
                    if !(#test) {
                        break #repeat;
                    }
                    #body
                    #back;
                }
                #orelse
            }
        })
    }

    fn for_stmt(&mut self, stmt: &StmtFor) -> Result<TokenStream> {
        if stmt.is_async {
            return Err(Self::block(stmt.range, "an `async for` loop"));
        }
        if !matches!(*stmt.target, Expr::Name(_)) {
            return Err(Self::block(
                stmt.target.range(),
                "a loop target other than a name",
            ));
        }
        let (exit, repeat) = self.enter_loop(stmt.range, &stmt.body);
        let back = self.labels.last().expect("the loop was entered").back;
        let iterable = self.expr(&stmt.iter)?.into_object();
        // `GET_ITER` and `FOR_ITER` have the iterable's positions from 3.13,
        // and the statement's before.
        let (iter, whole) = (self.span(stmt.iter.range()), self.span(stmt.range));
        let candidates = |family| {
            vec![
                Candidate::At {
                    span: iter,
                    family,
                    nth: 0,
                },
                Candidate::At {
                    span: whole,
                    family,
                    nth: 0,
                },
            ]
        };
        let start = self.site_of(candidates(sites::ITER), stmt.iter.range());
        let next = self.site_of(candidates(sites::NEXT), stmt.iter.range());
        let item = self.fresh("item");
        let store = self.store(&stmt.target, Value::object(quote!(#item)))?;
        let body = self.suite(&stmt.body);
        self.labels.pop();
        let body = body?;
        let orelse = self.suite(&stmt.orelse)?;
        let start = start.on(&quote!((#iterable).try_iter()));
        let next = next.on(&quote!(item));
        let back = back.on(&quote!(eval::back_edge(py)));
        Ok(quote! {
            #exit: {
                let mut iterator = #start;
                #repeat: loop {
                    let #item = match iterator.next() {
                        Some(item) => #next,
                        None => break #repeat,
                    };
                    #store
                    #body
                    #back;
                }
                #orelse
            }
        })
    }
}
