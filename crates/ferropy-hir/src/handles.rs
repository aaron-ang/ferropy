//! Frontend-independent opaque AST handle IDs shared across `ferropy-hir`,
//! `ferropy-codegen`, and the `ty`/`ruff` frontend.
//!
//! Each handle is a small `Copy + 'static` value carrying an arena index and
//! its source [`Span`], so code generation can query source ranges directly
//! without touching `ruff_python_ast` or threading AST lifetimes.

use crate::span::{Span, Spanned};

macro_rules! define_handle {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub struct $name {
            id: u32,
            span: Span,
        }

        impl $name {
            /// Construct a handle from its frontend arena index and source span.
            #[must_use]
            pub const fn from_raw(id: u32, span: Span) -> Self {
                Self { id, span }
            }

            /// Return the underlying frontend arena index.
            #[must_use]
            pub const fn raw_id(self) -> u32 {
                self.id
            }
        }

        impl Spanned for $name {
            fn span(&self) -> Span {
                self.span
            }
        }
    };
}

define_handle!(
    /// Opaque handle to a Python expression node.
    ExprHandle
);
define_handle!(
    /// Opaque handle to a Python identifier (`Name`) expression node.
    NameHandle
);
define_handle!(
    /// Opaque handle to a Python attribute access (`obj.attr`) expression node.
    AttrHandle
);
define_handle!(
    /// Opaque handle to a Python call expression node.
    CallHandle
);
define_handle!(
    /// Opaque handle to a starred expression (`*expr`) node.
    StarredHandle
);
define_handle!(
    /// Opaque handle to a `lambda` expression node.
    LambdaHandle
);
define_handle!(
    /// Opaque handle to a `def` / `async def` statement node.
    FunctionDefHandle
);
define_handle!(
    /// Opaque handle to a function parameter node.
    ParameterHandle
);
define_handle!(
    /// Opaque handle to a function parameter with optional default node.
    ParamWithDefaultHandle
);
define_handle!(
    /// Opaque handle to a call keyword argument node.
    KeywordHandle
);
define_handle!(
    /// Opaque handle to a comprehension clause (`for ... in ... if ...`).
    ComprehensionHandle
);
define_handle!(
    /// Opaque handle to a list comprehension expression node.
    ListCompHandle
);
define_handle!(
    /// Opaque handle to a set comprehension expression node.
    SetCompHandle
);
define_handle!(
    /// Opaque handle to a dict comprehension expression node.
    DictCompHandle
);
define_handle!(
    /// Opaque handle to a generator expression node.
    GeneratorHandle
);
define_handle!(
    /// Opaque handle to a `for` / `async for` statement node.
    ForHandle
);
define_handle!(
    /// Opaque handle to a `while` statement node.
    WhileHandle
);
define_handle!(
    /// Opaque handle to a contiguous slice of statements.
    StmtSliceHandle
);
define_handle!(
    /// Opaque handle to a `match` pattern node.
    PatternHandle
);
define_handle!(
    /// Opaque handle to a sequence `match` pattern node.
    MatchSeqHandle
);
define_handle!(
    /// Opaque handle to a mapping `match` pattern node.
    MatchMapHandle
);
define_handle!(
    /// Opaque handle to a class `match` pattern node.
    MatchClassHandle
);
define_handle!(
    /// Opaque handle to an `or` `match` pattern node.
    MatchOrHandle
);
define_handle!(
    /// Opaque handle to a `from ... import ...` statement node.
    ImportFromHandle
);
define_handle!(
    /// Opaque handle to an import alias node.
    AliasHandle
);
define_handle!(
    /// Opaque handle to a `raise` statement node.
    RaiseHandle
);
define_handle!(
    /// Opaque handle to an `assert` statement node.
    AssertHandle
);
define_handle!(
    /// Opaque handle to a `try` statement node.
    TryHandle
);
define_handle!(
    /// Opaque handle to a `with` / `async with` statement node.
    WithHandle
);
define_handle!(
    /// Opaque handle to a single `with` item node.
    WithItemHandle
);
define_handle!(
    /// Opaque handle to a decorator node.
    DecoratorHandle
);
define_handle!(
    /// Opaque handle to an `import` statement node.
    ImportHandle
);
define_handle!(
    /// Opaque handle to an `except` handler node.
    ExceptHandlerHandle
);
define_handle!(
    /// Opaque handle to a `class` statement node.
    ClassDefHandle
);
define_handle!(
    /// Opaque handle to a walrus (`:=`) expression node.
    NamedExprHandle
);
define_handle!(
    /// Opaque handle to a boolean (`and`/`or`) expression node.
    BoolOpHandle
);
define_handle!(
    /// Opaque handle to a subscript (`a[b]`) expression node.
    SubscriptHandle
);
define_handle!(
    /// Opaque handle to an assignment statement node.
    AssignHandle
);
define_handle!(
    /// Opaque handle to an augmented assignment statement node.
    AugAssignHandle
);
define_handle!(
    /// Opaque handle to an annotated assignment statement node.
    AnnAssignHandle
);
define_handle!(
    /// Opaque handle to an `if` statement node.
    IfHandle
);
define_handle!(
    /// Opaque handle to a `match` statement node.
    MatchHandle
);
define_handle!(
    /// Opaque handle to a Python statement node.
    StmtHandle
);
define_handle!(
    /// Opaque handle to a unary operation expression node.
    UnaryOpHandle
);
define_handle!(
    /// Opaque handle to a binary operation expression node.
    BinOpHandle
);
define_handle!(
    /// Opaque handle to a comparison expression node.
    CompareHandle
);
define_handle!(
    /// Opaque handle to a conditional (`a if b else c`) expression node.
    IfExpHandle
);
define_handle!(
    /// Opaque handle to a list literal expression node.
    ListHandle
);
define_handle!(
    /// Opaque handle to a tuple literal expression node.
    TupleHandle
);
define_handle!(
    /// Opaque handle to a set literal expression node.
    SetHandle
);
define_handle!(
    /// Opaque handle to a dict literal expression node.
    DictHandle
);
define_handle!(
    /// Opaque handle to an `await` expression node.
    AwaitHandle
);
define_handle!(
    /// Opaque handle to a `yield` expression node.
    YieldHandle
);
define_handle!(
    /// Opaque handle to a `yield from` expression node.
    YieldFromHandle
);
define_handle!(
    /// Opaque handle to a string literal expression node.
    StringHandle
);
define_handle!(
    /// Opaque handle to a bytes literal expression node.
    BytesHandle
);
