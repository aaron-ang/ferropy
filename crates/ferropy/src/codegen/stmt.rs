use std::mem;

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};

use super::sequence::Sequence;
use super::{
    Emitter, Unsupported, classes, expr,
    iteration::{Iterated, Kind},
    operands::{self, ForLoopSite, Operand, StmtSite, SubscriptSite, WhileLoopSite},
    projection::Consumption,
};
use crate::analysis::ownership::Operations;
use crate::hir::span::{Span, Spanned};
use crate::hir::{
    body::{BlockId, ExprId, HirBody, HirElifElse, HirExpr, HirExprStmtKind, HirStmt, StmtId},
    builtins::Builtin,
    nodes::{
        AssertNode, AssignNode, AttrNode, AugAssignNode, CallNode, ClassDefNode, ExprNode, ForNode,
        FunctionDefNode, ImportStmtNode, NameNode, RaiseNode, StmtNode, SubscriptNode, TryNode,
        WhileNode, WithNode,
    },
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
        let stmt = StmtNode::from_ast(self.arena.stmt(node.ast));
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
                            || !self.partial_unit(StmtSite::from_node(stmt)) =>
                    {
                        return Err(error);
                    }
                    Err(_) if !gated => self.silenced.push(node.range),
                    _ => {}
                }
                (self.loop_depth, self.bound, self.poisoned) = (loop_depth, bound, poisoned);
            }
        }
        self.independent_rejections(StmtSite::from_node(stmt));
        // A def's defaults assign no names, and its body binds its own. A
        // rejected nested def or class leaves its name without storage.
        match &node.kind {
            HirStmt::ClassDef { name, .. } => {
                if self.returns.is_some() {
                    self.poison(name);
                } else {
                    self.bound.insert(name.clone());
                }
                return Ok(());
            }
            // A rejected decorated def also has no function, and its name is
            // read through storage that the rejected statement never created.
            HirStmt::FunctionDef { name, raw: def } => {
                let def_node = FunctionDefNode::from_ast(self.arena.function_def(*def));
                if self.returns.is_some() || self.resolve().is_decorated_def(def_node) {
                    self.poison(name);
                } else {
                    self.bound.insert(name.clone());
                }
                return Ok(());
            }
            _ => {}
        }
        for name in self.resolve().stored_names(stmt) {
            self.poison(name);
        }
        Ok(())
    }

    // Report whether ty or the strict gate rejected `stmt` outside the
    // statements nested in it, which are checked on their own.
    pub(super) fn gated(&self, stmt: StmtNode<'_>) -> bool {
        self.resolve()
            .stmt_is_gated(stmt, &self.shared.gated[self.module])
    }

    pub(super) fn condition<'e>(&mut self, expr: impl Into<ExprNode<'e>>) -> Result<TokenStream> {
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
        let test_expr = ExprNode::from_ast(self.arena.expr(test_node.ast));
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
                let clause_test =
                    ExprNode::from_ast(self.arena.expr(hir_body.expr(clause_test_id).ast));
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
    fn call_statement(&mut self, expr: ExprNode<'_>) -> Result<()> {
        let code = if let Some(call) = expr.as_call()
            && self.resolve().named_builtin(call.func()) == Some(Builtin::Print)
        {
            self.print(call)?
        } else if let Some(call) = expr.as_call()
            && let Some(driven) = self.drive(
                &Operand::from_node(call.func()),
                &operands::positional_arg_nodes(&call.args_vec()),
            )?
        {
            quote!(#driven;)
        } else if let Some(awaited) = expr.as_await() {
            let value = Operand::from_node(awaited);
            if self.resolve().is_never(expr) {
                let code = self.await_statement(&value, RustType::None)?;
                quote!(#code unreachable!();)
            } else {
                let ty = self.ty(&expr)?;
                self.await_statement(&value, ty)?
            }
        } else if self.resolve().is_never(expr) {
            let Some(call) = expr.as_call() else {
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

    pub(super) fn function_definition(&mut self, def: FunctionDefNode<'_>) -> Result<()> {
        self.check_markers(&def.decorators())?;
        // An overload signature defines nothing: the implementation after it does.
        if self.resolve().is_overload_def(def) {
            for default in def.non_variadic_defaults() {
                let checks = self.check_bound(default)?;
                self.push(checks);
            }
            return self.check_signature(def);
        }
        let key = if self.returns.is_none() {
            def.name().to_owned()
        } else {
            let key = self.nested.get(def.name());
            key.ok_or_else(|| anyhow!("{}: undeclared function", self.location(def.start())))?
                .clone()
        };
        if self.resolve().is_decorated_def(def) {
            let decs: Vec<_> = self
                .resolve()
                .running_decorators(def)
                .into_iter()
                .map(|d| (d.range(), Operand::from_node(d.expression())))
                .collect();
            let ty = self.ty(&def)?;
            let defaults = self.def_default_operands(def);
            return self.decorated_definition(
                def.name(),
                def.name_range(),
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
        let targets = self
            .resolve()
            .header_target_names(StmtNode::from_ast(self.arena.stmt(node.ast)));
        let outer = mem::replace(&mut self.rebinding, targets.into_iter().collect());
        let result = self.statement(hir_body, stmt_id);
        self.rebinding = outer;
        result?;
        // Python evaluates the annotation of a module's variable after it
        // assigns the value, and never evaluates that of a local variable.
        match &node.kind {
            HirStmt::AnnAssign { annotation, .. } if self.returns.is_none() => self
                .check_annotation(ExprNode::from_ast(
                    self.arena.expr(hir_body.expr(*annotation).ast),
                )),
            _ => Ok(()),
        }
    }

    fn type_name(
        &mut self,
        stmt: StmtNode<'_>,
        name: NameNode<'_>,
        value: Option<ExprNode<'_>>,
    ) -> Result<()> {
        if let Some(value) = value {
            let checks = self.check_bound(value)?;
            self.push(checks);
        } else if let Some((func, args)) = stmt.assign_call_args() {
            // The call that makes a type variable evaluates its arguments.
            let mut checks = self.check_bound(func)?;
            for argument in args {
                checks.extend(self.check_bound(argument)?);
            }
            self.push(checks);
        }
        self.bind_type(name.id());
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn statement(&mut self, hir_body: &HirBody, stmt_id: StmtId) -> Result<()> {
        let node = hir_body.stmt(stmt_id);
        match &node.kind {
            // A type variable or alias has no runtime value, so its name only records that
            // the declaration ran.
            HirStmt::TypeAlias { name, value } => self.type_name(
                StmtNode::from_ast(self.arena.stmt(node.ast)),
                NameNode::from_ast(self.arena.name(*name)),
                value.map(|id| ExprNode::from_ast(self.arena.expr(hir_body.expr(id).ast))),
            ),
            HirStmt::Assign { raw, .. } => {
                self.assignment(AssignNode::from_ast(self.arena.assign(*raw)))
            }
            HirStmt::Delete { targets } => {
                for &target in targets {
                    self.delete(ExprNode::from_ast(
                        self.arena.expr(hir_body.expr(target).ast),
                    ))?;
                }
                Ok(())
            }
            HirStmt::AugAssign {
                target,
                op,
                value,
                raw: assign,
            } => self.aug_assign(
                hir_body,
                node.range,
                *target,
                *op,
                *value,
                AugAssignNode::from_ast(self.arena.aug_assign(*assign)),
            ),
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
            HirStmt::FunctionDef { raw: def, .. } => {
                self.function_definition(FunctionDefNode::from_ast(self.arena.function_def(*def)))
            }
            HirStmt::ClassDef { raw: class, .. } => {
                self.class_definition(ClassDefNode::from_ast(self.arena.class_def(*class)))
            }
            HirStmt::Import { raw } => self.import(ImportStmtNode::from_ast(self.arena.stmt(*raw))),
            HirStmt::For {
                body,
                orelse,
                raw: stmt,
                ..
            } => self.for_loop(
                hir_body,
                stmt_id,
                ForLoopSite(ForNode::from_ast(self.arena.r#for(*stmt))),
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
                WhileLoopSite(WhileNode::from_ast(self.arena.r#while(*stmt))),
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
            HirStmt::Raise { raw, .. } => self.raise(RaiseNode::from_ast(self.arena.raise(*raw))),
            HirStmt::Assert { raw, .. } => {
                self.assert(AssertNode::from_ast(self.arena.assert(*raw)))
            }
            HirStmt::Try {
                body,
                handlers,
                orelse,
                finalbody,
                raw,
                ..
            } => self.try_statement(
                hir_body,
                TryNode::from_ast(self.arena.r#try(*raw)),
                *body,
                handlers,
                *orelse,
                *finalbody,
            ),
            HirStmt::With { body, raw, .. } => {
                self.with_statement(hir_body, WithNode::from_ast(self.arena.with(*raw)), *body)
            }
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
        range: Span,
        target: ExprId,
        op: HirOperator,
        value: ExprId,
        assign: AugAssignNode<'_>,
    ) -> Result<()> {
        match &hir_body.expr(target).kind {
            HirExpr::Name { raw: name, .. }
                if op == HirOperator::Add
                    && self.append(
                        NameNode::from_ast(self.arena.name(*name)),
                        ExprNode::from_ast(self.arena.expr(hir_body.expr(target).ast)),
                        ExprNode::from_ast(self.arena.expr(hir_body.expr(value).ast)),
                    )? =>
            {
                Ok(())
            }
            HirExpr::Name { raw: name, .. } => {
                let left = self.expr_id(hir_body, target)?;
                let (value, ty) = self.augmented(
                    op,
                    &Operand::from_node(assign.target()),
                    &Operand::from_node(assign.value()),
                    left,
                )?;
                self.assign(NameNode::from_ast(self.arena.name(*name)), value, ty)
            }
            HirExpr::Subscript { raw: sub, .. } => self.augment_item(
                op,
                &Operand::from_node(assign.target()),
                &Operand::from_node(assign.value()),
                SubscriptSite::from_node(SubscriptNode::from_ast(self.arena.subscript(*sub))),
            ),
            HirExpr::Attribute { raw: attr, .. } => {
                self.augment_attribute(assign, AttrNode::from_ast(self.arena.attr(*attr)))
            }
            _ => bail!(
                "{}: unsupported assignment target",
                self.location(range.start())
            ),
        }
    }

    fn return_stmt(
        &mut self,
        hir_body: &HirBody,
        range: Span,
        value: Option<ExprId>,
    ) -> Result<()> {
        let value = match (value, self.returns) {
            (Some(expr_id), Some(ty)) => self.return_value(
                ExprNode::from_ast(self.arena.expr(hir_body.expr(expr_id).ast)),
                ty,
            )?,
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
        range: Span,
        kind: &HirExprStmtKind,
        value: ExprId,
    ) -> Result<()> {
        match kind {
            // CPython keeps a docstring in `__doc__`, which reads reject, and
            // discards any other string literal or `...` statement.
            HirExprStmtKind::Inert => Ok(()),
            HirExprStmtKind::CallOrAwait => self.call_statement(ExprNode::from_ast(
                self.arena.expr(hir_body.expr(value).ast),
            )),
            HirExprStmtKind::Named { target, value } => {
                let (value, ty) = self.expr_id(hir_body, *value)?;
                self.assign_target(
                    ExprNode::from_ast(self.arena.expr(hir_body.expr(*target).ast)),
                    value,
                    Source::Typed(ty),
                )
            }
            HirExprStmtKind::Yield(item) => self.yield_item(
                self.arena
                    .r#yield(*item)
                    .value
                    .as_deref()
                    .map(|v| Operand::from_node(ExprNode::from_ast(v)))
                    .as_ref(),
            ),
            HirExprStmtKind::YieldFrom(delegation) => self.yield_from(&Operand::from_node(
                ExprNode::from_ast(&self.arena.yield_from(*delegation).value),
            )),
            HirExprStmtKind::Other => {
                bail!("{}: unsupported statement", self.location(range.start()))
            }
        }
    }

    fn ann_assign(
        &mut self,
        hir_body: &HirBody,
        range: Span,
        target: ExprId,
        annotation: ExprId,
        value: Option<ExprId>,
    ) -> Result<()> {
        match (&hir_body.expr(target).kind, value) {
            // An annotation alone declares a type and binds nothing.
            (HirExpr::Name { .. } | HirExpr::Attribute { .. }, None) => Ok(()),
            // The annotation of an attribute declares it for ty only.
            (HirExpr::Attribute { raw: attr, .. }, Some(value)) => self.assign_attribute(
                AttrNode::from_ast(self.arena.attr(*attr)),
                ExprNode::from_ast(self.arena.expr(hir_body.expr(value).ast)),
            ),
            (HirExpr::Name { raw: name, .. }, Some(value)) => {
                let name = NameNode::from_ast(self.arena.name(*name));
                // Only the entry module, which no module imports, can skip
                // the module state of a constant.
                if self.module == 0 && self.returns.is_none() && self.is_final_constant(name.id()) {
                    self.bound.insert(name.id().to_owned());
                    return Ok(());
                }
                let annotation = ExprNode::from_ast(self.arena.expr(hir_body.expr(annotation).ast));
                if !self.resolve().is_final(name) {
                    self.ty(&annotation)?;
                }
                let (value, ty) = self.annotated(
                    &Operand::from_node(ExprNode::from_ast(
                        self.arena.expr(hir_body.expr(value).ast),
                    )),
                    &Operand::from_node(annotation),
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
    fn assignment(&mut self, assign: AssignNode<'_>) -> Result<()> {
        let targets = assign.targets();
        let value = assign.value();
        let [target] = targets.as_slice() else {
            return self.chained_assignment(&targets, value);
        };
        let target = *target;
        if let Some(name) = target.as_name() {
            if let Some((left, HirOperator::Add, right)) = value.binop_with_op()
                && left.as_name().is_some_and(|l| l.id() == name.id())
                && self.append(name, left, right)?
            {
                return Ok(());
            }
            let (code, ty) = self.expr(value)?;
            self.assign(name, code, ty)?;
        } else if let Some(sub) = target.as_subscript() {
            self.assign_item(SubscriptSite::from_node(sub), &Operand::from_node(value))?;
        } else if let Some(attr) = target.as_attr() {
            self.assign_attribute(attr, value)?;
        } else if let Some(elts) = target.collection_elts() {
            self.unpack_assignment(&elts, value)?;
        } else {
            bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            );
        }
        Ok(())
    }

    // Python evaluates the value once, then assigns each target from left to
    // right.
    fn chained_assignment(&mut self, targets: &[ExprNode<'_>], value: ExprNode<'_>) -> Result<()> {
        let (code, ty) = self.expr(value)?;
        let mut sequence = Sequence::default();
        let held = sequence.bind("value", code);
        let block = self.capture(|scope| {
            for (index, &target) in targets.iter().enumerate() {
                let value = if ty.is_copy() || index + 1 == targets.len() {
                    held.clone()
                } else {
                    quote!(#held.clone())
                };
                if let Some(elts) = target.collection_elts() {
                    let value = expr::boxed((value, ty));
                    scope.unpack(&elts, &value)?;
                } else {
                    scope.assign_target(target, value, Source::Typed(ty))?;
                }
            }
            Ok(())
        })?;
        self.push(sequence.block(block));
        Ok(())
    }

    // Python evaluates the value before the object.
    fn assign_attribute(&mut self, attr: AttrNode<'_>, value: ExprNode<'_>) -> Result<()> {
        let (code, ty) = self.expr(value)?;
        if value.is_literal() {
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
    pub(super) fn print(&mut self, call: CallNode<'_>) -> Result<TokenStream> {
        let args = call.args_vec();
        let mut separator = Piece::Text(" ".to_owned());
        let mut end = Piece::Text("\n".to_owned());
        let keywords: Vec<_> = call
            .keywords()
            .map(|keyword| (keyword.arg(), keyword.value()))
            .collect();
        let evaluated = keywords
            .iter()
            .filter(|(_, value)| {
                !value.is_string_literal()
                    && !value.is_none_literal()
                    && value.as_boolean_literal().is_none()
            })
            .count();
        let mut flush = Flush::Never;
        let mut temporaries = Sequence::default();
        let mut printables = Vec::new();
        let spread = self.print_spread(&args, evaluated, &mut temporaries)?;
        let starred = spread.is_some();
        let mut formats = false;
        for (i, &arg) in args.iter().enumerate().filter(|_| !starred) {
            let (value, ty) = if args.len() + evaluated > 1 && !self.stable(arg) {
                let (code, ty) = self.observed(arg)?;
                (temporaries.bind(&format!("p{i}"), code), ty)
            } else if arg.as_name().is_none() || matches!(self.ty(&arg)?, RustType::Optional(_)) {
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
        args: &[ExprNode<'_>],
        evaluated: usize,
        temporaries: &mut Sequence,
    ) -> Result<Option<TokenStream>> {
        Ok(if !args.iter().copied().any(ExprNode::is_starred) {
            None
        } else if let [only] = args
            && let Some(starred) = only.as_starred()
            && evaluated > 0
        {
            let iterable =
                temporaries.bind("p0", self.starred(&Operand::from_node(starred.value()))?);
            Some(quote!(#iterable.starred()?))
        } else if evaluated == 0 {
            let args = operands::positional_arg_nodes(args);
            Some(self.elements(&args)?)
        } else {
            let args = operands::positional_arg_nodes(args);
            Some(temporaries.bind("p0", self.elements(&args)?))
        })
    }

    fn print_flush(&mut self, value: ExprNode<'_>, temporaries: &mut Sequence) -> Result<Flush> {
        Ok(match value.as_boolean_literal() {
            Some(true) => Flush::Always,
            Some(false) => Flush::Never,
            None => {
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
        value: ExprNode<'_>,
        unused: bool,
        temporaries: &mut Sequence,
    ) -> Result<Option<Piece>> {
        let default = if name == "sep" { " " } else { "\n" };
        if let Some(text) = value.as_string_literal() {
            return Ok(Some(Piece::Text(text.to_owned())));
        }
        if value.is_none_literal() {
            return Ok(Some(Piece::Text(default.to_owned())));
        }
        if unused {
            let (code, _) = self.expr(value)?;
            let code = ungroup(code);
            temporaries.run(quote!(let _ = #code;));
            return Ok(None);
        }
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
        Ok(Some(Piece::Value(temporaries.bind(name, code))))
    }

    // Report whether evaluating `expr` neither raises nor changes its value
    // when other arguments of the same call run. Calls cannot rebind a
    // function's locals, and `__name__` and literals are fixed.
    pub(super) fn stable<'e>(&self, expr: impl Into<ExprNode<'e>>) -> bool {
        let expr = expr.into();
        if let Some(name) = expr.as_name() {
            self.stored(name).is_some() || self.resolve().is_implicit_name(name)
        } else {
            expr.is_literal()
        }
    }

    // Delete each element of a tuple or list target in turn, as Python does.
    fn delete(&mut self, target: ExprNode<'_>) -> Result<()> {
        if let Some(name) = target.as_name() {
            self.unbind(name)?;
        } else if let Some(elts) = target.collection_elts() {
            for element in elts {
                self.delete(element)?;
            }
        } else if let Some(sub) = target.as_subscript() {
            self.delete_item(SubscriptSite::from_node(sub))?;
        } else if let Some(attr) = target.as_attr() {
            self.delete_attribute(attr)?;
        } else {
            bail!(
                "{}: unsupported deletion target",
                self.location(target.start())
            );
        }
        Ok(())
    }

    pub(super) fn assign_target<'e>(
        &mut self,
        target: impl Into<ExprNode<'e>>,
        value: TokenStream,
        source: Source,
    ) -> Result<()> {
        let target = target.into();
        if let Some(name) = target.as_name() {
            let (value, ty) = match source {
                Source::Typed(ty) => (value, ty),
                Source::Boxed => expr::unbox(value, self.ty(&target)?)?,
            };
            self.assign(name, value, ty)
        } else if let Some(sub) = target.as_subscript() {
            let ty = match source {
                Source::Typed(ty) => ty,
                Source::Boxed => RustType::Value,
            };
            self.set_item(SubscriptSite::from_node(sub), (value, ty))
        } else if let Some(attr) = target.as_attr() {
            self.set_attribute(attr, value, source)
        } else {
            bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            )
        }
    }

    // Unpack a boxed iterable into targets, left to right.
    pub(super) fn unpack(&mut self, targets: &[ExprNode<'_>], value: &TokenStream) -> Result<()> {
        self.unpack_nested(targets, value, 0)
    }

    // Each nesting level names its elements apart, so a nested target
    // cannot shadow an element that a later target still reads.
    fn unpack_nested(
        &mut self,
        targets: &[ExprNode<'_>],
        value: &TokenStream,
        depth: usize,
    ) -> Result<()> {
        let names = (0..targets.len())
            .map(|i| match depth {
                0 => format_ident!("t{i}"),
                _ => format_ident!("t{depth}_{i}"),
            })
            .collect::<Vec<_>>();
        if let Some(star) = targets.iter().copied().position(ExprNode::is_starred) {
            let (before, rest, after) = (&names[..star], &names[star], &names[star + 1..]);
            let values = Operations::owned(quote!(#value.unpack_starred()?));
            self.push(quote!(let ([#(#before),*], #rest, [#(#after),*]) = #values;));
        } else {
            let values = Operations::owned(quote!(#value.unpack()?));
            self.push(quote!(let [#(#names),*] = #values;));
        }
        for (&target, name) in targets.iter().zip(names) {
            if let Some(starred) = target.as_starred() {
                let inner = starred.value();
                if let Some(elts) = inner.collection_elts() {
                    self.unpack_nested(&elts, &quote!(Value::from(#name)), depth + 1)?;
                } else {
                    self.assign_target(inner, quote!(#name), Source::Typed(RustType::List))?;
                }
            } else if let Some(elts) = target.collection_elts() {
                self.unpack_nested(&elts, &quote!(#name), depth + 1)?;
            } else {
                self.assign_target(target, quote!(#name), Source::Boxed)?;
            }
        }
        Ok(())
    }

    // Python builds the whole right side before it assigns any target.
    fn unpack_assignment(&mut self, targets: &[ExprNode<'_>], value: ExprNode<'_>) -> Result<()> {
        let block = self.capture(|scope| scope.unpack_values(targets, value))?;
        self.push(quote!({ #block }));
        Ok(())
    }

    fn unpack_values(&mut self, targets: &[ExprNode<'_>], value: ExprNode<'_>) -> Result<()> {
        if let Some(elts) = value.tuple_elts()
            && elts.len() == targets.len()
            && !elts
                .iter()
                .chain(targets)
                .copied()
                .any(ExprNode::is_starred)
        {
            let mut sources = Vec::new();
            for (i, element) in elts.into_iter().enumerate() {
                let (code, ty) = self.expr(element)?;
                let (name, code) = (format_ident!("t{i}"), ungroup(code));
                self.push(quote!(let #name = #code;));
                sources.push((name, ty));
            }
            for (&target, (name, ty)) in targets.iter().zip(sources) {
                if let Some(elts) = target.collection_elts() {
                    self.unpack_nested(&elts, &expr::boxed((quote!(#name), ty)), 1)?;
                } else {
                    self.assign_target(target, quote!(#name), Source::Typed(ty))?;
                }
            }
        } else {
            let Iterated { value: code, kind } = self.iterated(&Operand::from_node(value))?;
            let code = match kind {
                Kind::Typed(RustType::Tuple | RustType::Value | RustType::Union(_), _) => code,
                Kind::Typed(ty, _) if !matches!(ty, RustType::Generator | RustType::Iterable) => {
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
                    let limit = if targets.iter().copied().any(ExprNode::is_starred) {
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

// Generated binary, comparison and unary expressions have an outer grouping
// pair, which a statement or argument does not need.
pub(super) fn ungroup(value: TokenStream) -> TokenStream {
    Operations::ungroup(value)
}
