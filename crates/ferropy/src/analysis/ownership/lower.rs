use std::{
    collections::{BTreeSet, HashMap},
    mem,
    ops::Range,
};

use proc_macro2::Ident;
use ruff_text_size::TextRange;
use syn::{
    BinOp, Block, Expr, ExprBinary, ExprBlock, ExprIf, ExprLet, ExprMatch, Label, Lifetime, Macro,
    Pat, Stmt, Token, parse::Parser, punctuated::Punctuated,
};

use super::{Access, Action, Body, Event, Operations, UNKNOWN_OBJECT, operations};

#[derive(Clone, Copy)]
enum Source {
    Fresh,
    Alias(usize),
    Unknown,
}

// A loop, or a labeled block, which has no header.
struct Loop {
    label: Option<Lifetime>,
    header: Option<usize>,
    breaks: Vec<usize>,
}

struct Lower<'a> {
    reads: &'a Operations,
    body: Body,
    scopes: Vec<HashMap<String, usize>>,
    cursor: Vec<usize>,
    loops: Vec<Loop>,
    formatting: usize,
}

pub(super) fn function(block: &Block, parameters: &[Ident], reads: &Operations) -> Option<Body> {
    let mut lower = Lower {
        reads,
        body: Body::default(),
        scopes: vec![HashMap::new()],
        cursor: Vec::new(),
        loops: Vec::new(),
        formatting: 0,
    };
    lower.event(TextRange::default(), Action::Nop);
    for parameter in parameters {
        let binding = lower.declare(parameter);
        lower.body.parameters.push(binding);
        lower.body.objects.push((binding, UNKNOWN_OBJECT));
    }
    lower.block(block)?;
    lower.event(TextRange::default(), Action::Nop);
    Some(lower.body)
}

impl Lower<'_> {
    fn event(&mut self, range: TextRange, action: Action) -> usize {
        let index = self.body.events.len();
        self.body.events.push(Event { range, action });
        self.body
            .edges
            .extend(self.cursor.drain(..).map(|from| (from, index)));
        self.cursor.push(index);
        index
    }

    fn nop(&mut self) -> usize {
        self.event(TextRange::default(), Action::Nop)
    }

    fn declare(&mut self, name: &Ident) -> usize {
        let binding = self.body.bindings;
        self.body.bindings += 1;
        self.scopes
            .last_mut()
            .expect("a lexical scope exists")
            .insert(name.to_string(), binding);
        binding
    }

    fn binding(&self, name: &Ident) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(&name.to_string()).copied())
    }

    fn path(&self, expr: &Expr) -> Option<usize> {
        match expr {
            Expr::Path(path) => self.binding(path.path.get_ident()?),
            Expr::Paren(expr) => self.path(&expr.expr),
            Expr::Group(expr) => self.path(&expr.expr),
            _ => None,
        }
    }

    fn source(&self, expr: &Expr) -> Source {
        match expr {
            Expr::Macro(mac) if mac.mac.path.is_ident(operations::ALLOCATE) => Source::Fresh,
            Expr::Macro(mac) if mac.mac.path.is_ident(operations::OWNED) => {
                syn::parse2::<Expr>(mac.mac.tokens.clone())
                    .ok()
                    .map_or(Source::Unknown, |expr| self.source(&expr))
            }
            Expr::Macro(mac) => self
                .reads
                .operation(mac)
                .and_then(|(index, _)| self.binding(self.reads.place(index)))
                .map_or(Source::Unknown, Source::Alias),
            Expr::Path(_) => self.path(expr).map_or(Source::Unknown, Source::Alias),
            Expr::Paren(expr) => self.source(&expr.expr),
            Expr::Group(expr) => self.source(&expr.expr),
            _ => Source::Unknown,
        }
    }

    fn define(&mut self, binding: usize, source: Source) {
        let event = self.event(TextRange::default(), Action::Define { binding });
        match source {
            Source::Fresh => self.body.objects.push((binding, event + 1)),
            Source::Alias(source) => self.body.aliases.push((binding, source)),
            Source::Unknown => self.body.objects.push((binding, UNKNOWN_OBJECT)),
        }
    }

    fn use_binding(&mut self, binding: usize) {
        self.event(
            TextRange::default(),
            Action::Use {
                binding,
                access: Some(Access::Shared),
                movable: false,
            },
        );
    }

    fn block(&mut self, block: &Block) -> Option<()> {
        self.scopes.push(HashMap::new());
        for statement in &block.stmts {
            match statement {
                Stmt::Local(local) => {
                    if let Some(init) = &local.init {
                        if init.diverge.is_some() || !self.owned(&init.expr) {
                            return None;
                        }
                        self.expr(&init.expr)?;
                    }
                    let source = local.init.as_ref().map(|init| self.source(&init.expr));
                    let mut bindings = Vec::new();
                    self.pattern(&local.pat, &mut bindings)?;
                    if let Some(source) = source {
                        for binding in bindings {
                            self.define(binding, source);
                        }
                    }
                }
                Stmt::Expr(expr, _) => self.expr(expr)?,
                Stmt::Macro(mac) => self.mac(&mac.mac)?,
                Stmt::Item(_) => return None,
            }
        }
        self.scopes.pop();
        Some(())
    }

    fn pattern(&mut self, pat: &Pat, bindings: &mut Vec<usize>) -> Option<()> {
        match pat {
            Pat::Ident(pat) if pat.by_ref.is_none() && pat.subpat.is_none() => {
                bindings.push(self.declare(&pat.ident));
            }
            Pat::Type(pat) => self.pattern(&pat.pat, bindings)?,
            Pat::Tuple(pat) => {
                for pat in &pat.elems {
                    self.pattern(pat, bindings)?;
                }
            }
            Pat::Slice(pat) => {
                for pat in &pat.elems {
                    self.pattern(pat, bindings)?;
                }
            }
            Pat::TupleStruct(pat) => {
                for pat in &pat.elems {
                    self.pattern(pat, bindings)?;
                }
            }
            Pat::Wild(_) => {}
            _ => return None,
        }
        Some(())
    }

    // Rust retains argument and receiver borrows until the enclosing operation finishes.
    fn deferred(&mut self, events: Range<usize>) {
        let bindings: BTreeSet<_> = self.body.events[events]
            .iter()
            .filter_map(|event| {
                if let Action::Use {
                    binding,
                    movable: false,
                    ..
                } = event.action
                {
                    Some(binding)
                } else {
                    None
                }
            })
            .collect();
        for binding in bindings {
            self.use_binding(binding);
        }
    }

    fn mac(&mut self, mac: &Macro) -> Option<()> {
        if mac.path.is_ident(operations::FORMAT) {
            self.formatting += 1;
            self.expr(&syn::parse2::<Expr>(mac.tokens.clone()).ok()?)?;
            self.formatting -= 1;
            return Some(());
        }
        if mac.path.is_ident(operations::OWNED)
            || mac.path.is_ident(operations::ITERATOR)
            || mac.path.is_ident(operations::ALLOCATE)
        {
            return self.expr(&syn::parse2::<Expr>(mac.tokens.clone()).ok()?);
        }
        let name = mac.path.segments.last()?.ident.to_string();
        if !matches!(
            name.as_str(),
            "vec" | "format" | "print" | "println" | "eprintln" | "unreachable"
        ) {
            return None;
        }
        let args = Punctuated::<Expr, Token![,]>::parse_terminated
            .parse2(mac.tokens.clone())
            .ok()?;
        if name != "vec" && self.formatting == 0 && !args.is_empty() {
            let Some(Expr::Lit(format)) = args.first() else {
                return None;
            };
            let syn::Lit::Str(format) = &format.lit else {
                return None;
            };
            if format.value().contains(['{', '}']) {
                return None;
            }
        }
        let start = self.body.events.len();
        for arg in &args {
            self.expr(arg)?;
        }
        self.deferred(start..self.body.events.len());
        if name == "unreachable" {
            self.cursor.clear();
        }
        Some(())
    }

    fn owned(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Macro(mac)
                if mac.mac.path.is_ident(operations::OWNED)
                    || mac.mac.path.is_ident(operations::ALLOCATE)
                    || mac.mac.path.is_ident(operations::FORMAT)
                    || self
                        .reads
                        .operation(mac)
                        .is_some_and(|(index, _)| self.reads.is_owned(index)) =>
            {
                true
            }
            Expr::Path(_) | Expr::Lit(_) => true,
            Expr::Paren(expr) => self.owned(&expr.expr),
            Expr::Group(expr) => self.owned(&expr.expr),
            Expr::Try(expr) => self.owned(&expr.expr),
            Expr::Block(block) => {
                matches!(block.block.stmts.last(), Some(Stmt::Expr(expr, None)) if self.owned(expr))
            }
            Expr::Call(call) => {
                matches!(*call.func, Expr::Path(_)) && call.args.iter().all(|arg| self.owned(arg))
            }
            Expr::Tuple(tuple) => tuple.elems.iter().all(|expr| self.owned(expr)),
            Expr::Array(array) => array.elems.iter().all(|expr| self.owned(expr)),
            _ => false,
        }
    }

    fn expr(&mut self, expr: &Expr) -> Option<()> {
        match expr {
            Expr::Path(_) => {
                if let Some(binding) = self.path(expr) {
                    self.use_binding(binding);
                }
            }
            Expr::Lit(_) => {}
            Expr::Macro(mac) => {
                if let Some((index, range)) = self.reads.operation(mac) {
                    let binding = self.binding(self.reads.place(index))?;
                    self.event(
                        range,
                        Action::Use {
                            binding,
                            access: (!self.reads.is_owned(index)).then_some(Access::Shared),
                            movable: self.reads.is_owned(index),
                        },
                    );
                } else {
                    self.mac(&mac.mac)?;
                }
            }
            Expr::Assign(assign) => {
                if !self.owned(&assign.right) {
                    return None;
                }
                self.expr(&assign.right)?;
                let source = self.source(&assign.right);
                let binding = self.path(&assign.left)?;
                self.define(binding, source);
            }
            Expr::Block(block) => self.labeled_block(block)?,
            Expr::Call(call) => self.call(&call.func, &call.args)?,
            Expr::MethodCall(call) => self.call(&call.receiver, &call.args)?,
            Expr::Reference(expr) => self.expr(&expr.expr)?,
            Expr::Paren(expr) => self.expr(&expr.expr)?,
            Expr::Group(expr) => self.expr(&expr.expr)?,
            Expr::Try(expr) => self.expr(&expr.expr)?,
            Expr::Await(expr) => self.expr(&expr.base)?,
            Expr::Unary(expr) => self.expr(&expr.expr)?,
            Expr::Field(expr) => self.expr(&expr.base)?,
            Expr::Index(expr) => {
                self.expr(&expr.expr)?;
                self.expr(&expr.index)?;
            }
            Expr::Array(array) => array.elems.iter().try_for_each(|expr| self.expr(expr))?,
            Expr::Tuple(tuple) => tuple.elems.iter().try_for_each(|expr| self.expr(expr))?,
            Expr::Binary(binary) => self.binary(binary)?,
            Expr::Let(test) => self.condition(test)?,
            Expr::If(branch) => self.branch(branch)?,
            Expr::Match(choice) => self.choice(choice)?,
            Expr::While(loop_) => {
                let header = self.nop();
                self.expr(&loop_.cond)?;
                let exits = self.cursor.clone();
                self.repeat(header, loop_.label.as_ref(), &loop_.body, None, exits)?;
            }
            Expr::ForLoop(loop_) => {
                if !matches!(&*loop_.expr, Expr::Macro(mac) if mac.mac.path.is_ident(operations::ITERATOR))
                {
                    return None;
                }
                self.expr(&loop_.expr)?;
                let header = self.nop();
                self.repeat(
                    header,
                    loop_.label.as_ref(),
                    &loop_.body,
                    Some(&loop_.pat),
                    vec![header],
                )?;
            }
            Expr::Loop(loop_) => {
                let header = self.nop();
                self.repeat(header, loop_.label.as_ref(), &loop_.body, None, Vec::new())?;
            }
            Expr::Break(expr) if expr.expr.is_none() => {
                let target = self.target(expr.label.as_ref())?;
                self.loops[target].breaks.append(&mut self.cursor);
            }
            Expr::Continue(expr) => {
                let target = self.target(expr.label.as_ref())?;
                let header = self.loops[target].header?;
                self.body
                    .edges
                    .extend(self.cursor.drain(..).map(|from| (from, header)));
            }
            Expr::Return(expr) => {
                if let Some(value) = &expr.expr {
                    self.expr(value)?;
                }
                self.cursor.clear();
            }
            _ => return None,
        }
        Some(())
    }

    // The enclosing branch holds the scope of the names that `test` binds.
    fn condition(&mut self, test: &ExprLet) -> Option<()> {
        self.expr(&test.expr)?;
        let mut bindings = Vec::new();
        self.pattern(&test.pat, &mut bindings)?;
        for binding in bindings {
            self.define(binding, Source::Unknown);
        }
        Some(())
    }

    fn labeled_block(&mut self, block: &ExprBlock) -> Option<()> {
        let Some(label) = &block.label else {
            return self.block(&block.block);
        };
        self.loops.push(Loop {
            label: Some(label.name.clone()),
            header: None,
            breaks: Vec::new(),
        });
        self.block(&block.block)?;
        self.cursor.extend(self.loops.pop()?.breaks);
        self.nop();
        Some(())
    }

    // Find the loop or block that a `break` or `continue` names, or the
    // innermost loop.
    fn target(&self, label: Option<&Lifetime>) -> Option<usize> {
        self.loops.iter().rposition(|target| match label {
            Some(label) => target.label.as_ref() == Some(label),
            None => target.header.is_some(),
        })
    }

    fn call(&mut self, receiver: &Expr, args: &Punctuated<Expr, Token![,]>) -> Option<()> {
        let start = self.body.events.len();
        self.expr(receiver)?;
        for arg in args {
            self.expr(arg)?;
        }
        self.deferred(start..self.body.events.len());
        self.event(TextRange::default(), Action::Effect);
        Some(())
    }

    fn binary(&mut self, binary: &ExprBinary) -> Option<()> {
        let start = self.body.events.len();
        self.expr(&binary.left)?;
        if matches!(binary.op, BinOp::And(_) | BinOp::Or(_)) {
            let skipped = self.cursor.clone();
            self.expr(&binary.right)?;
            self.cursor.extend(skipped);
            self.nop();
        } else {
            self.expr(&binary.right)?;
            if matches!(
                binary.op,
                BinOp::Eq(_)
                    | BinOp::Ne(_)
                    | BinOp::Lt(_)
                    | BinOp::Le(_)
                    | BinOp::Gt(_)
                    | BinOp::Ge(_)
            ) {
                self.deferred(start..self.body.events.len());
            }
        }
        Some(())
    }

    fn branch(&mut self, branch: &ExprIf) -> Option<()> {
        self.scopes.push(HashMap::new());
        self.expr(&branch.cond)?;
        let before = self.cursor.clone();
        self.block(&branch.then_branch)?;
        self.scopes.pop();
        let yes = mem::replace(&mut self.cursor, before);
        if let Some((_, no)) = &branch.else_branch {
            self.expr(no)?;
        }
        self.cursor.extend(yes);
        self.nop();
        Some(())
    }

    // Each arm binds one part of a borrowed value, which the match keeps
    // borrowed until it ends.
    fn choice(&mut self, choice: &ExprMatch) -> Option<()> {
        let start = self.body.events.len();
        self.expr(&choice.expr)?;
        let borrowed = start..self.body.events.len();
        let before = mem::take(&mut self.cursor);
        let mut after = Vec::new();
        for arm in &choice.arms {
            let Pat::TupleStruct(pat) = &arm.pat else {
                return None;
            };
            self.cursor.clone_from(&before);
            self.scopes.push(HashMap::new());
            let mut bindings = Vec::new();
            for pat in &pat.elems {
                self.pattern(pat, &mut bindings)?;
            }
            for binding in bindings {
                self.define(binding, Source::Unknown);
            }
            self.expr(&arm.body)?;
            self.scopes.pop();
            after.append(&mut self.cursor);
        }
        self.cursor = after;
        self.deferred(borrowed);
        self.nop();
        Some(())
    }

    fn repeat(
        &mut self,
        header: usize,
        label: Option<&Label>,
        block: &Block,
        pat: Option<&Pat>,
        mut exits: Vec<usize>,
    ) -> Option<()> {
        self.loops.push(Loop {
            label: label.map(|label| label.name.clone()),
            header: Some(header),
            breaks: Vec::new(),
        });
        self.scopes.push(HashMap::new());
        if let Some(pat) = pat {
            let mut bindings = Vec::new();
            self.pattern(pat, &mut bindings)?;
            for binding in bindings {
                self.define(binding, Source::Unknown);
            }
        }
        self.block(block)?;
        self.scopes.pop();
        self.body
            .edges
            .extend(self.cursor.drain(..).map(|from| (from, header)));
        exits.extend(self.loops.pop()?.breaks);
        self.cursor = exits;
        self.nop();
        Some(())
    }
}
