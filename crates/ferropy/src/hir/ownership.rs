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
    Pattern,
    visitor::{self, Visitor},
};
use ruff_text_size::TextRange;

use super::{
    body::{BlockId, ExprId, HirBody, HirExpr, HirExprStmtKind, HirStmt, StmtId},
    expr::HirFStringPart,
    ops::HirBoolOp,
    span::{Span, SpanExt},
};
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
    moves: HashSet<Span>,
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

    pub(crate) fn can_move(&self, range: Span) -> bool {
        self.moves.contains(&range)
    }

    pub(crate) fn block(&self, id: BlockId<'a>) -> Option<&BlockLiveness> {
        self.blocks.get(id)
    }

    pub(crate) fn stmt(&self, id: StmtId<'a>) -> Option<&StmtLiveness> {
        self.stmts.get(id)
    }
}

fn compute_moves(cfg: &Body) -> HashSet<Span> {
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
        self.cfg.events.push(Event {
            range: Span::from_text_range(range),
            action,
        });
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
        self.expr(value);
        let alias_of = match &self.hir.expr(value).kind {
            HirExpr::Name(name) => Some(name.id.as_str()),
            _ => None,
        };
        for &target in targets {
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
                self.expr(*target);
                self.expr(*value);
                self.assign_target(*target, None);
            }
            HirStmt::Delete { targets } => {
                for &target in &targets.clone() {
                    if !matches!(self.hir.expr(target).kind, HirExpr::Name(_)) {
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
                    self.expr(*value);
                }
                self.cursor.clear();
            }
            HirStmt::Raise { exc, cause, .. } => {
                if let Some(exc) = exc {
                    self.expr(*exc);
                }
                if let Some(cause) = cause {
                    self.expr(*cause);
                }
                self.cursor.clear();
            }
            HirStmt::Assert { test, msg, .. } => {
                self.expr(*test);
                if let Some(msg) = msg {
                    let before = self.cursor.clone();
                    self.expr(*msg);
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
                    self.expr(*value);
                    self.assign_target(*target, None);
                }
                _ => self.expr(*value),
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
                let branches: Vec<_> = elif_else.iter().map(|b| (b.test, b.body)).collect();
                self.lower_if(*test, *body, &branches);
            }
            HirStmt::While {
                test, body, orelse, ..
            } => self.lower_while(*test, *body, *orelse),
            HirStmt::For {
                target,
                iter,
                body,
                orelse,
                ..
            } => self.lower_for(*target, *iter, *body, *orelse),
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
                    .map(|item| (item.context_expr, item.optional_vars))
                    .collect();
                for (ctx, target) in item_exprs {
                    self.expr(ctx);
                    if let Some(target) = target {
                        self.assign_target(target, None);
                    }
                }
                self.block(*body);
            }
            HirStmt::Match { subject, cases, .. } => {
                let case_info: Vec<_> =
                    cases.iter().map(|c| (c.pattern, c.guard, c.body)).collect();
                self.lower_match(*subject, &case_info);
            }
            _ => unreachable!("only control-flow statements dispatch here"),
        }
    }

    fn lower_if(
        &mut self,
        test: ExprId<'a>,
        body: BlockId<'a>,
        branches: &[(Option<ExprId<'a>>, BlockId<'a>)],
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

    fn lower_while(&mut self, test: ExprId<'a>, body: BlockId<'a>, orelse: BlockId<'a>) {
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
        target: ExprId<'a>,
        iter: ExprId<'a>,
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
        subject: ExprId<'a>,
        cases: &[(&'a Pattern, Option<ExprId<'a>>, BlockId<'a>)],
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

    fn assign_target(&mut self, target: ExprId<'a>, alias_of: Option<&str>) {
        match &self.hir.expr(target).kind {
            HirExpr::Name(name) => self.define(name.id.as_str(), alias_of),
            HirExpr::Tuple { elts, .. } | HirExpr::List { elts, .. } => {
                for &elt in &elts.clone() {
                    self.assign_target(elt, None);
                }
            }
            HirExpr::Starred { value, .. } => self.assign_target(*value, None),
            HirExpr::Attribute { value, .. } => self.expr(*value),
            HirExpr::Subscript { value, slice, .. } => {
                self.expr(*value);
                self.expr(*slice);
            }
            _ => {}
        }
    }

    fn expr(&mut self, id: ExprId<'a>) {
        let node = self.hir.expr(id);
        match &node.kind {
            HirExpr::Name(name) => {
                self.use_name(name.id.as_str(), node.range.into_text_range(), true);
            }
            HirExpr::Named { target, value, .. } => {
                self.expr(*value);
                self.assign_target(*target, None);
            }
            HirExpr::BoolOp { op, values, .. } => {
                let op = *op;
                let values = values.clone();
                let mut iter = values.into_iter();
                if let Some(first) = iter.next() {
                    self.expr(first);
                    let mut skipped = Vec::new();
                    for operand in iter {
                        if matches!(op, HirBoolOp::And | HirBoolOp::Or) {
                            skipped.extend(self.cursor.iter().copied());
                        }
                        self.expr(operand);
                    }
                    self.cursor.extend(skipped);
                    self.nop();
                }
            }
            HirExpr::IfExp {
                test, body, orelse, ..
            } => {
                self.expr(*test);
                let before = self.cursor.clone();
                self.expr(*body);
                let yes = mem::replace(&mut self.cursor, before);
                self.expr(*orelse);
                self.cursor.extend(yes);
                self.nop();
            }
            HirExpr::BinOp { left, right, .. } => {
                self.expr(*left);
                self.expr(*right);
            }
            HirExpr::UnaryOp { operand, .. } => self.expr(*operand),
            HirExpr::Compare { operands, .. } => self.exprs(&operands.clone()),
            HirExpr::Call {
                func,
                args,
                keywords,
                ..
            } => {
                self.expr(*func);
                self.exprs(&args.clone());
                self.exprs(&keywords.clone());
                self.event(TextRange::default(), Action::Effect);
            }
            HirExpr::Attribute { value, .. }
            | HirExpr::Starred { value, .. }
            | HirExpr::Await { value, .. }
            | HirExpr::YieldFrom { value, .. }
            | HirExpr::Yield {
                value: Some(value), ..
            } => self.expr(*value),
            HirExpr::Subscript { value, slice, .. } => {
                self.expr(*value);
                self.expr(*slice);
            }
            HirExpr::Slice { lower, upper, step } => {
                if let Some(lower) = lower {
                    self.expr(*lower);
                }
                if let Some(upper) = upper {
                    self.expr(*upper);
                }
                if let Some(step) = step {
                    self.expr(*step);
                }
            }
            HirExpr::Tuple { elts, .. }
            | HirExpr::List { elts, .. }
            | HirExpr::Set { elts, .. } => self.exprs(&elts.clone()),
            HirExpr::Dict { items, .. } => {
                for (key, value) in items.clone() {
                    if let Some(key) = key {
                        self.expr(key);
                    }
                    self.expr(value);
                }
            }
            HirExpr::FString { parts } => self.fstring_parts(&parts.clone()),
            _ => {}
        }
    }

    fn fstring_parts(&mut self, parts: &[HirFStringPart<'a>]) {
        for part in parts {
            if let HirFStringPart::Field {
                expr, format_spec, ..
            } = part
            {
                self.expr(*expr);
                if let Some(spec) = format_spec {
                    self.fstring_parts(spec);
                }
            }
        }
    }

    fn exprs(&mut self, exprs: &[ExprId<'a>]) {
        for &id in exprs {
            self.expr(id);
        }
    }
}

#[cfg(test)]
mod tests;
