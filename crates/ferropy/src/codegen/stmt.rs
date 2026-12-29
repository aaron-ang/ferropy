use std::mem;

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprList, ExprName, ExprSubscript, ExprTuple, ExprYield,
    ExprYieldFrom, Identifier, Operator, Stmt, StmtAssign, StmtAugAssign, StmtFunctionDef, StmtIf,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};

use super::sequence::Sequence;
use super::{
    Emitter, Unsupported, classes,
    expr::{self, Typed},
    iteration::{Iterated, Kind},
    projection::Consumption,
};
use crate::analysis::{
    self,
    aliases::{self, TypeName},
    decorators, flow, named,
    ownership::Operations,
};
use crate::rust_type::RustType;
use crate::syntax;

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
            let reachable = analysis::reachable(&scope.model, body);
            // Statements that ty proves never run still count as diverging when
            // deciding returns and bound names, so the block must diverge in
            // Rust without them. A block of nothing else must not pass for one
            // that ran.
            let skipped = reachable.is_empty() && !body.is_empty()
                || flow::diverges(&scope.model, body)
                    && !flow::diverges(&scope.model, reachable.iter().copied());
            for stmt in reachable {
                scope.checked(stmt)?;
            }
            if skipped {
                let mismatch = expr::mismatch();
                scope.push(quote!(#mismatch;));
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
        let loop_depth = self.loop_depth;
        let bound = self.bound.clone();
        let poisoned = self.poisoned.clone();
        let result = self.stmt(stmt);
        // A statement that ty or the strict gate rejected is already
        // reported, and the names it assigns may hold the wrong types.
        let gated = self.gated(stmt);
        match result {
            Ok(()) if !gated => return Ok(()),
            Ok(()) => {}
            Err(error) => {
                // Partial units can fail on incomplete types. An unrelated
                // rejection must not hide an internal error in a proven unit.
                match error.downcast::<Unsupported>() {
                    Ok(rejection) if !gated => self.rejected.push(rejection),
                    Err(error) if !self.shared.rejected() || !self.partial_unit(stmt) => {
                        return Err(error);
                    }
                    Err(_) if !gated => self.silenced.push(stmt.range()),
                    _ => {}
                }
                (self.loop_depth, self.bound, self.poisoned) = (loop_depth, bound, poisoned);
            }
        }
        self.independent_rejections(stmt);
        // A def's defaults assign no names, and its body binds its own. A
        // rejected nested def leaves its name without a function to call.
        if let Stmt::ClassDef(class) = stmt {
            self.bound.insert(class.name.to_string());
            return Ok(());
        }
        // A rejected decorated def also has no function, and its name is
        // read through storage that the rejected statement never created.
        if let Stmt::FunctionDef(def) = stmt {
            if self.returns.is_some() || decorators::decorated(self.program, self.module, def) {
                self.poison(&def.name);
            } else {
                self.bound.insert(def.name.to_string());
            }
            return Ok(());
        }
        for name in analysis::stored_names(stmt) {
            self.poison(name);
        }
        Ok(())
    }

    // Report whether ty or the strict gate rejected `stmt` outside the
    // statements nested in it, which are checked on their own.
    pub(super) fn gated(&self, stmt: &Stmt) -> bool {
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

    pub(super) fn condition(&mut self, expr: &Expr) -> Result<TokenStream> {
        Ok(ungroup(self.truth(expr)?))
    }

    fn conditional(&mut self, branch: &StmtIf) -> Result<()> {
        let mut before = self.bound.clone();
        let test = self.condition(&branch.test)?;
        self.bind_named(&before, &branch.test, Some(true));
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
        let mut after = (!flow::diverges(&self.model, &branch.body)).then(|| self.bound.clone());
        let mut poisoned_after = self.poisoned.clone();
        let mut exhaustive = false;
        self.bind_named(&before, &branch.test, Some(false));
        before.clone_from(&self.bound);
        for clause in &branch.elif_else_clauses {
            self.bound.clone_from(&before);
            self.poisoned.clone_from(&poisoned);
            if let Some(test) = &clause.test {
                let condition = self.condition(test)?;
                let reached = before.clone();
                self.bind_named(&reached, test, Some(false));
                before.clone_from(&self.bound);
                self.bind_named(&reached, test, Some(true));
                let body = self.block(&clause.body)?;
                code.extend(quote!(else if #condition { #body }));
            } else {
                exhaustive = true;
                let body = self.block(&clause.body)?;
                code.extend(quote!(else { #body }));
            }
            poisoned_after.extend(self.poisoned.drain());
            if !flow::diverges(&self.model, &clause.body) {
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
        // Without an `else`, the path that runs no clause keeps `before`.
        self.bound = match after {
            Some(after) if exhaustive => after,
            Some(after) => before
                .into_iter()
                .filter(|name| after.contains(name))
                .collect(),
            None => before,
        };
        Ok(())
    }

    fn call_statement(&mut self, expr: &Expr, call: &ExprCall) -> Result<()> {
        let code = if analysis::builtin(&self.model, &call.func, "print") {
            self.print(call)?
        } else if analysis::never(&self.model, expr) {
            let (value, _) = self.call(call, RustType::None, Consumption::Typed)?;
            quote!(#value; unreachable!();)
        } else {
            let (value, _) = self.expr(expr)?;
            quote!(#value;)
        };
        self.push(code);
        Ok(())
    }

    fn yield_item(&mut self, expr: &ExprYield) -> Result<()> {
        let item = if let Some(value) = &expr.value {
            self.boxed(value)?
        } else {
            quote!(Value::None)
        };
        self.yield_value(&item);
        Ok(())
    }

    // Suspend the generator's body, once the temporary values of `item` are
    // dropped.
    pub(super) fn yield_value(&mut self, item: &TokenStream) {
        let item = ungroup(item.clone());
        self.push(quote!(let item = #item; yields.item(item).await?;));
    }

    fn yield_from(&mut self, expr: &ExprYieldFrom) -> Result<()> {
        let iterable = self.iterable(&expr.value)?;
        let iterable = self.converted(iterable, RustType::Iterable, expr.value.start())?;
        self.push(quote!(let items = #iterable; yields.all(items).await?;));
        Ok(())
    }

    pub(super) fn function_definition(&mut self, def: &StmtFunctionDef) -> Result<()> {
        self.check_markers(&def.decorator_list)?;
        // An overload signature defines nothing: the implementation after it does.
        if decorators::overload(&self.model, def) {
            for parameter in def.parameters.iter_non_variadic_params() {
                if let Some(default) = &parameter.default {
                    let checks = self.check_bound(default)?;
                    self.push(checks);
                }
            }
            return Ok(());
        }
        let key = if self.returns.is_none() {
            def.name.to_string()
        } else {
            let key = self.nested.get(def.name.as_str());
            key.ok_or_else(|| anyhow!("{}: undeclared function", self.location(def.start())))?
                .clone()
        };
        if decorators::decorated(self.program, self.module, def) {
            return self.decorated_definition(def, &key);
        }
        self.store_defaults(def, &key)?;
        self.define(def, &key)
    }

    pub(super) fn stmt(&mut self, stmt: &Stmt) -> Result<()> {
        let targets = named::header_targets(stmt);
        let rebinding = targets.into_iter().map(|name| name.id.to_string());
        let outer = mem::replace(&mut self.rebinding, rebinding.collect());
        let result = self.statement(stmt);
        self.rebinding = outer;
        result
    }

    fn type_name(&mut self, name: &ExprName, value: Option<&Expr>) -> Result<()> {
        if let Some(value) = value {
            let checks = self.check_bound(value)?;
            self.push(checks);
        }
        self.bind_type(name.id.as_str());
        Ok(())
    }

    fn statement(&mut self, stmt: &Stmt) -> Result<()> {
        // A type variable or alias has no runtime value, so its name only records that
        // the declaration ran.
        if let Some(TypeName { name, value }) = aliases::type_name(&self.model, stmt) {
            return self.type_name(name, value);
        }
        match stmt {
            Stmt::Assign(assign) => self.assignment(assign)?,
            Stmt::Delete(delete) => {
                for target in &delete.targets {
                    self.delete(target)?;
                }
            }
            Stmt::AugAssign(assign) => match assign.target.as_ref() {
                Expr::Name(name)
                    if assign.op == Operator::Add
                        && self.append(name, &assign.target, &assign.value)? => {}
                Expr::Name(name) => {
                    let left = self.expr(&assign.target)?;
                    let right = self.augmented_right(&assign.value, assign.op, left.1)?;
                    let (value, ty) =
                        self.augmented([&assign.target, &assign.value], left, assign.op, right)?;
                    self.assign(name, value, ty)?;
                }
                Expr::Subscript(sub) => self.augment_item(assign, sub)?,
                Expr::Attribute(attr) => self.augment_attribute(assign, attr)?,
                _ => bail!(
                    "{}: unsupported assignment target",
                    self.location(stmt.start())
                ),
            },
            Stmt::Break(_) if self.loop_depth > 0 => self.break_loop(),
            Stmt::Continue(_) if self.loop_depth > 0 => {
                let label = &self.exits.next;
                self.push(quote!(continue #label;));
            }
            Stmt::Pass(_) | Stmt::Global(_) | Stmt::Nonlocal(_) => {}
            Stmt::FunctionDef(def) => self.function_definition(def)?,
            Stmt::ClassDef(class) => self.class_definition(class)?,
            // CPython keeps a docstring in `__doc__`, which reads reject, and
            // discards any other string literal or `...` statement.
            Stmt::Expr(s) if syntax::inert(&s.value) => {}
            // An annotation alone declares a type and binds nothing.
            Stmt::AnnAssign(assign) if assign.value.is_none() && assign.target.is_name_expr() => {}
            Stmt::Import(_) | Stmt::ImportFrom(_) => self.import(stmt)?,
            Stmt::For(stmt) => self.for_loop(stmt)?,
            Stmt::While(stmt) => self.while_loop(stmt)?,
            Stmt::If(branch) => self.conditional(branch)?,
            Stmt::Match(stmt) => self.match_statement(stmt)?,
            // The annotation of an attribute declares it for ty only.
            Stmt::AnnAssign(assign) if let Expr::Attribute(attr) = assign.target.as_ref() => {
                if let Some(value) = &assign.value {
                    self.assign_attribute(attr, value)?;
                }
            }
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
                    (Some(expr), Some(ty)) => self.return_value(expr, ty)?,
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
            Stmt::Raise(raise) => self.raise(raise)?,
            Stmt::Assert(assert) => self.assert(assert)?,
            Stmt::Try(clauses) => self.try_statement(clauses)?,
            Stmt::With(statement) => self.with_items(&statement.items, &statement.body)?,
            Stmt::Expr(s) if let Expr::Call(call) = s.value.as_ref() => {
                self.call_statement(&s.value, call)?;
            }
            Stmt::Expr(s) if let Expr::Named(named) = s.value.as_ref() => {
                let (value, ty) = self.expr(&named.value)?;
                self.assign_target(&named.target, value, Source::Typed(ty))?;
            }
            Stmt::Expr(s) if let Expr::Yield(item) = s.value.as_ref() => self.yield_item(item)?,
            Stmt::Expr(s) if let Expr::YieldFrom(delegation) = s.value.as_ref() => {
                self.yield_from(delegation)?;
            }
            // The emitter resolves the names where it reads and binds them.
            _ => bail!("{}: unsupported statement", self.location(stmt.start())),
        }
        Ok(())
    }
}

impl Emitter<'_, '_> {
    // The right operand of an augmented assignment. A list or dict takes the
    // items of any iterable, which a `range` has no value for.
    pub(super) fn augmented_right(
        &mut self,
        value: &Expr,
        op: Operator,
        left: RustType,
    ) -> Result<Typed> {
        if (op == Operator::Add && left == RustType::List)
            || (op == Operator::BitOr && left == RustType::Dict)
        {
            self.iterable(value)
        } else {
            self.expr(value)
        }
    }

    fn assignment(&mut self, assign: &StmtAssign) -> Result<()> {
        let [target] = assign.targets.as_slice() else {
            return self.chained_assignment(&assign.targets, &assign.value);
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
            Expr::Subscript(sub) if self.item_class(sub).is_some() => {
                let (value, ty) = self.expr(&assign.value)?;
                self.object_item_store(sub, (ungroup(value), ty))?;
            }
            Expr::Subscript(sub) => {
                let value = expr::boxed(self.expr(&assign.value)?);
                let mut sequence = Sequence::default();
                let value = sequence.bind("value", value);
                let store = self.capture(|scope| scope.store(sub, &value))?;
                self.push(sequence.block(store));
            }
            Expr::Attribute(attr) => self.assign_attribute(attr, &assign.value)?,
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                self.unpack_assignment(elts, &assign.value)?;
            }
            _ => bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            ),
        }
        Ok(())
    }

    // Python evaluates the value once, then assigns each target from left to
    // right.
    fn chained_assignment(&mut self, targets: &[Expr], value: &Expr) -> Result<()> {
        let (code, ty) = self.expr(value)?;
        let mut sequence = Sequence::default();
        let held = sequence.bind("value", code);
        let block = self.capture(|scope| {
            for (index, target) in targets.iter().enumerate() {
                let value = if ty.is_copy() || index + 1 == targets.len() {
                    held.clone()
                } else {
                    quote!(#held.clone())
                };
                match target {
                    Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                        let value = expr::boxed((value, ty));
                        scope.unpack(elts, &value)?;
                    }
                    _ => scope.assign_target(target, value, Source::Typed(ty))?,
                }
            }
            Ok(())
        })?;
        self.push(sequence.block(block));
        Ok(())
    }

    // Python evaluates the value before the object.
    fn assign_attribute(&mut self, attr: &ExprAttribute, value: &Expr) -> Result<()> {
        let (code, ty) = self.expr(value)?;
        if is_literal(value) {
            return self.set_attribute(attr, code, Source::Typed(ty));
        }
        let mut sequence = Sequence::default();
        let value = sequence.bind("value", code);
        let block = self.capture(|scope| scope.set_attribute(attr, value, Source::Typed(ty)))?;
        self.push(sequence.block(block));
        Ok(())
    }

    // Python evaluates every argument, keywords last, before it converts any
    // to text, so a later argument can mutate an earlier container. Only
    // arguments that are not stable, including global reads, need
    // temporaries.
    pub(super) fn print(&mut self, call: &ExprCall) -> Result<TokenStream> {
        let args = &call.arguments.args;
        let mut separator = Piece::Text(" ".to_owned());
        let mut end = Piece::Text("\n".to_owned());
        let keywords = call.arguments.keywords.iter().map(|keyword| {
            let name = keyword.arg.as_ref().map(Identifier::as_str);
            (name, &keyword.value)
        });
        let evaluated = keywords
            .clone()
            .filter(|(_, value)| {
                !value.is_string_literal_expr()
                    && !value.is_none_literal_expr()
                    && !value.is_boolean_literal_expr()
            })
            .count();
        let mut flush = Flush::Never;
        let mut temporaries = Sequence::default();
        let mut printables = Vec::new();
        let spread = self.print_spread(args, evaluated, &mut temporaries)?;
        let starred = spread.is_some();
        let mut formats = false;
        for (i, arg) in args.iter().enumerate().filter(|_| !starred) {
            let (value, ty) = if args.len() + evaluated > 1 && !self.stable(arg) {
                let (code, ty) = self.observed(arg)?;
                (temporaries.bind(&format!("p{i}"), code), ty)
            } else if !matches!(arg, Expr::Name(_))
                || matches!(self.ty(arg)?, RustType::Optional(_))
            {
                // Boxing an optional local takes ownership, so read a copy.
                self.observed(arg)?
            } else {
                self.borrowed(arg)?
            };
            formats |= classes::nests(ty) && self.classes.formats();
            let complex = ty == RustType::Complex;
            let value = expr::displayed((value, ty))?;
            printables.push(if complex {
                quote!(#value.to_string())
            } else {
                value
            });
        }
        let unused = !starred && args.len() < 2;
        for (name, value) in keywords {
            match name {
                Some("flush") => flush = self.print_flush(value, &mut temporaries)?,
                Some("sep") => {
                    if let Some(piece) = self.print_piece("sep", value, unused, &mut temporaries)? {
                        separator = piece;
                    }
                }
                Some("end") => {
                    if let Some(piece) = self.print_piece("end", value, false, &mut temporaries)? {
                        end = piece;
                    }
                }
                _ => bail!(
                    "{}: unsupported print keyword",
                    self.location(value.start())
                ),
            }
        }
        let print = if let Some(spread) = spread {
            let separator = separator.tokens();
            let end = end.tokens();
            quote!({
                for (i, value) in (#spread).iter().enumerate() {
                    if i > 0 {
                        rt::print!("{}", #separator);
                    }
                    rt::print!("{}", value.to_str()?);
                }
                rt::print!("{}", #end);
            })
        } else if printables.len() > 1 && formats {
            // The conversion of a later argument can print or raise.
            let last = printables.len() - 1;
            printables
                .into_iter()
                .enumerate()
                .map(|(i, printable)| {
                    let after = if i == last { &end } else { &separator };
                    printed(vec![printable], &separator, after)
                })
                .collect()
        } else {
            printed(printables, &separator, &end)
        };
        let print = match flush {
            Flush::Never => print,
            Flush::Always => quote!(#print rt::stdio::flush();),
            Flush::Value => quote!(#print if flush { rt::stdio::flush(); }),
        };
        Ok(temporaries.block(print))
    }

    // Collect the values of starred arguments, or return `None` when there
    // are none. CPython unpacks a lone starred argument only when it calls
    // `print`, after the keywords run.
    fn print_spread(
        &mut self,
        args: &[Expr],
        evaluated: usize,
        temporaries: &mut Sequence,
    ) -> Result<Option<TokenStream>> {
        Ok(match args {
            _ if !args.iter().any(Expr::is_starred_expr) => None,
            [Expr::Starred(starred)] if evaluated > 0 => {
                let iterable = temporaries.bind("p0", self.starred(starred)?);
                Some(quote!(#iterable.starred()?))
            }
            _ if evaluated == 0 => Some(self.elements(args)?),
            _ => Some(temporaries.bind("p0", self.elements(args)?)),
        })
    }

    // ty accepts slice keys for a dict, which only lists support here.
    fn slice_target(&self, sub: &ExprSubscript, ty: RustType, action: &str) -> Result<()> {
        if ty == RustType::List {
            return Ok(());
        }
        Err(Unsupported::operation(
            sub,
            format!("{action} a slice of `{}`", self.python_type(&sub.value)),
        ))
    }

    fn print_flush(&mut self, value: &Expr, temporaries: &mut Sequence) -> Result<Flush> {
        Ok(match value {
            Expr::BooleanLiteral(literal) if literal.value => Flush::Always,
            Expr::BooleanLiteral(_) => Flush::Never,
            _ => {
                temporaries.bind("flush", self.truth(value)?);
                Flush::Value
            }
        })
    }

    // Translate a `sep` or `end` value, or return `None` when only its
    // effects matter: a separator between fewer than two arguments is unused.
    fn print_piece(
        &mut self,
        name: &str,
        value: &Expr,
        unused: bool,
        temporaries: &mut Sequence,
    ) -> Result<Option<Piece>> {
        let default = if name == "sep" { " " } else { "\n" };
        Ok(Some(match value {
            Expr::StringLiteral(literal) => Piece::Text(literal.value.to_str().to_owned()),
            Expr::NoneLiteral(_) => Piece::Text(default.to_owned()),
            _ if unused => {
                let (code, _) = self.expr(value)?;
                let code = ungroup(code);
                temporaries.run(quote!(let _ = #code;));
                return Ok(None);
            }
            _ => {
                let code = match self.expr(value)? {
                    (code, RustType::String) => code,
                    (code, RustType::Optional(inner)) if *inner == RustType::String => {
                        quote!(#code.unwrap_or_else(|| String::from(#default)))
                    }
                    (code, RustType::None) => expr::discard(&code, quote!(String::from(#default))),
                    _ => bail!(
                        "{}: print keywords take a string or None",
                        self.location(value.start())
                    ),
                };
                Piece::Value(temporaries.bind(name, code))
            }
        }))
    }

    // Report whether evaluating `expr` neither raises nor changes its value
    // when other arguments of the same call run. Calls cannot rebind a
    // function's locals, and `__name__` and literals are fixed.
    pub(super) fn stable(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Name(name) => {
                self.stored(name).is_some() || analysis::implicit(&self.model, name)
            }
            _ => is_literal(expr),
        }
    }

    fn store(&mut self, sub: &ExprSubscript, value: &TokenStream) -> Result<()> {
        if let Expr::Slice(slice) = sub.slice.as_ref() {
            let (container, ty) = self.borrowed(&sub.value)?;
            self.slice_target(sub, ty, "assigning to")?;
            let slice = self.slice(slice)?;
            self.push(quote!(#container.assign_slice(#slice, #value)?;));
            return Ok(());
        }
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

    // Delete each element of a tuple or list target in turn, as Python does.
    fn delete(&mut self, target: &Expr) -> Result<()> {
        match target {
            Expr::Name(name) => self.unbind(name)?,
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for element in elts {
                    self.delete(element)?;
                }
            }
            Expr::Subscript(sub) if let Expr::Slice(slice) = sub.slice.as_ref() => {
                let (container, ty) = self.borrowed(&sub.value)?;
                self.slice_target(sub, ty, "deleting")?;
                let slice = self.slice(slice)?;
                self.push(quote!(#container.delete_slice(#slice);));
            }
            Expr::Subscript(sub) if self.item_class(sub).is_some() => {
                self.object_item_delete(sub)?;
            }
            Expr::Subscript(sub) => {
                let (container, ty, key) = self.subscript(sub)?;
                if !matches!(ty, RustType::List | RustType::Dict) {
                    bail!(
                        "{}: item deletion needs a list or dict",
                        self.location(sub.start())
                    );
                }
                self.push(quote!(#container.delete(#key)?;));
            }
            Expr::Attribute(attr) => self.delete_attribute(attr)?,
            _ => bail!(
                "{}: unsupported deletion target",
                self.location(target.start())
            ),
        }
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
                    Source::Boxed => expr::unbox(value, self.ty(target)?)?,
                };
                self.assign(name, value, ty)
            }
            Expr::Subscript(sub) if self.item_class(sub).is_some() => {
                let ty = match source {
                    Source::Typed(ty) => ty,
                    Source::Boxed => RustType::Value,
                };
                self.object_item_store(sub, (value, ty))
            }
            Expr::Subscript(sub) => {
                let value = match source {
                    Source::Typed(ty) => expr::boxed((value, ty)),
                    Source::Boxed => value,
                };
                self.store(sub, &value)
            }
            Expr::Attribute(attr) => self.set_attribute(attr, value, source),
            _ => bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            ),
        }
    }

    // Unpack a boxed iterable into targets, left to right.
    pub(super) fn unpack(&mut self, targets: &[Expr], value: &TokenStream) -> Result<()> {
        self.unpack_nested(targets, value, 0)
    }

    // Each nesting level names its elements apart, so a nested target
    // cannot shadow an element that a later target still reads.
    fn unpack_nested(&mut self, targets: &[Expr], value: &TokenStream, depth: usize) -> Result<()> {
        let names = (0..targets.len())
            .map(|i| match depth {
                0 => format_ident!("t{i}"),
                _ => format_ident!("t{depth}_{i}"),
            })
            .collect::<Vec<_>>();
        if let Some(star) = targets.iter().position(Expr::is_starred_expr) {
            let (before, rest, after) = (&names[..star], &names[star], &names[star + 1..]);
            let values = Operations::owned(quote!(#value.unpack_starred()?));
            self.push(quote!(let ([#(#before),*], #rest, [#(#after),*]) = #values;));
        } else {
            let values = Operations::owned(quote!(#value.unpack()?));
            self.push(quote!(let [#(#names),*] = #values;));
        }
        for (target, name) in targets.iter().zip(names) {
            match target {
                Expr::Starred(starred) => match starred.value.as_ref() {
                    Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                        self.unpack_nested(elts, &quote!(Value::from(#name)), depth + 1)?;
                    }
                    rest => {
                        self.assign_target(rest, quote!(#name), Source::Typed(RustType::List))?;
                    }
                },
                Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                    self.unpack_nested(elts, &quote!(#name), depth + 1)?;
                }
                _ => self.assign_target(target, quote!(#name), Source::Boxed)?,
            }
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
                    && !tuple.elts.iter().chain(targets).any(Expr::is_starred_expr) =>
            {
                let mut sources = Vec::new();
                for (i, element) in tuple.elts.iter().enumerate() {
                    let (code, ty) = self.expr(element)?;
                    let (name, code) = (format_ident!("t{i}"), ungroup(code));
                    self.push(quote!(let #name = #code;));
                    sources.push((name, ty));
                }
                for (target, (name, ty)) in targets.iter().zip(sources) {
                    match target {
                        Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                            self.unpack_nested(elts, &expr::boxed((quote!(#name), ty)), 1)?;
                        }
                        _ => self.assign_target(target, quote!(#name), Source::Typed(ty))?,
                    }
                }
            }
            _ => {
                let Iterated { value: code, kind } = self.iterated(value)?;
                let code = match kind {
                    Kind::Typed(RustType::Tuple | RustType::Value | RustType::Union(_), _) => code,
                    Kind::Typed(ty, _)
                        if !matches!(ty, RustType::Generator | RustType::Iterable) =>
                    {
                        quote!(Value::from(#code))
                    }
                    kind => {
                        let Some(pass) = self.pass(kind, code)? else {
                            bail!(
                                "{}: ty accepted unpacking a value that does not iterate",
                                self.location(value.start())
                            );
                        };
                        let values = pass.values();
                        // One item more than the targets shows that there are
                        // too many.
                        let limit = if targets.iter().any(Expr::is_starred_expr) {
                            quote!(usize::MAX)
                        } else {
                            let limit = Literal::usize_unsuffixed(targets.len() + 1);
                            quote!(#limit)
                        };
                        quote!(Value::from(PyTuple::collected(#values, #limit)?))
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
        if self.item_class(sub).is_some() {
            return self.augment_object_item(assign, sub);
        }
        let (container, ty) = self.expr(&sub.value)?;
        if let Expr::Slice(slice) = sub.slice.as_ref() {
            self.slice_target(sub, ty, "assigning to")?;
            let slice = self.slice(slice)?;
            let left = (
                Operations::allocate(quote!(target.slice(slice))),
                RustType::List,
            );
            let right = self.augmented_right(&assign.value, assign.op, left.1)?;
            let value = self.augmented([&assign.target, &assign.value], left, assign.op, right)?;
            let value = expr::boxed(value);
            let mut sequence = Sequence::default();
            let target = sequence.bind("target", container);
            let slice = sequence.bind("slice", slice);
            let value = sequence.bind("value", value);
            self.push(sequence.block(quote!(#target.assign_slice(#slice, #value)?;)));
            return Ok(());
        }
        let (key, read, write) = match ty {
            RustType::List => match self.ty(sub.slice.as_ref())? {
                // CPython calls `__index__` for the read and again for the store.
                RustType::Object(_) | RustType::Union(_) => {
                    let (key, key_ty) = self.expr(&sub.slice)?;
                    let range = sub.slice.as_ref().range();
                    let read = self.object_index(range, (quote!(key), key_ty))?;
                    let write = self.object_index(range, (quote!(key), key_ty))?;
                    (ungroup(key), quote!(&{ #read }), quote!(&{ #write }))
                }
                _ => (
                    self.expected(&sub.slice, RustType::Int)?,
                    quote!(&key),
                    quote!(&key),
                ),
            },
            RustType::Dict => (self.boxed(&sub.slice)?, quote!(key.clone()), quote!(key)),
            _ => bail!(
                "{}: item assignment needs a list or dict",
                self.location(sub.start())
            ),
        };
        let available = self.mutable_item_type(&sub.value, ty)?;
        let inferred = self.ty(assign.target.as_ref())?;
        let left =
            Consumption::Typed.project(sub, quote!(target.get(#read)?), inferred, available)?;
        let right = self.augmented_right(&assign.value, assign.op, left.1)?;
        let value = self.augmented([&assign.target, &assign.value], left, assign.op, right)?;
        let value = expr::boxed(value);
        let mut sequence = Sequence::default();
        let target = sequence.bind("target", container);
        sequence.bind("key", key);
        let value = sequence.bind("value", value);
        self.push(sequence.block(quote!(#target.set(#write, #value)?;)));
        Ok(())
    }
}

enum Flush {
    Never,
    Always,
    Value,
}

fn printed(printables: Vec<TokenStream>, separator: &Piece, end: &Piece) -> TokenStream {
    let mut format = String::new();
    let mut values = Vec::new();
    for (i, printable) in printables.into_iter().enumerate() {
        if i > 0 {
            separator.write(&mut format, &mut values);
        }
        format.push_str("{}");
        values.push(printable);
    }
    // The common `end` keeps the line macro.
    if matches!(end, Piece::Text(text) if text == "\n") {
        if format.is_empty() {
            quote!(rt::println!();)
        } else {
            let format = Literal::string(&format);
            let print = Operations::formatted(quote!(rt::println!(#format, #(#values),*)));
            quote!(#print;)
        }
    } else {
        end.write(&mut format, &mut values);
        if format.is_empty() {
            TokenStream::new()
        } else {
            let format = Literal::string(&format);
            let print = Operations::formatted(quote!(rt::print!(#format, #(#values),*)));
            quote!(#print;)
        }
    }
}

// Text that `print` writes between or after its arguments.
enum Piece {
    Text(String),
    Value(TokenStream),
}

impl Piece {
    fn tokens(&self) -> TokenStream {
        match self {
            Self::Text(text) => quote!(#text),
            Self::Value(value) => quote!(&#value),
        }
    }

    fn write(&self, format: &mut String, values: &mut Vec<TokenStream>) {
        match self {
            Self::Text(text) => format.push_str(&text.replace('{', "{{").replace('}', "}}")),
            Self::Value(value) => {
                format.push_str("{}");
                values.push(value.clone());
            }
        }
    }
}

fn is_literal(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::NumberLiteral(_)
            | Expr::StringLiteral(_)
            | Expr::BytesLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_)
    )
}

// Generated binary, comparison and unary expressions have an outer grouping
// pair, which a statement or argument does not need.
pub(super) fn ungroup(value: TokenStream) -> TokenStream {
    Operations::ungroup(value)
}
