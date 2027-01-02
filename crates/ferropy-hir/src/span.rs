//! Source offsets and spans independent of `ruff_text_size`.

/// Byte offset into a Python source file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Offset(u32);

impl Offset {
    /// Zero byte offset.
    pub const ZERO: Self = Self(0);

    /// Create an offset from a raw byte index.
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// Return the raw byte index.
    #[must_use]
    pub const fn to_u32(self) -> u32 {
        self.0
    }
}

/// Half-open byte span `[start, end)` in a Python source file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    start: Offset,
    end: Offset,
}

impl Span {
    /// Create a span from its start and end byte offsets.
    #[must_use]
    pub const fn new(start: Offset, end: Offset) -> Self {
        Self { start, end }
    }

    /// Create an empty span at `at`.
    #[must_use]
    pub const fn empty(at: Offset) -> Self {
        Self { start: at, end: at }
    }

    /// Return the start offset of the span.
    #[must_use]
    pub const fn start(self) -> Offset {
        self.start
    }

    /// Return the end offset of the span.
    #[must_use]
    pub const fn end(self) -> Offset {
        self.end
    }

    /// Report whether `self` encloses `other`.
    #[must_use]
    pub const fn contains_range(self, other: Self) -> bool {
        self.start.0 <= other.start.0 && other.end.0 <= self.end.0
    }

    /// Return the smallest span covering both `self` and `other`.
    #[must_use]
    pub const fn cover(self, other: Self) -> Self {
        let start = if self.start.0 <= other.start.0 {
            self.start
        } else {
            other.start
        };
        let end = if self.end.0 >= other.end.0 {
            self.end
        } else {
            other.end
        };
        Self { start, end }
    }
}

/// Source-span access for HIR nodes and spans without depending on `ruff_text_size`.
pub trait Spanned {
    /// Return the source span of this item.
    fn span(&self) -> Span;

    /// Return the source span of this item.
    fn range(&self) -> Span {
        self.span()
    }

    /// Return the start offset of this item.
    fn start(&self) -> Offset {
        self.span().start()
    }

    /// Return the end offset of this item.
    fn end(&self) -> Offset {
        self.span().end()
    }
}

impl Spanned for Span {
    fn span(&self) -> Span {
        *self
    }
}
