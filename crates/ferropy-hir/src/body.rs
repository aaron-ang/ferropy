//! Frontend-independent, arena-backed body HIR (`HirBody`, `HirStmt`, `HirBlock`).

use la_arena::{Arena, Idx};

pub use crate::expr::{ExprId, HirExpr, HirExprNode};
use crate::handles::{
    AnnAssignHandle, AssertHandle, AssignHandle, AugAssignHandle, ClassDefHandle,
    ExceptHandlerHandle, ForHandle, FunctionDefHandle, IfHandle, MatchHandle, NameHandle,
    PatternHandle, RaiseHandle, StmtHandle, TryHandle, WhileHandle, WithHandle, YieldFromHandle,
    YieldHandle,
};
use crate::ops::HirOperator;
use crate::span::Span;
use crate::unwind::HirUnwind;

/// Typed index into [`HirBody`] statements.
pub type StmtId = Idx<HirStmtNode>;

/// Typed index into [`HirBody`] blocks.
pub type BlockId = Idx<HirBlock>;

/// A lowered sequence of reachable statements with precomputed control-flow facts.
#[derive(Clone, Debug)]
pub struct HirBlock {
    pub stmts: Vec<StmtId>,
    /// Whether the original Python block always diverges (returns, raises, breaks, etc.).
    pub diverges: bool,
    /// Whether unreachable statements were pruned in a way that requires an
    /// explicit trailing divergence marker in Rust.
    pub skipped_unreachable: bool,
}

/// Arena-backed body HIR for a module or function.
#[derive(Clone, Debug)]
pub struct HirBody {
    entry: BlockId,
    blocks: Arena<HirBlock>,
    stmts: Arena<HirStmtNode>,
    exprs: Arena<HirExprNode>,
    has_try: bool,
    unwind: HirUnwind,
}

impl HirBody {
    /// Construct a [`HirBody`] from lowered arenas and compute its unwind analysis.
    #[must_use]
    pub fn from_parts(
        entry: BlockId,
        blocks: Arena<HirBlock>,
        stmts: Arena<HirStmtNode>,
        exprs: Arena<HirExprNode>,
        has_try: bool,
    ) -> Self {
        let mut hir = Self {
            entry,
            blocks,
            stmts,
            exprs,
            has_try,
            unwind: HirUnwind::default(),
        };
        hir.unwind = HirUnwind::analyze(&hir);
        hir
    }

    /// Return the entry block index.
    #[must_use]
    pub fn entry(&self) -> BlockId {
        self.entry
    }

    /// Return the lowered block at `id`.
    #[must_use]
    pub fn block(&self, id: BlockId) -> &HirBlock {
        &self.blocks[id]
    }

    /// Return the lowered statement node at `id`.
    #[must_use]
    pub fn stmt(&self, id: StmtId) -> &HirStmtNode {
        &self.stmts[id]
    }

    /// Return the lowered expression node at `id`.
    #[must_use]
    pub fn expr(&self, id: ExprId) -> &HirExprNode {
        &self.exprs[id]
    }

    /// Return precomputed unwind and loop-exit facts for this body.
    #[must_use]
    pub fn unwind(&self) -> &HirUnwind {
        &self.unwind
    }

    /// Report whether this body contains any `try` statement.
    #[must_use]
    pub fn has_try(&self) -> bool {
        self.has_try
    }
}

/// A lowered statement node in [`HirBody`].
#[derive(Clone, Debug)]
pub struct HirStmtNode {
    pub range: Span,
    pub kind: HirStmt,
    /// Original AST statement handle, kept for gated-range / diagnostic checks.
    pub ast: StmtHandle,
}

/// An `elif` or `else` branch of a [`HirStmt::If`].
#[derive(Clone, Debug)]
pub struct HirElifElse {
    pub test: Option<ExprId>,
    pub body: BlockId,
}

/// An `except` or `except*` handler of a [`HirStmt::Try`].
#[derive(Clone, Debug)]
pub struct HirExceptHandler {
    pub type_: Option<ExprId>,
    pub name: Option<String>,
    pub body: BlockId,
    pub raw: ExceptHandlerHandle,
}

/// One context-manager item in a [`HirStmt::With`].
#[derive(Clone, Debug)]
pub struct HirWithItem {
    pub context_expr: ExprId,
    pub optional_vars: Option<ExprId>,
}

/// One `case` arm of a [`HirStmt::Match`].
#[derive(Clone, Debug)]
pub struct HirMatchCase {
    pub pattern: PatternHandle,
    /// Names bound by `pattern`, in source order (for HIR ownership analysis).
    pub bound_names: Vec<String>,
    pub guard: Option<ExprId>,
    pub body: BlockId,
}

/// Classification of a standalone expression statement (`Stmt::Expr`).
#[derive(Clone, Debug)]
pub enum HirExprStmtKind {
    /// Docstring, literal string, or `...` — emits no runtime code.
    Inert,
    /// Call or `await` expression statement.
    CallOrAwait,
    /// Walrus (`:=`) expression statement.
    Named { target: ExprId, value: ExprId },
    /// `yield` statement.
    Yield(YieldHandle),
    /// `yield from` statement.
    YieldFrom(YieldFromHandle),
    /// Any other expression statement (unsupported).
    Other,
}

/// Explicit control-flow and statement kinds in [`HirBody`].
#[derive(Clone, Debug)]
pub enum HirStmt {
    Assign {
        targets: Vec<ExprId>,
        value: ExprId,
        raw: AssignHandle,
    },
    AnnAssign {
        target: ExprId,
        annotation: ExprId,
        value: Option<ExprId>,
        raw: AnnAssignHandle,
    },
    AugAssign {
        target: ExprId,
        op: HirOperator,
        value: ExprId,
        raw: AugAssignHandle,
    },
    Delete {
        targets: Vec<ExprId>,
    },
    If {
        test: ExprId,
        body: BlockId,
        elif_else: Vec<HirElifElse>,
        raw: IfHandle,
    },
    While {
        test: ExprId,
        body: BlockId,
        orelse: BlockId,
        raw: WhileHandle,
    },
    For {
        is_async: bool,
        target: ExprId,
        iter: ExprId,
        body: BlockId,
        orelse: BlockId,
        raw: ForHandle,
    },
    Try {
        is_star: bool,
        has_finally: bool,
        body: BlockId,
        handlers: Vec<HirExceptHandler>,
        orelse: BlockId,
        finalbody: BlockId,
        raw: TryHandle,
    },
    With {
        is_async: bool,
        items: Vec<HirWithItem>,
        body: BlockId,
        raw: WithHandle,
    },
    Match {
        subject: ExprId,
        cases: Vec<HirMatchCase>,
        exhaustive: bool,
        raw: MatchHandle,
    },
    Return {
        value: Option<ExprId>,
    },
    Raise {
        exc: Option<ExprId>,
        cause: Option<ExprId>,
        raw: RaiseHandle,
    },
    Assert {
        test: ExprId,
        msg: Option<ExprId>,
        raw: AssertHandle,
    },
    Break,
    Continue,
    Pass,
    Global,
    Nonlocal,
    Import {
        raw: StmtHandle,
    },
    FunctionDef {
        name: String,
        raw: FunctionDefHandle,
    },
    ClassDef {
        name: String,
        raw: ClassDefHandle,
    },
    TypeAlias {
        name: NameHandle,
        value: Option<ExprId>,
    },
    Expr {
        kind: HirExprStmtKind,
        value: ExprId,
    },
    Unsupported,
}
