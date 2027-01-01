//! HIR-owned operator and Python-version enums.
//!
//! Decouples HIR nodes, operator analysis, and Rust code generation from
//! `ruff_python_ast`'s operator and version types.

use std::fmt;

use crate::dunder::Dunder;
use crate::rust_type::RustType;

/// Report whether `op` with a left operand of type `left` formats text, which
/// the emitter does not translate, even when the right operand is an object.
#[must_use]
pub fn formats_text(op: HirOperator, left: RustType) -> bool {
    op == HirOperator::Mod && matches!(left, RustType::String | RustType::Bytes)
}

/// Report whether a parameter of type `param` takes an argument of type
/// `other`, as a call passes it: a `bool` for an `int`, too.
#[must_use]
pub fn accepts(param: RustType, other: RustType) -> bool {
    let int = matches!(param, RustType::Int | RustType::Optional(RustType::Int));
    param.join(other) == param || (int && other == RustType::Bool)
}

/// Binary or augmented-assignment operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HirOperator {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mult,
    /// `@`
    MatMult,
    /// `/`
    Div,
    /// `%`
    Mod,
    /// `**`
    Pow,
    /// `<<`
    LShift,
    /// `>>`
    RShift,
    /// `|`
    BitOr,
    /// `^`
    BitXor,
    /// `&`
    BitAnd,
    /// `//`
    FloorDiv,
}

impl HirOperator {
    /// Python source spelling of this operator.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mult => "*",
            Self::MatMult => "@",
            Self::Div => "/",
            Self::Mod => "%",
            Self::Pow => "**",
            Self::LShift => "<<",
            Self::RShift => ">>",
            Self::BitOr => "|",
            Self::BitXor => "^",
            Self::BitAnd => "&",
            Self::FloorDiv => "//",
        }
    }

    /// Forward dunder method for this operator.
    #[must_use]
    pub const fn dunder(self) -> Dunder {
        match self {
            Self::Add => Dunder::Add,
            Self::Sub => Dunder::Sub,
            Self::Mult => Dunder::Mul,
            Self::MatMult => Dunder::MatMul,
            Self::Div => Dunder::TrueDiv,
            Self::Mod => Dunder::Mod,
            Self::Pow => Dunder::Pow,
            Self::LShift => Dunder::LShift,
            Self::RShift => Dunder::RShift,
            Self::BitOr => Dunder::BitOr,
            Self::BitXor => Dunder::BitXor,
            Self::BitAnd => Dunder::BitAnd,
            Self::FloorDiv => Dunder::FloorDiv,
        }
    }

    /// Reflected dunder method for this operator.
    #[must_use]
    pub const fn reflected_dunder(self) -> Dunder {
        match self {
            Self::Add => Dunder::RAdd,
            Self::Sub => Dunder::RSub,
            Self::Mult => Dunder::RMul,
            Self::MatMult => Dunder::RMatMul,
            Self::Div => Dunder::RTrueDiv,
            Self::Mod => Dunder::RMod,
            Self::Pow => Dunder::RPow,
            Self::LShift => Dunder::RLShift,
            Self::RShift => Dunder::RRShift,
            Self::BitOr => Dunder::RBitOr,
            Self::BitXor => Dunder::RBitXor,
            Self::BitAnd => Dunder::RBitAnd,
            Self::FloorDiv => Dunder::RFloorDiv,
        }
    }

    /// In-place dunder method for this operator.
    #[must_use]
    pub const fn in_place_dunder(self) -> Dunder {
        match self {
            Self::Add => Dunder::IAdd,
            Self::Sub => Dunder::ISub,
            Self::Mult => Dunder::IMul,
            Self::MatMult => Dunder::IMatMul,
            Self::Div => Dunder::ITrueDiv,
            Self::Mod => Dunder::IMod,
            Self::Pow => Dunder::IPow,
            Self::LShift => Dunder::ILShift,
            Self::RShift => Dunder::IRShift,
            Self::BitOr => Dunder::IBitOr,
            Self::BitXor => Dunder::IBitXor,
            Self::BitAnd => Dunder::IBitAnd,
            Self::FloorDiv => Dunder::IFloorDiv,
        }
    }

    /// Report whether this operator is a translated arithmetic operator.
    #[must_use]
    pub const fn is_arithmetic(self) -> bool {
        matches!(
            self,
            Self::Add | Self::Sub | Self::Mult | Self::Div | Self::FloorDiv | Self::Mod | Self::Pow
        )
    }
}

/// Comparison operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HirCmpOp {
    /// `==`
    Eq,
    /// `!=`
    NotEq,
    /// `<`
    Lt,
    /// `<=`
    LtE,
    /// `>`
    Gt,
    /// `>=`
    GtE,
    /// `is`
    Is,
    /// `is not`
    IsNot,
    /// `in`
    In,
    /// `not in`
    NotIn,
}

impl HirCmpOp {
    /// Python source spelling of this comparison operator.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::NotEq => "!=",
            Self::Lt => "<",
            Self::LtE => "<=",
            Self::Gt => ">",
            Self::GtE => ">=",
            Self::Is => "is",
            Self::IsNot => "is not",
            Self::In => "in",
            Self::NotIn => "not in",
        }
    }

    /// Ordering comparison dunder pair `(forward, swapped)`, or `None` for non-ordering ops.
    #[must_use]
    pub const fn ordering_dunders(self) -> Option<(Dunder, Dunder)> {
        Some(match self {
            Self::Lt => (Dunder::Lt, Dunder::Gt),
            Self::LtE => (Dunder::Le, Dunder::Ge),
            Self::Gt => (Dunder::Gt, Dunder::Lt),
            Self::GtE => (Dunder::Ge, Dunder::Le),
            Self::Eq | Self::NotEq | Self::Is | Self::IsNot | Self::In | Self::NotIn => {
                return None;
            }
        })
    }
}

impl fmt::Display for HirCmpOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Short-circuit boolean operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HirBoolOp {
    /// `and`
    And,
    /// `or`
    Or,
}

/// Unary operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HirUnaryOp {
    /// `~`
    Invert,
    /// `not`
    Not,
    /// `+`
    UAdd,
    /// `-`
    USub,
}

impl HirUnaryOp {
    /// Python source spelling of this unary operator.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Invert => "~",
            Self::Not => "not",
            Self::UAdd => "+",
            Self::USub => "-",
        }
    }

    /// Special method called by this unary operator, or `None` for `not`.
    #[must_use]
    pub const fn dunder(self) -> Option<Dunder> {
        match self {
            Self::USub => Some(Dunder::Neg),
            Self::UAdd => Some(Dunder::Pos),
            Self::Invert => Some(Dunder::Invert),
            Self::Not => None,
        }
    }
}

impl fmt::Display for HirUnaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Target Python release version in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HirPythonVersion {
    /// Major release number (e.g., `3`).
    pub major: u8,
    /// Minor release number (e.g., `13`).
    pub minor: u8,
}

impl HirPythonVersion {
    /// Python 3.11.
    pub const PY311: Self = Self {
        major: 3,
        minor: 11,
    };
    /// Python 3.12.
    pub const PY312: Self = Self {
        major: 3,
        minor: 12,
    };
    /// Python 3.13.
    pub const PY313: Self = Self {
        major: 3,
        minor: 13,
    };
    /// Python 3.14.
    pub const PY314: Self = Self {
        major: 3,
        minor: 14,
    };
}
