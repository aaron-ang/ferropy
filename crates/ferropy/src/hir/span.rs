//! Source offsets and spans independent of `ruff_text_size`.

use ruff_text_size::{Ranged, TextRange, TextSize};

/// Byte offset into a Python source file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Offset(u32);

impl Offset {
    pub(crate) const ZERO: Self = Self(0);

    pub(crate) const fn to_u32(self) -> u32 {
        self.0
    }

    pub(crate) fn from_text_size(size: TextSize) -> Self {
        Self(size.into())
    }

    pub(crate) fn into_text_size(self) -> TextSize {
        TextSize::from(self.0)
    }
}

impl From<TextSize> for Offset {
    fn from(size: TextSize) -> Self {
        Self::from_text_size(size)
    }
}

impl From<Offset> for TextSize {
    fn from(offset: Offset) -> Self {
        offset.into_text_size()
    }
}

/// Half-open byte span `[start, end)` in a Python source file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Span {
    start: Offset,
    end: Offset,
}

impl Span {
    pub(crate) const fn empty(at: Offset) -> Self {
        Self { start: at, end: at }
    }

    pub(crate) const fn start(self) -> Offset {
        self.start
    }

    pub(crate) const fn end(self) -> Offset {
        self.end
    }

    pub(crate) const fn contains_range(self, other: Self) -> bool {
        self.start.0 <= other.start.0 && other.end.0 <= self.end.0
    }

    pub(crate) const fn cover(self, other: Self) -> Self {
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

    pub(crate) fn from_text_range(range: TextRange) -> Self {
        Self {
            start: Offset::from_text_size(range.start()),
            end: Offset::from_text_size(range.end()),
        }
    }

    pub(crate) fn into_text_range(self) -> TextRange {
        TextRange::new(self.start.into_text_size(), self.end.into_text_size())
    }
}

impl From<TextRange> for Span {
    fn from(range: TextRange) -> Self {
        Self::from_text_range(range)
    }
}

impl From<Span> for TextRange {
    fn from(span: Span) -> Self {
        span.into_text_range()
    }
}

/// Source-span access for HIR nodes and spans without depending on `ruff_text_size`.
pub(crate) trait Spanned {
    fn span(&self) -> Span;

    fn range(&self) -> Span {
        self.span()
    }

    fn start(&self) -> Offset {
        self.span().start()
    }

    fn end(&self) -> Offset {
        self.span().end()
    }
}

impl Spanned for Span {
    fn span(&self) -> Span {
        *self
    }
}

impl<T: Ranged> Spanned for T {
    fn span(&self) -> Span {
        Span::from_text_range(self.range())
    }
}
