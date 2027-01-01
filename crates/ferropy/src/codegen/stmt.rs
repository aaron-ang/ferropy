use std::mem;

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprList, ExprName, ExprTuple, Identifier, Stmt, StmtAssign,
    StmtAugAssign, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};

use super::sequence::Sequence;
use super::{
    Emitter, Unsupported, classes, expr,
    iteration::{Iterated, Kind},
    projection::Consumption,
};
use crate::analysis::{self, decorators, named, ownership::Operations};
use crate::hir::{
    body::{BlockId, ExprId, HirBody, HirElifElse, HirExpr, HirExprStmtKind, HirStmt, StmtId},
    ops::HirOperator,
};
use crate::rust_type::RustType;

#[derive(Clone, Copy)]
pub(super) enum Source {
    // A native value with this static type.
    Typed(RustType),
    // A tagged `Value`, unboxed to the type ty reports for the target.
    Boxed,
}

impl Emitter<'_, '_> {
    // Emit the statements of a lowered HIR block and return them.
    pub(super) fn block(&mut self, hir_body: &HirBody, block_id: BlockId) -> Result<TokenStream> {
        self.capture(|scope| {
            let block = hir_body.block(block_id);
            for &stmt_id in &block.stmts {
                scope.checked(hir_body, stmt_id)?;
            }
            if block.skipped_unreachable {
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
    pub(super) fn checked(&mut self, hir_body: &HirBody, stmt_id: StmtId) -> Result<()> {
        let node = hir_body.stmt(stmt_id);
        let stmt = node.ast;
        let loop_depth = self.loop_depth;
        let bound = self.bound.clone();
        let poisoned = self.poisoned.clone();
        let result = self.stmt(hir_body, stmt_id);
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
                    Err(error)
                        if !self.shared.rejected()
                            || !self.partial_unit(super::operands::StmtSite(stmt)) =>
                    {
                        return Err(error);
                    }
                    Err(_) if !gated => self.silenced.push(node.range),
                    _ => {}
                }
                (self.loop_depth, self.bound, self.poisoned) = (loop_depth, bound, poisoned);
            }
        }
        self.independent_rejections(super::operands::StmtSite(stmt));
        // A def's defaults assign no names, and its body binds its own. A
        // rejected nested def or class leaves its name without storage.
        match &node.kind {
            HirStmt::ClassDef { raw: class } => {
                if self.returns.is_some() {
                    self.poison(&class.name);
                } else {
                    self.bound.insert(class.name.to_string());
                }
                return Ok(());
            }
            // A rejected decorated def also has no function, and its name is
            // read through storage that the rejected statement never created.
            HirStmt::FunctionDef { raw: def } => {
                if self.returns.is_some() || decorators::decorated(self.program, self.module, def) {
                    self.poison(&def.name);
                } else {
                    self.bound.insert(def.name.to_string());
                }
                return Ok(());
            }
            _ => {}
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

    fn conditional(
        &mut self,
        hir_body: &HirBody,
        test_id: ExprId,
        then_block: BlockId,
        elif_else: &[HirElifElse],
    ) -> Result<()> {
        let test_node = hir_body.expr(test_id);
        let test_expr = test_node.ast;
        let mut before = self.bound.clone();
        let test = self.condition(test_expr)?;
        self.bind_named(&before, test_expr, Some(true));
        if matches!(test_node.kind, HirExpr::Bool(true)) && elif_else.is_empty() {
            let body = self.block(hir_body, then_block)?;
            self.push(quote!({ #body }));
            return Ok(());
        }
        // Each clause starts from the names poisoned before the `if`, and any
        // clause's rejection poisons the names after it.
        let poisoned = self.poisoned.clone();
        let body = self.block(hir_body, then_block)?;
        let mut code = quote!(if #test { #body });
        let mut after = (!hir_body.block(then_block).diverges).then(|| self.bound.clone());
        let mut poisoned_after = self.poisoned.clone();
        let mut exhaustive = false;
        self.bind_named(&before, test_expr, Some(false));
        before.clone_from(&self.bound);
        for clause in elif_else {
            self.bound.clone_from(&before);
            self.poisoned.clone_from(&poisoned);
            if let Some(clause_test_id) = clause.test {
                let clause_test = hir_body.expr(clause_test_id).ast;
                let condition = self.condition(clause_test)?;
                let reached = before.clone();
                self.bind_named(&reached, clause_test, Some(false));
                before.clone_from(&self.bound);
                self.bind_named(&reached, clause_test, Some(true));
                let body = self.block(hir_body, clause.body)?;
                code.extend(quote!(else if #condition { #body }));
            } else {
                exhaustive = true;
                let body = self.block(hir_body, clause.body)?;
                code.extend(quote!(else { #body }));
            }
            poisoned_after.extend(self.poisoned.drain());
            if !hir_body.block(clause.body).diverges {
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

    // Emit a statement that calls a function or awaits its coroutine.
    fn call_statement(&mut self, expr: &Expr) -> Result<()> {
        let code = if let Expr::Call(call) = expr
            && analysis::builtin(&self.model, &call.func, "print")
        {
            self.print(call)?
        } else if let Expr::Call(call) = expr
            && let Some(driven) = self.drive(
                &super::operands::Operand::Expr(&call.func),
                &super::operands::positional_args(&call.arguments.args),
            )?
        {
            quote!(#driven;)
        } else if let Expr::Await(awaited) = expr {
            let value = super::operands::Operand::Expr(&awaited.value);
            if analysis::never(&self.model, expr) {
                let code = self.await_statement(&value, RustType::None)?;
                quote!(#code unreachable!();)
            } else {
                let ty = self.ty(expr)?;
                self.await_statement(&value, ty)?
            }
        } else if analysis::never(&self.model, expr) {
            let Expr::Call(call) = expr else {
                bail!("{}: expected a call", self.location(expr.start()));
            };
            let (value, _) = self.call(call, RustType::None, Consumption::Typed)?;
            quote!(#value; unreachable!();)
        } else {
            let (value, _) = self.expr(expr)?;
            quote!(#value;)
        };
        self.push(code);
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
            return self.check_signature(def);
        }
        let key = if self.returns.is_none() {
            def.name.to_string()
        } else {
            let key = self.nested.get(def.name.as_str());
            key.ok_or_else(|| anyhow!("{}: undeclared function", self.location(def.start())))?
                .clone()
        };
        if decorators::decorated(self.program, self.module, def) {
            let decs: Vec<_> = decorators::running(self.program, self.module, def)
                .into_iter()
                .map(|d| (d.range(), super::operands::Operand::Expr(&d.expression)))
                .collect();
            let ty = self.ty(def)?;
            let defaults = self.def_default_operands(def);
            return self.decorated_definition(
                def.name.as_str(),
                def.name.range(),
                &key,
                ty,
                &decs,
                |scope| scope.store_defaults(&key, &defaults, |scope| scope.check_signature(def)),
            );
        }
        let defaults = self.def_default_operands(def);
        self.store_defaults(&key, &defaults, |scope| scope.check_signature(def))?;
        self.define(def, &key)
    }

    pub(super) fn stmt(&mut self, hir_body: &HirBody, stmt_id: StmtId) -> Result<()> {
        let node = hir_body.stmt(stmt_id);
        let targets = named::header_targets(node.ast);
        let rebinding = targets.into_iter().map(|name| name.id.to_string());
        let outer = mem::replace(&mut self.rebinding, rebinding.collect());
        let result = self.statement(hir_body, stmt_id);
        self.rebinding = outer;
        result?;
        // Python evaluates the annotation of a module's variable after it
        // assigns the value, and never evaluates that of a local variable.
        match &node.kind {
            HirStmt::AnnAssign { annotation, .. } if self.returns.is_none() => {
                self.check_annotation(hir_body.expr(*annotation).ast)
            }
            _ => Ok(()),
        }
    }

    fn type_name(&mut self, stmt: &Stmt, name: &ExprName, value: Option<&Expr>) -> Result<()> {
        if let Some(value) = value {
            let checks = self.check_bound(value)?;
            self.push(checks);
        } else if let Stmt::Assign(assign) = stmt
            && let Expr::Call(call) = assign.value.as_ref()
        {
            // The call that makes a type variable evaluates its arguments.
            let mut checks = self.check_bound(&call.func)?;
            for argument in call.arguments.iter_source_order() {
                checks.extend(self.check_bound(argument.value())?);
            }
            self.push(checks);
        }
        self.bind_type(name.id.as_str());
        Ok(())
    }

    fn statement(&mut self, hir_body: &HirBody, stmt_id: StmtId) -> Result<()> {
        let node = hir_body.stmt(stmt_id);
        match &node.kind {
            // A type variable or alias has no runtime value, so its name only records that
            // the declaration ran.
            HirStmt::TypeAlias { name, value } => {
                self.type_name(node.ast, name, value.map(|id| hir_body.expr(id).ast))
            }
            HirStmt::Assign { raw, .. } => self.assignment(raw),
            HirStmt::Delete { targets } => {
                for &target in targets {
                    self.delete(hir_body.expr(target).ast)?;
                }
                Ok(())
            }
            HirStmt::AugAssign {
                target,
                op,
                value,
                raw: assign,
            } => self.aug_assign(hir_body, node.range, *target, *op, *value, assign),
            HirStmt::Break if self.loop_depth > 0 => {
                self.break_loop();
                Ok(())
            }
            HirStmt::Continue if self.loop_depth > 0 => {
                let code = self.continue_expr();
                self.push(quote!(#code;));
                Ok(())
            }
            HirStmt::Pass | HirStmt::Global | HirStmt::Nonlocal => Ok(()),
            HirStmt::FunctionDef { raw: def } => self.function_definition(def),
            HirStmt::ClassDef { raw: class } => self.class_definition(class),
            HirStmt::Import { raw } => self.import(raw),
            HirStmt::For {
                body,
                orelse,
                raw: stmt,
                ..
            } => self.for_loop(
                hir_body,
                stmt_id,
                super::operands::ForLoopSite(stmt),
                *body,
                *orelse,
            ),
            HirStmt::While {
                body,
                orelse,
                raw: stmt,
                ..
            } => self.while_loop(
                hir_body,
                stmt_id,
                super::operands::WhileLoopSite(stmt),
                *body,
                *orelse,
            ),
            HirStmt::If {
                test,
                body,
                elif_else,
                ..
            } => self.conditional(hir_body, *test, *body, elif_else),
            HirStmt::Match {
                subject,
                cases,
                exhaustive,
                ..
            } => self.match_statement(hir_body, *subject, cases, *exhaustive),
            HirStmt::AnnAssign {
                target,
                annotation,
                value,
                ..
            } => self.ann_assign(hir_body, node.range, *target, *annotation, *value),
            HirStmt::Return { value } => self.return_stmt(hir_body, node.range, *value),
            HirStmt::Raise { raw: raise, .. } => self.raise(raise),
            HirStmt::Assert { raw: assert, .. } => self.assert(assert),
            HirStmt::Try {
                body,
                handlers,
                orelse,
                finalbody,
                raw: clauses,
                ..
            } => self.try_statement(hir_body, clauses, *body, handlers, *orelse, *finalbody),
            HirStmt::With {
                body,
                raw: statement,
                ..
            } => self.with_items(hir_body, statement, &statement.items, *body),
            HirStmt::Expr { kind, value } => self.expr_stmt(hir_body, node.range, kind, *value),
            // The emitter resolves the names where it reads and binds them.
            _ => bail!(
                "{}: unsupported statement",
                self.location(node.range.start())
            ),
        }
    }

    fn aug_assign(
        &mut self,
        hir_body: &HirBody,
        range: TextRange,
        target: ExprId,
        op: HirOperator,
        value: ExprId,
        assign: &StmtAugAssign,
    ) -> Result<()> {
        match &hir_body.expr(target).kind {
            HirExpr::Name(name)
                if op == HirOperator::Add
                    && self.append(
                        name,
                        hir_body.expr(target).ast,
                        hir_body.expr(value).ast,
                    )? =>
            {
                Ok(())
            }
            HirExpr::Name(name) => {
                let left = self.expr_id(hir_body, target)?;
                let (value, ty) = self.augmented(
                    assign.op.into(),
                    &super::operands::Operand::Expr(&assign.target),
                    &super::operands::Operand::Expr(&assign.value),
                    left,
                )?;
                self.assign(name, value, ty)
            }
            HirExpr::Subscript { raw: sub, .. } => self.augment_item(
                assign.op.into(),
                &super::operands::Operand::Expr(&assign.target),
                &super::operands::Operand::Expr(&assign.value),
                super::operands::SubscriptSite(sub),
            ),
            HirExpr::Attribute { raw: attr, .. } => self.augment_attribute(assign, attr),
            _ => bail!(
                "{}: unsupported assignment target",
                self.location(range.start())
            ),
        }
    }

    fn return_stmt(
        &mut self,
        hir_body: &HirBody,
        range: TextRange,
        value: Option<ExprId>,
    ) -> Result<()> {
        let value = match (value, self.returns) {
            (Some(expr_id), Some(ty)) => self.return_value(hir_body.expr(expr_id).ast, ty)?,
            (None, Some(ty)) => {
                expr::convert((quote!(()), RustType::None), ty).ok_or_else(|| {
                    anyhow!(
                        "{}: expected a function return value",
                        self.location(range.start())
                    )
                })?
            }
            (_, None) => bail!("{}: return outside function", self.location(range.start())),
        };
        let code = self.return_expr(&value);
        self.push(quote!(#code;));
        Ok(())
    }

    fn expr_stmt(
        &mut self,
        hir_body: &HirBody,
        range: TextRange,
        kind: &HirExprStmtKind,
        value: ExprId,
    ) -> Result<()> {
        match kind {
            // CPython keeps a docstring in `__doc__`, which reads reject, and
            // discards any other string literal or `...` statement.
            HirExprStmtKind::Inert => Ok(()),
            HirExprStmtKind::CallOrAwait => self.call_statement(hir_body.expr(value).ast),
            HirExprStmtKind::Named { target, value } => {
                let (value, ty) = self.expr_id(hir_body, *value)?;
                self.assign_target(hir_body.expr(*target).ast, value, Source::Typed(ty))
            }
            HirExprStmtKind::Yield(item) => self.yield_item(
                item.value
                    .as_deref()
                    .map(super::operands::Operand::Expr)
                    .as_ref(),
            ),
            HirExprStmtKind::YieldFrom(delegation) => {
                self.yield_from(&super::operands::Operand::Expr(&delegation.value))
            }
            HirExprStmtKind::Other => {
                bail!("{}: unsupported statement", self.location(range.start()))
            }
        }
    }

    fn ann_assign(
        &mut self,
        hir_body: &HirBody,
        range: TextRange,
        target: ExprId,
        annotation: ExprId,
        value: Option<ExprId>,
    ) -> Result<()> {
        match (&hir_body.expr(target).kind, value) {
            // An annotation alone declares a type and binds nothing.
            (HirExpr::Name(_) | HirExpr::Attribute { .. }, None) => Ok(()),
            // The annotation of an attribute declares it for ty only.
            (HirExpr::Attribute { raw: attr, .. }, Some(value)) => {
                self.assign_attribute(attr, hir_body.expr(value).ast)
            }
            (HirExpr::Name(name), Some(value)) => {
                // Only the entry module, which no module imports, can skip
                // the module state of a constant.
                if self.module == 0
                    && self.returns.is_none()
                    && self.is_final_constant(name.id.as_str())
                {
                    self.bound.insert(name.id.to_string());
                    return Ok(());
                }
                let annotation = hir_body.expr(annotation).ast;
                if !analysis::is_final(&self.model, name) {
                    self.ty(annotation)?;
                }
                let (value, ty) = self.annotated(
                    &super::operands::Operand::Expr(hir_body.expr(value).ast),
                    &super::operands::Operand::Expr(annotation),
                )?;
                self.assign(name, value, ty)
            }
            _ => bail!(
                "{}: expected initialized local",
                self.location(range.start())
            ),
        }
    }
}

impl Emitter<'_, '_> {
    fn assignment(&mut self, assign: &StmtAssign) -> Result<()> {
        let [target] = assign.targets.as_slice() else {
            return self.chained_assignment(&assign.targets, &assign.value);
        };
        match target {
            Expr::Name(name)
                if let Expr::BinOp(sum) = assign.value.as_ref()
                    && HirOperator::from(sum.op) == HirOperator::Add
                    && matches!(sum.left.as_ref(), Expr::Name(left) if left.id == name.id)
                    && self.append(name, &sum.left, &sum.right)? => {}
            Expr::Name(name) => {
                let (value, ty) = self.expr(&assign.value)?;
                self.assign(name, value, ty)?;
            }
            Expr::Subscript(sub) => self.assign_item(
                super::operands::SubscriptSite(sub),
                &super::operands::Operand::Expr(&assign.value),
            )?,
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
                let iterable = temporaries.bind(
                    "p0",
                    self.starred(&super::operands::Operand::Expr(&starred.value))?,
                );
                Some(quote!(#iterable.starred()?))
            }
            _ if evaluated == 0 => {
                let args = super::operands::positional_args(args);
                Some(self.elements(&args)?)
            }
            _ => {
                let args = super::operands::positional_args(args);
                Some(temporaries.bind("p0", self.elements(&args)?))
            }
        })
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

    // Delete each element of a tuple or list target in turn, as Python does.
    fn delete(&mut self, target: &Expr) -> Result<()> {
        match target {
            Expr::Name(name) => self.unbind(name)?,
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for element in elts {
                    self.delete(element)?;
                }
            }
            Expr::Subscript(sub) => self.delete_item(super::operands::SubscriptSite(sub))?,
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
            Expr::Subscript(sub) => {
                let ty = match source {
                    Source::Typed(ty) => ty,
                    Source::Boxed => RustType::Value,
                };
                self.set_item(super::operands::SubscriptSite(sub), (value, ty))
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
                let Iterated { value: code, kind } =
                    self.iterated(&super::operands::Operand::Expr(value))?;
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
