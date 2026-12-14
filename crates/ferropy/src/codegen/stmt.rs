//! Emit statements and track which names are bound across branches.
use anyhow::{Result, anyhow, bail};
use proc_macro2::{Delimiter, Literal, TokenStream, TokenTree};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Expr, ExprSubscript, Operator, Stmt, StmtAssign, StmtAugAssign, StmtIf,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{HasType, types::Type};

use super::{Emitter, Unsupported, expr, scope::Access};
use crate::analysis;
use crate::rust_type::RustType;

// How a value reaches an assignment target.
#[derive(Clone, Copy)]
pub(super) enum Source {
    // A native value with this static type.
    Typed(RustType),
    // A tagged `Value`, unboxed to the type ty reports for the target.
    Boxed,
}

impl Emitter<'_, '_> {
    // Emit the statements of a block and return them.
    pub(super) fn block(&mut self, body: &[Stmt]) -> Result<TokenStream> {
        self.capture(|scope| {
            let reachable = scope.reachable(body);
            // A clause that ty proves never runs still counts as diverging when
            // deciding returns and bound names, so it must diverge in Rust too.
            if reachable.is_empty() && diverges(body) {
                scope.push(quote!(unreachable!();));
            }
            for stmt in reachable {
                scope.checked(stmt)?;
            }
            Ok(())
        })
    }

    // Emit a statement. A rejected statement is recorded and checking goes on
    // with the next one, so one run reports every rejection. The names it
    // assigns count as bound, so branches still decide which reads are
    // possibly unbound, and reads of them take ty's type without repeating
    // the rejection.
    pub(super) fn checked(&mut self, stmt: &Stmt) -> Result<()> {
        struct Stores<'e>(Vec<&'e str>);
        impl<'e> Visitor<'e> for Stores<'e> {
            fn visit_expr(&mut self, expr: &'e Expr) {
                if let Expr::Name(name) = expr
                    && name.ctx.is_store()
                {
                    self.0.push(name.id.as_str());
                }
                visitor::walk_expr(self, expr);
            }
        }

        let (loop_depth, folding) = (self.loop_depth, self.folding);
        let bound = self.bound.clone();
        let result = self.stmt(stmt);
        // A statement that ty or the strict gate rejected is already
        // reported, and the names it assigns may hold the wrong types.
        let gated = self.gated(stmt);
        match result {
            Ok(()) if !gated => return Ok(()),
            Ok(()) => {}
            Err(error) => {
                // Once the program is rejected, other emitter errors come
                // from the partial types of rejected code.
                match error.downcast::<Unsupported>() {
                    Ok(rejection) if !gated => self.rejected.push(rejection),
                    Err(error) if self.shared.gated.iter().all(Vec::is_empty) => {
                        return Err(error);
                    }
                    _ => {}
                }
                (self.loop_depth, self.folding, self.bound) = (loop_depth, folding, bound);
            }
        }
        let mut stores = Stores(Vec::new());
        stores.visit_stmt(stmt);
        for name in stores.0 {
            self.bound.insert(name.to_owned());
            self.poisoned.insert(name.to_owned());
        }
        Ok(())
    }

    // Report whether ty or the strict gate rejected `stmt` outside the
    // statements nested in it, which are checked on their own.
    fn gated(&self, stmt: &Stmt) -> bool {
        struct Nested(Vec<TextRange>);
        impl<'e> Visitor<'e> for Nested {
            fn visit_stmt(&mut self, stmt: &'e Stmt) {
                self.0.push(stmt.range());
            }
        }

        let mut nested = Nested(Vec::new());
        visitor::walk_stmt(&mut nested, stmt);
        let outer = stmt.range();
        self.shared.gated[self.module].iter().any(|&range| {
            range.contains_range(outer)
                || (outer.contains_range(range)
                    && !nested.0.iter().any(|inner| inner.contains_range(range)))
        })
    }

    // Skip statements that ty proves never run, which it types as `Never`.
    pub(super) fn reachable<'s>(&self, body: &'s [Stmt]) -> Vec<&'s Stmt> {
        body.iter()
            .filter(|stmt| !analysis::unreachable(&self.model, stmt.range()))
            .collect()
    }

    fn condition(&mut self, expr: &Expr) -> Result<TokenStream> {
        Ok(ungroup(self.truth(expr)?))
    }

    fn conditional(&mut self, branch: &StmtIf) -> Result<()> {
        let before = self.bound.clone();
        let test = self.condition(&branch.test)?;
        if let Expr::BooleanLiteral(literal) = branch.test.as_ref()
            && literal.value
            && branch.elif_else_clauses.is_empty()
        {
            let body = self.block(&branch.body)?;
            self.push(quote!({ #body }));
            return Ok(());
        }
        // Each clause starts from the names poisoned before the `if`, and any
        // clause's rejection poisons the names after it.
        let poisoned = self.poisoned.clone();
        let body = self.block(&branch.body)?;
        let mut code = quote!(if #test { #body });
        let mut after = (!diverges(&branch.body)).then(|| self.bound.clone());
        let mut poisoned_after = self.poisoned.clone();
        let mut exhaustive = false;
        for clause in &branch.elif_else_clauses {
            self.bound.clone_from(&before);
            self.poisoned.clone_from(&poisoned);
            if let Some(test) = &clause.test {
                let test = self.condition(test)?;
                let body = self.block(&clause.body)?;
                code.extend(quote!(else if #test { #body }));
            } else {
                exhaustive = true;
                let body = self.block(&clause.body)?;
                code.extend(quote!(else { #body }));
            }
            poisoned_after.extend(self.poisoned.drain());
            if !diverges(&clause.body) {
                after
                    .get_or_insert_with(|| self.bound.clone())
                    .retain(|name| self.bound.contains(name));
            }
        }
        self.push(code);
        if !exhaustive {
            poisoned_after.extend(poisoned);
        }
        self.poisoned = poisoned_after;
        self.bound = if exhaustive {
            after.unwrap_or(before)
        } else {
            before
        };
        Ok(())
    }

    pub(super) fn stmt(&mut self, stmt: &Stmt) -> Result<()> {
        match stmt {
            Stmt::Assign(assign) => self.assignment(assign)?,
            Stmt::AugAssign(assign) => match assign.target.as_ref() {
                Expr::Name(name)
                    if assign.op == Operator::Add
                        && self.append(name, &assign.target, &assign.value)? => {}
                Expr::Name(name) => {
                    let left = self.expr(&assign.target)?;
                    let right = self.expr(&assign.value)?;
                    let (value, ty) =
                        self.binary([&assign.target, &assign.value], left, assign.op, right)?;
                    self.assign(name, value, ty)?;
                }
                Expr::Subscript(sub) => self.augment_item(assign, sub)?,
                _ => bail!(
                    "{}: unsupported assignment target",
                    self.location(stmt.start())
                ),
            },
            Stmt::Break(_) | Stmt::Continue(_) if self.loop_depth > 0 => {
                self.push(if stmt.is_break_stmt() {
                    quote!(break;)
                } else {
                    quote!(continue;)
                });
            }
            Stmt::Pass(_) => {}
            // CPython keeps a docstring in `__doc__`, which reads reject, and
            // discards any other string literal statement.
            Stmt::Expr(s) if s.value.is_string_literal_expr() => {}
            Stmt::Import(_) | Stmt::ImportFrom(_) => self.import(stmt)?,
            Stmt::For(stmt) => self.for_loop(stmt)?,
            Stmt::While(stmt) => {
                if !stmt.orelse.is_empty() {
                    bail!("{}: loop else is unsupported", self.location(stmt.start()));
                }
                let test = self.condition(&stmt.test)?;
                let body = self.loop_body(&stmt.body, |_| Ok(()))?;
                self.push(if is_true_literal(&test) {
                    quote!(loop { #body })
                } else {
                    quote!(while #test { #body })
                });
            }
            Stmt::If(branch) => self.conditional(branch)?,
            Stmt::AnnAssign(assign) => {
                let (Expr::Name(name), Some(value)) =
                    (assign.target.as_ref(), assign.value.as_deref())
                else {
                    bail!(
                        "{}: expected initialized local",
                        self.location(stmt.start())
                    )
                };
                // Only the entry module, which no module imports, can skip
                // the module state of a constant.
                if self.module == 0 && self.returns.is_none() && self.is_final_constant(name) {
                    self.bound.insert(name.id.to_string());
                    return Ok(());
                }
                if !analysis::is_final(&self.model, name) {
                    self.ty(assign.annotation.as_ref())?;
                }
                let (value, ty) = self.expr(value)?;
                self.assign(name, value, ty)?;
            }
            Stmt::Return(ret) => {
                let value = match (&ret.value, self.returns) {
                    (Some(expr), Some(ty)) => self.expected(expr, ty)?,
                    (None, Some(ty)) => expr::convert((quote!(()), RustType::None), ty)
                        .ok_or_else(|| {
                            anyhow!(
                                "{}: expected a function return value",
                                self.location(stmt.start())
                            )
                        })?,
                    (_, None) => bail!("{}: return outside function", self.location(stmt.start())),
                };
                self.push(quote!(return Ok(#value);));
            }
            Stmt::Expr(s) if let Expr::Call(call) = s.value.as_ref() => {
                if !call.arguments.keywords.is_empty() {
                    bail!("{}: keyword arguments", self.location(stmt.start()))
                }
                if analysis::builtin(&self.model, &call.func, "print") {
                    self.print(&call.arguments.args)?;
                } else {
                    let (value, _) = self.expr(&s.value)?;
                    self.push(quote!(#value;));
                }
            }
            _ => bail!("{}: unsupported statement", self.location(stmt.start())),
        }
        Ok(())
    }
}

impl Emitter<'_, '_> {
    fn assignment(&mut self, assign: &StmtAssign) -> Result<()> {
        let [target] = assign.targets.as_slice() else {
            bail!(
                "{}: chained assignment is unsupported",
                self.location(assign.start())
            )
        };
        match target {
            Expr::Name(name)
                if let Expr::BinOp(sum) = assign.value.as_ref()
                    && sum.op == Operator::Add
                    && matches!(sum.left.as_ref(), Expr::Name(left) if left.id == name.id)
                    && self.append(name, &sum.left, &sum.right)? => {}
            Expr::Name(name) => {
                let (value, ty) = self.expr(&assign.value)?;
                self.assign(name, value, ty)?;
            }
            // Python evaluates the value before the container and key.
            Expr::Subscript(sub) => {
                let value = expr::boxed(self.expr(&assign.value)?);
                let block = self.capture(|scope| {
                    scope.push(quote!(let value = #value;));
                    scope.store(sub, &quote!(value))
                })?;
                self.push(quote!({ #block }));
            }
            Expr::Tuple(tuple) => self.unpack_assignment(&tuple.elts, &assign.value)?,
            _ => bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            ),
        }
        Ok(())
    }

    // Run the initializers of the modules an import names, in order, then
    // bind the values that `from` imports. A module binding has no runtime
    // value, since ty resolves every use of it, and imported functions are
    // called by path. Importing `typing` has no effect a program can observe.
    fn import(&mut self, stmt: &Stmt) -> Result<()> {
        for module in self.program.imports(self.module, stmt) {
            let module = format_ident!("m{module}");
            self.push(quote!(crate::#module::run()?;));
        }
        let Stmt::ImportFrom(import) = stmt else {
            return Ok(());
        };
        let Some(source) = self.program.source_index(self.module, import) else {
            return Ok(());
        };
        for alias in &import.names {
            if matches!(
                alias.inferred_type(&self.model),
                Some(Type::ModuleLiteral(_) | Type::FunctionLiteral(_))
            ) {
                continue;
            }
            let narrowed = self.ty(alias)?;
            let (value, ty) =
                self.read_global(source, alias.name.as_str(), narrowed, Access::Import);
            let name = alias.asname.as_ref().unwrap_or(&alias.name);
            self.bind(name.as_str(), name.range(), value, ty)?;
        }
        Ok(())
    }

    // Python evaluates every argument before it converts any to text, so a
    // later argument can mutate an earlier container. Locals, `__name__` and
    // literals cannot change or raise while arguments run, so only other
    // expressions, including global reads, need temporaries.
    fn print(&mut self, args: &[Expr]) -> Result<()> {
        let mut temporaries = Vec::new();
        let mut printables = Vec::new();
        for (i, arg) in args.iter().enumerate() {
            let stable = match arg {
                Expr::Name(name) => {
                    self.stored(name).is_some() || analysis::implicit(&self.model, name)
                }
                _ => is_literal(arg),
            };
            let (value, ty) = if args.len() > 1 && !stable {
                let (code, ty) = self.expr(arg)?;
                let (temporary, code) = (format_ident!("p{i}"), ungroup(code));
                temporaries.push(quote!(let #temporary = #code;));
                (quote!(#temporary), ty)
            } else if matches!(self.ty(arg)?, RustType::Optional(_)) {
                // Boxing an optional local takes ownership, so read a copy.
                self.expr(arg)?
            } else {
                self.borrowed(arg)?
            };
            // Python limits integer text to 4300 digits, also inside containers.
            printables.push(match ty {
                RustType::Bool | RustType::F64 | RustType::Complex => {
                    let value = ungroup(value);
                    quote!(PyNumber::from(#value))
                }
                RustType::Int
                | RustType::Number
                | RustType::List
                | RustType::Dict
                | RustType::Tuple
                | RustType::Value => quote!(#value.to_str()?),
                RustType::None | RustType::Optional(_) => {
                    let value = expr::boxed((value, ty));
                    quote!(#value.to_str()?)
                }
                RustType::String => value,
            });
        }
        if printables.is_empty() {
            self.push(quote!(rt::println!();));
            return Ok(());
        }
        let format = Literal::string(&vec!["{}"; printables.len()].join(" "));
        let print = quote!(rt::println!(#format, #(#printables),*););
        self.push(if temporaries.is_empty() {
            print
        } else {
            quote!({ #(#temporaries)* #print })
        });
        Ok(())
    }

    // Write a boxed value into a list or dict item.
    fn store(&mut self, sub: &ExprSubscript, value: &TokenStream) -> Result<()> {
        let (container, ty, key) = self.subscript(sub)?;
        if !matches!(ty, RustType::List | RustType::Dict) {
            bail!(
                "{}: item assignment needs a list or dict",
                self.location(sub.start())
            );
        }
        self.push(quote!(#container.set(#key, #value)?;));
        Ok(())
    }

    pub(super) fn assign_target(
        &mut self,
        target: &Expr,
        value: TokenStream,
        source: Source,
    ) -> Result<()> {
        match target {
            Expr::Name(name) => {
                let (value, ty) = match source {
                    Source::Typed(ty) => (value, ty),
                    Source::Boxed => expr::unbox(value, self.ty(target)?),
                };
                self.assign(name, value, ty)
            }
            Expr::Subscript(sub) => {
                let value = match source {
                    Source::Typed(ty) => expr::boxed((value, ty)),
                    Source::Boxed => value,
                };
                self.store(sub, &value)
            }
            _ => bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            ),
        }
    }

    // Unpack a boxed tuple or list into targets, left to right.
    pub(super) fn unpack(&mut self, targets: &[Expr], value: &TokenStream) -> Result<()> {
        let names = (0..targets.len())
            .map(|i| format_ident!("t{i}"))
            .collect::<Vec<_>>();
        self.push(quote!(let [#(#names),*] = #value.unpack(PYTHON)?;));
        for (target, name) in targets.iter().zip(names) {
            self.assign_target(target, quote!(#name), Source::Boxed)?;
        }
        Ok(())
    }

    // Python builds the whole right side before it assigns any target.
    fn unpack_assignment(&mut self, targets: &[Expr], value: &Expr) -> Result<()> {
        let block = self.capture(|scope| scope.unpack_values(targets, value))?;
        self.push(quote!({ #block }));
        Ok(())
    }

    fn unpack_values(&mut self, targets: &[Expr], value: &Expr) -> Result<()> {
        match value {
            Expr::Tuple(tuple)
                if tuple.elts.len() == targets.len()
                    && !tuple.elts.iter().any(Expr::is_starred_expr) =>
            {
                let mut sources = Vec::new();
                for (i, element) in tuple.elts.iter().enumerate() {
                    let (code, ty) = self.expr(element)?;
                    let (name, code) = (format_ident!("t{i}"), ungroup(code));
                    self.push(quote!(let #name = #code;));
                    sources.push((name, ty));
                }
                for (target, (name, ty)) in targets.iter().zip(sources) {
                    self.assign_target(target, quote!(#name), Source::Typed(ty))?;
                }
            }
            _ => {
                let (code, ty) = self.expr(value)?;
                let code = match ty {
                    RustType::Tuple => code,
                    RustType::List => quote!(Value::from(#code)),
                    _ => {
                        return Err(Unsupported::error(
                            value,
                            "unsupported-operation",
                            format!("unpacking a value of type `{}`", self.python_type(value)),
                            false,
                        ));
                    }
                };
                self.unpack(targets, &code)?;
            }
        }
        Ok(())
    }

    // Python evaluates the container and key once, reads the item, then
    // evaluates the right side.
    fn augment_item(&mut self, assign: &StmtAugAssign, sub: &ExprSubscript) -> Result<()> {
        if matches!(*sub.slice, Expr::Slice(_)) {
            bail!("{}: slicing is unsupported", self.location(sub.start()));
        }
        let (container, ty) = self.expr(&sub.value)?;
        let (key, read, write) = match ty {
            RustType::List => (
                self.expected(&sub.slice, RustType::Int)?,
                quote!(&key),
                quote!(&key),
            ),
            RustType::Dict => (self.boxed(&sub.slice)?, quote!(key.clone()), quote!(key)),
            _ => bail!(
                "{}: item assignment needs a list or dict",
                self.location(sub.start())
            ),
        };
        let key = ungroup(key);
        let left = expr::unbox(quote!(target.get(#read)?), self.ty(assign.target.as_ref())?);
        let right = self.expr(&assign.value)?;
        let value = self.binary([&assign.target, &assign.value], left, assign.op, right)?;
        let value = expr::boxed(value);
        self.push(quote!({
            let target = #container;
            let key = #key;
            let value = #value;
            target.set(#write, value)?;
        }));
        Ok(())
    }
}

// Report whether every path through `body` returns from the function.
pub(super) fn always_returns(body: &[Stmt]) -> bool {
    terminates(body, false)
}

// Report whether no path through `body` reaches the next statement.
fn diverges(body: &[Stmt]) -> bool {
    terminates(body, true)
}

fn terminates(body: &[Stmt], loop_exits: bool) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Return(_) => true,
        Stmt::Break(_) | Stmt::Continue(_) => loop_exits,
        Stmt::While(w) => is_true(&w.test) && !breaks(&w.body),
        Stmt::If(branch) => {
            if branch.elif_else_clauses.is_empty() && is_true(&branch.test) {
                return terminates(&branch.body, loop_exits);
            }
            terminates(&branch.body, loop_exits)
                && branch
                    .elif_else_clauses
                    .last()
                    .is_some_and(|clause| clause.test.is_none())
                && branch
                    .elif_else_clauses
                    .iter()
                    .all(|clause| terminates(&clause.body, loop_exits))
        }
        _ => false,
    })
}

fn is_literal(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::NumberLiteral(_)
            | Expr::StringLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_)
    )
}

fn is_true(test: &Expr) -> bool {
    matches!(test, Expr::BooleanLiteral(b) if b.value)
}

// Find a `break` that exits the enclosing loop, not a nested one.
fn breaks(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Break(_) => true,
        Stmt::If(branch) => {
            breaks(&branch.body)
                || branch
                    .elif_else_clauses
                    .iter()
                    .any(|clause| breaks(&clause.body))
        }
        _ => false,
    })
}

// Generated binary, comparison and unary expressions have an outer grouping
// pair, which a statement or argument does not need.
pub(super) fn ungroup(value: TokenStream) -> TokenStream {
    let mut trees = value.clone().into_iter();
    if let (Some(TokenTree::Group(group)), None) = (trees.next(), trees.next())
        && group.delimiter() == Delimiter::Parenthesis
        && !group.stream().is_empty()
    {
        return group.stream();
    }
    value
}

// Report whether a condition is the literal `true`, which a `loop` states.
fn is_true_literal(test: &TokenStream) -> bool {
    let mut trees = test.clone().into_iter();
    matches!(
        (trees.next(), trees.next()),
        (Some(TokenTree::Ident(ident)), None) if ident == "true"
    )
}
