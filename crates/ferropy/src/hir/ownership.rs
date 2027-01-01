//! HIR-level ownership CFG lowering and liveness analysis over [`HirBody`].
//!
//! Lowers [`HirBody`] directly into [`analysis::ownership::Body`] without
//! re-parsing emitted Rust with `syn`, records per-block and per-statement
//! event spans in `la_arena::ArenaMap`, and computes last-use (`can_move`)
//! facts that can be cross-checked directly against `polonius-engine`.

use std::{
    collections::{HashMap, HashSet},
    mem,
    ops::Range,
};

use la_arena::ArenaMap;
use ruff_python_ast::{
    BoolOp, Expr, FStringPartRef, InterpolatedStringElement, Pattern,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};

use super::body::{BlockId, ExprId, HirBody, HirExprStmtKind, HirStmt, StmtId};
use crate::analysis::ownership::{Access, Action, Body, Event, UNKNOWN_OBJECT};

/// Event span recorded for a [`HirBlock`](super::body::HirBlock) in the
/// lowered ownership CFG.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BlockLiveness {
    pub(crate) events: Range<usize>,
}

/// Event span recorded for a [`HirStmtNode`](super::body::HirStmtNode) in the
/// lowered ownership CFG.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StmtLiveness {
    pub(crate) events: Range<usize>,
}

/// Ownership CFG and liveness results computed directly from a [`HirBody`].
pub(crate) struct HirOwnership<'a> {
    cfg: Body,
    blocks: ArenaMap<BlockId<'a>, BlockLiveness>,
    stmts: ArenaMap<StmtId<'a>, StmtLiveness>,
    moves: HashSet<TextRange>,
}

impl<'a> HirOwnership<'a> {
    /// Lower `body` with parameter names `parameters` into an ownership CFG
    /// and compute last-use liveness facts.
    pub(crate) fn analyze(body: &HirBody<'a>, parameters: &[&str]) -> Self {
        let mut lower = Lower {
            hir: body,
            cfg: Body::default(),
            blocks: ArenaMap::default(),
            stmts: ArenaMap::default(),
            bindings: HashMap::new(),
            cursor: Vec::new(),
            loops: Vec::new(),
            handlers: Vec::new(),
        };
        lower.event(TextRange::default(), Action::Nop);
        for &parameter in parameters {
            let binding = lower.binding(parameter);
            lower.cfg.parameters.push(binding);
            lower.cfg.objects.push((binding, UNKNOWN_OBJECT));
        }
        lower.block(body.entry());
        lower.event(TextRange::default(), Action::Nop);

        let moves = compute_moves(&lower.cfg);
        Self {
            cfg: lower.cfg,
            blocks: lower.blocks,
            stmts: lower.stmts,
            moves,
        }
    }

    pub(crate) fn cfg(&self) -> &Body {
        &self.cfg
    }

    pub(crate) fn can_move(&self, range: TextRange) -> bool {
        self.moves.contains(&range)
    }

    pub(crate) fn block(&self, id: BlockId<'a>) -> Option<&BlockLiveness> {
        self.blocks.get(id)
    }

    pub(crate) fn stmt(&self, id: StmtId<'a>) -> Option<&StmtLiveness> {
        self.stmts.get(id)
    }
}

fn compute_moves(cfg: &Body) -> HashSet<TextRange> {
    let Some(read_later) = cfg.read_later() else {
        return HashSet::new();
    };
    let mut moves = HashMap::new();
    for (event, read_later) in cfg.events.iter().zip(read_later) {
        if let Action::Use { movable: true, .. } = event.action {
            *moves.entry(event.range).or_insert(true) &= !read_later;
        }
    }
    moves
        .into_iter()
        .filter_map(|(range, last)| last.then_some(range))
        .collect()
}

struct LoopFrame {
    header: usize,
    breaks: Vec<usize>,
}

struct HandlerFrame {
    entries: Vec<usize>,
}

struct Lower<'b, 'a> {
    hir: &'b HirBody<'a>,
    cfg: Body,
    blocks: ArenaMap<BlockId<'a>, BlockLiveness>,
    stmts: ArenaMap<StmtId<'a>, StmtLiveness>,
    bindings: HashMap<String, usize>,
    cursor: Vec<usize>,
    loops: Vec<LoopFrame>,
    handlers: Vec<HandlerFrame>,
}

impl<'a> Lower<'_, 'a> {
    fn event(&mut self, range: TextRange, action: Action) -> usize {
        let index = self.cfg.events.len();
        self.cfg.events.push(Event { range, action });
        self.cfg
            .edges
            .extend(self.cursor.drain(..).map(|from| (from, index)));
        self.cursor.push(index);
        if let Some(frame) = self.handlers.last_mut() {
            frame.entries.push(index);
        }
        index
    }

    fn nop(&mut self) -> usize {
        self.event(TextRange::default(), Action::Nop)
    }

    fn binding(&mut self, name: &str) -> usize {
        if let Some(&binding) = self.bindings.get(name) {
            return binding;
        }
        let binding = self.cfg.bindings;
        self.cfg.bindings += 1;
        self.bindings.insert(name.to_owned(), binding);
        binding
    }

    fn define(&mut self, name: &str, alias_of: Option<&str>) {
        let binding = self.binding(name);
        let source = alias_of.and_then(|source| self.bindings.get(source).copied());
        let event = self.event(TextRange::default(), Action::Define { binding });
        if let Some(source) = source {
            self.cfg.aliases.push((binding, source));
        } else {
            self.cfg.objects.push((binding, event + 1));
        }
    }

    fn use_name(&mut self, name: &str, range: TextRange, movable: bool) {
        if let Some(&binding) = self.bindings.get(name) {
            self.event(
                range,
                Action::Use {
                    binding,
                    access: (!movable).then_some(Access::Shared),
                    movable,
                },
            );
        }
    }

    fn block(&mut self, id: BlockId<'a>) {
        let start = self.cfg.events.len();
        let stmts = self.hir.block(id).stmts.clone();
        for stmt_id in stmts {
            self.stmt(stmt_id);
        }
        let end = self.cfg.events.len();
        self.blocks.insert(id, BlockLiveness { events: start..end });
    }

    fn stmt(&mut self, stmt_id: StmtId<'a>) {
        let start = self.cfg.events.len();
        self.lower_stmt_kind(stmt_id);
        let end = self.cfg.events.len();
        self.stmts
            .insert(stmt_id, StmtLiveness { events: start..end });
    }

    fn lower_assign(&mut self, targets: &[ExprId<'a>], value: ExprId<'a>) {
        let value_ast = self.hir.expr(value).ast;
        self.expr(value_ast);
        let alias_of = match value_ast {
            Expr::Name(name) => Some(name.id.as_str()),
            _ => None,
        };
        let target_asts: Vec<_> = targets.iter().map(|&id| self.hir.expr(id).ast).collect();
        for target in target_asts {
            self.assign_target(target, alias_of);
        }
    }

    fn lower_stmt_kind(&mut self, stmt_id: StmtId<'a>) {
        match &self.hir.stmt(stmt_id).kind {
            HirStmt::Assign { targets, value, .. } => {
                let targets = targets.clone();
                self.lower_assign(&targets, *value);
            }
            HirStmt::AnnAssign { target, value, .. } => {
                if let Some(value) = value {
                    self.lower_assign(&[*target], *value);
                }
            }
            HirStmt::AugAssign { target, value, .. } => {
                let target_ast = self.hir.expr(*target).ast;
                let value_ast = self.hir.expr(*value).ast;
                self.expr(target_ast);
                self.expr(value_ast);
                self.assign_target(target_ast, None);
            }
            HirStmt::Delete { targets } => {
                let target_asts: Vec<_> = targets.iter().map(|&id| self.hir.expr(id).ast).collect();
                for target in target_asts {
                    if !matches!(target, Expr::Name(_)) {
                        self.expr(target);
                    }
                }
            }
            HirStmt::If { .. }
            | HirStmt::While { .. }
            | HirStmt::For { .. }
            | HirStmt::Try { .. }
            | HirStmt::With { .. }
            | HirStmt::Match { .. } => self.lower_control_stmt(stmt_id),
            HirStmt::Return { value } => {
                if let Some(value) = value {
                    self.expr(self.hir.expr(*value).ast);
                }
                self.cursor.clear();
            }
            HirStmt::Raise { exc, cause, .. } => {
                if let Some(exc) = exc {
                    self.expr(self.hir.expr(*exc).ast);
                }
                if let Some(cause) = cause {
                    self.expr(self.hir.expr(*cause).ast);
                }
                self.cursor.clear();
            }
            HirStmt::Assert { test, msg, .. } => {
                self.expr(self.hir.expr(*test).ast);
                if let Some(msg) = msg {
                    let before = self.cursor.clone();
                    self.expr(self.hir.expr(*msg).ast);
                    self.cursor = before;
                }
            }
            HirStmt::Break => {
                if let Some(frame) = self.loops.last_mut() {
                    frame.breaks.append(&mut self.cursor);
                } else {
                    self.cursor.clear();
                }
            }
            HirStmt::Continue => {
                if let Some(frame) = self.loops.last() {
                    let header = frame.header;
                    self.cfg
                        .edges
                        .extend(self.cursor.drain(..).map(|from| (from, header)));
                } else {
                    self.cursor.clear();
                }
            }
            HirStmt::Expr { kind, value } => match kind {
                HirExprStmtKind::Inert => {}
                HirExprStmtKind::Named { target, value } => {
                    self.expr(self.hir.expr(*value).ast);
                    self.assign_target(self.hir.expr(*target).ast, None);
                }
                _ => self.expr(self.hir.expr(*value).ast),
            },
            HirStmt::FunctionDef { raw } => self.define(raw.name.as_str(), None),
            HirStmt::ClassDef { raw } => self.define(raw.name.as_str(), None),
            HirStmt::Pass
            | HirStmt::Global
            | HirStmt::Nonlocal
            | HirStmt::Import { .. }
            | HirStmt::TypeAlias { .. }
            | HirStmt::Unsupported => {}
        }
    }

    fn lower_control_stmt(&mut self, stmt_id: StmtId<'a>) {
        match &self.hir.stmt(stmt_id).kind {
            HirStmt::If {
                test,
                body,
                elif_else,
                ..
            } => {
                let test = self.hir.expr(*test).ast;
                let body = *body;
                let branches: Vec<_> = elif_else
                    .iter()
                    .map(|b| (b.test.map(|id| self.hir.expr(id).ast), b.body))
                    .collect();
                self.lower_if(test, body, &branches);
            }
            HirStmt::While {
                test, body, orelse, ..
            } => {
                let test = self.hir.expr(*test).ast;
                self.lower_while(test, *body, *orelse);
            }
            HirStmt::For {
                target,
                iter,
                body,
                orelse,
                ..
            } => {
                let target = self.hir.expr(*target).ast;
                let iter = self.hir.expr(*iter).ast;
                self.lower_for(target, iter, *body, *orelse);
            }
            HirStmt::Try {
                body,
                handlers,
                orelse,
                finalbody,
                ..
            } => {
                let handler_info: Vec<_> =
                    handlers.iter().map(|h| (h.name.clone(), h.body)).collect();
                self.lower_try(*body, &handler_info, *orelse, *finalbody);
            }
            HirStmt::With { items, body, .. } => {
                let item_exprs: Vec<_> = items
                    .iter()
                    .map(|item| {
                        (
                            self.hir.expr(item.context_expr).ast,
                            item.optional_vars.map(|id| self.hir.expr(id).ast),
                        )
                    })
                    .collect();
                let body = *body;
                for (ctx, target) in item_exprs {
                    self.expr(ctx);
                    if let Some(target) = target {
                        self.assign_target(target, None);
                    }
                }
                self.block(body);
            }
            HirStmt::Match { subject, cases, .. } => {
                let subject = self.hir.expr(*subject).ast;
                let case_info: Vec<_> = cases
                    .iter()
                    .map(|c| (c.pattern, c.guard.map(|id| self.hir.expr(id).ast), c.body))
                    .collect();
                self.lower_match(subject, &case_info);
            }
            _ => unreachable!("only control-flow statements dispatch here"),
        }
    }

    fn lower_if(
        &mut self,
        test: &'a Expr,
        body: BlockId<'a>,
        branches: &[(Option<&'a Expr>, BlockId<'a>)],
    ) {
        self.expr(test);
        let mut fallthrough = self.cursor.clone();
        self.block(body);
        let mut exits = mem::take(&mut self.cursor);
        let mut has_else = false;

        for &(branch_test, branch_body) in branches {
            self.cursor = mem::take(&mut fallthrough);
            if let Some(branch_test) = branch_test {
                self.expr(branch_test);
                fallthrough.clone_from(&self.cursor);
            } else {
                has_else = true;
            }
            self.block(branch_body);
            exits.append(&mut self.cursor);
        }

        if !has_else {
            exits.extend(fallthrough);
        }
        self.cursor = exits;
        self.nop();
    }

    fn lower_while(&mut self, test: &'a Expr, body: BlockId<'a>, orelse: BlockId<'a>) {
        let header = self.nop();
        self.expr(test);
        let loop_exit = self.cursor.clone();
        self.loops.push(LoopFrame {
            header,
            breaks: Vec::new(),
        });
        self.block(body);
        self.cfg
            .edges
            .extend(self.cursor.drain(..).map(|from| (from, header)));
        let breaks = self.loops.pop().map_or_else(Vec::new, |frame| frame.breaks);

        self.cursor = loop_exit;
        self.block(orelse);
        self.cursor.extend(breaks);
        self.nop();
    }

    fn lower_for(
        &mut self,
        target: &'a Expr,
        iter: &'a Expr,
        body: BlockId<'a>,
        orelse: BlockId<'a>,
    ) {
        self.expr(iter);
        let header = self.nop();
        self.loops.push(LoopFrame {
            header,
            breaks: Vec::new(),
        });
        self.assign_target(target, None);
        self.block(body);
        self.cfg
            .edges
            .extend(self.cursor.drain(..).map(|from| (from, header)));
        let breaks = self.loops.pop().map_or_else(Vec::new, |frame| frame.breaks);

        self.cursor = vec![header];
        self.block(orelse);
        self.cursor.extend(breaks);
        self.nop();
    }

    fn lower_try(
        &mut self,
        body: BlockId<'a>,
        handlers: &[(Option<String>, BlockId<'a>)],
        orelse: BlockId<'a>,
        finalbody: BlockId<'a>,
    ) {
        let before = self.cursor.clone();
        self.handlers.push(HandlerFrame { entries: before });
        self.block(body);
        let try_entries = self
            .handlers
            .pop()
            .map_or_else(Vec::new, |frame| frame.entries);

        self.block(orelse);
        let mut exits = mem::take(&mut self.cursor);

        for (name, handler_body) in handlers {
            self.cursor.clone_from(&try_entries);
            self.nop();
            if let Some(name) = name {
                self.define(name, None);
            }
            self.block(*handler_body);
            exits.append(&mut self.cursor);
        }

        self.cursor = exits;
        self.nop();
        self.block(finalbody);
    }

    fn lower_match(
        &mut self,
        subject: &'a Expr,
        cases: &[(&'a Pattern, Option<&'a Expr>, BlockId<'a>)],
    ) {
        self.expr(subject);
        let mut fallthrough = mem::take(&mut self.cursor);
        let mut exits = Vec::new();
        for &(pattern, guard, body) in cases {
            self.cursor = mem::take(&mut fallthrough);
            self.bind_pattern(pattern);
            if let Some(guard) = guard {
                self.expr(guard);
            }
            fallthrough.clone_from(&self.cursor);
            self.block(body);
            exits.append(&mut self.cursor);
        }
        exits.extend(fallthrough);
        self.cursor = exits;
        self.nop();
    }

    fn bind_pattern(&mut self, pattern: &Pattern) {
        struct Collector<'p>(Vec<&'p str>);

        impl<'p> Visitor<'p> for Collector<'p> {
            fn visit_pattern(&mut self, pattern: &'p Pattern) {
                visitor::walk_pattern(self, pattern);
                match pattern {
                    Pattern::MatchAs(pat) => {
                        if let Some(name) = &pat.name {
                            self.0.push(name.as_str());
                        }
                    }
                    Pattern::MatchStar(pat) => {
                        if let Some(name) = &pat.name {
                            self.0.push(name.as_str());
                        }
                    }
                    Pattern::MatchMapping(pat) => {
                        if let Some(rest) = pat.rest() {
                            self.0.push(rest.as_str());
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut collector = Collector(Vec::new());
        collector.visit_pattern(pattern);
        for name in collector.0 {
            self.define(name, None);
        }
    }

    fn assign_target(&mut self, target: &Expr, alias_of: Option<&str>) {
        match target {
            Expr::Name(name) => self.define(name.id.as_str(), alias_of),
            Expr::Tuple(tuple) => {
                for elt in &tuple.elts {
                    self.assign_target(elt, None);
                }
            }
            Expr::List(list) => {
                for elt in &list.elts {
                    self.assign_target(elt, None);
                }
            }
            Expr::Starred(starred) => self.assign_target(&starred.value, None),
            Expr::Attribute(attr) => self.expr(&attr.value),
            Expr::Subscript(sub) => {
                self.expr(&sub.value);
                self.expr(&sub.slice);
            }
            _ => {}
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Name(name) => self.use_name(name.id.as_str(), name.range(), true),
            Expr::Named(named) => {
                self.expr(&named.value);
                self.assign_target(&named.target, None);
            }
            Expr::BoolOp(bool_op) => {
                let mut iter = bool_op.values.iter();
                if let Some(first) = iter.next() {
                    self.expr(first);
                    let mut skipped = Vec::new();
                    for operand in iter {
                        if matches!(bool_op.op, BoolOp::And | BoolOp::Or) {
                            skipped.extend(self.cursor.iter().copied());
                        }
                        self.expr(operand);
                    }
                    self.cursor.extend(skipped);
                    self.nop();
                }
            }
            Expr::If(branch) => {
                self.expr(&branch.test);
                let before = self.cursor.clone();
                self.expr(&branch.body);
                let yes = mem::replace(&mut self.cursor, before);
                self.expr(&branch.orelse);
                self.cursor.extend(yes);
                self.nop();
            }
            Expr::BinOp(op) => {
                self.expr(&op.left);
                self.expr(&op.right);
            }
            Expr::UnaryOp(op) => self.expr(&op.operand),
            Expr::Compare(cmp) => {
                for operand in &cmp.operands {
                    self.expr(operand);
                }
            }
            Expr::Call(call) => {
                self.expr(&call.func);
                for arg in &call.arguments.args {
                    self.expr(arg);
                }
                for kw in &call.arguments.keywords {
                    self.expr(&kw.value);
                }
                self.event(TextRange::default(), Action::Effect);
            }
            Expr::Attribute(attr) => self.expr(&attr.value),
            Expr::Subscript(sub) => {
                self.expr(&sub.value);
                self.expr(&sub.slice);
            }
            Expr::Slice(slice) => {
                if let Some(lower) = &slice.lower {
                    self.expr(lower);
                }
                if let Some(upper) = &slice.upper {
                    self.expr(upper);
                }
                if let Some(step) = &slice.step {
                    self.expr(step);
                }
            }
            Expr::Tuple(tuple) => self.exprs(&tuple.elts),
            Expr::List(list) => self.exprs(&list.elts),
            Expr::Set(set) => self.exprs(&set.elts),
            Expr::Dict(dict) => {
                for item in &dict.items {
                    if let Some(key) = &item.key {
                        self.expr(key);
                    }
                    self.expr(&item.value);
                }
            }
            Expr::Starred(starred) => self.expr(&starred.value),
            Expr::Await(awaited) => self.expr(&awaited.value),
            Expr::Yield(yielded) => {
                if let Some(value) = &yielded.value {
                    self.expr(value);
                }
            }
            Expr::YieldFrom(delegation) => self.expr(&delegation.value),
            Expr::FString(fstring) => {
                for part in &fstring.value {
                    if let FStringPartRef::FString(part) = part {
                        for elt in &part.elements {
                            if let InterpolatedStringElement::Interpolation(interp) = elt {
                                self.expr(&interp.expression);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn exprs(&mut self, exprs: &[Expr]) {
        for expr in exprs {
            self.expr(expr);
        }
    }
}

#[cfg(test)]
mod tests;
