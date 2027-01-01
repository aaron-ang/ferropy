//! HIR-owned operator and Python-version enums.
//!
//! Decouples HIR nodes, operator analysis, and Rust code generation from
//! `ruff_python_ast`'s operator and version types.

use std::fmt;

use ruff_python_ast::{BoolOp, CmpOp, Operator, PythonVersion, UnaryOp};

use super::dunder::Dunder;
use crate::rust_type::RustType;

/// Report whether `op` with a left operand of type `left` formats text, which
/// the emitter does not translate, even when the right operand is an object.
pub(crate) fn formats_text(op: HirOperator, left: RustType) -> bool {
    op == HirOperator::Mod && matches!(left, RustType::String | RustType::Bytes)
}

/// Report whether a parameter of type `param` takes an argument of type
/// `other`, as a call passes it: a `bool` for an `int`, too.
pub(crate) fn accepts(param: RustType, other: RustType) -> bool {
    let int = matches!(param, RustType::Int | RustType::Optional(RustType::Int));
    param.join(other) == param || (int && other == RustType::Bool)
}

/// Binary or augmented-assignment operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HirOperator {
    Add,
    Sub,
    Mult,
    MatMult,
    Div,
    Mod,
    Pow,
    LShift,
    RShift,
    BitOr,
    BitXor,
    BitAnd,
    FloorDiv,
}

impl HirOperator {
    /// Python source spelling of this operator.
    pub(crate) const fn as_str(self) -> &'static str {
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
    pub(crate) const fn dunder(self) -> Dunder {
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
    pub(crate) const fn reflected_dunder(self) -> Dunder {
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
    pub(crate) const fn in_place_dunder(self) -> Dunder {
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
    pub(crate) const fn is_arithmetic(self) -> bool {
        matches!(
            self,
            Self::Add | Self::Sub | Self::Mult | Self::Div | Self::FloorDiv | Self::Mod | Self::Pow
        )
    }
}

impl From<Operator> for HirOperator {
    fn from(op: Operator) -> Self {
        match op {
            Operator::Add => Self::Add,
            Operator::Sub => Self::Sub,
            Operator::Mult => Self::Mult,
            Operator::MatMult => Self::MatMult,
            Operator::Div => Self::Div,
            Operator::Mod => Self::Mod,
            Operator::Pow => Self::Pow,
            Operator::LShift => Self::LShift,
            Operator::RShift => Self::RShift,
            Operator::BitOr => Self::BitOr,
            Operator::BitXor => Self::BitXor,
            Operator::BitAnd => Self::BitAnd,
            Operator::FloorDiv => Self::FloorDiv,
        }
    }
}

/// Comparison operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HirCmpOp {
    Eq,
    NotEq,
    Lt,
    LtE,
    Gt,
    GtE,
    Is,
    IsNot,
    In,
    NotIn,
}

impl HirCmpOp {
    /// Python source spelling of this comparison operator.
    pub(crate) const fn as_str(self) -> &'static str {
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
    pub(crate) const fn ordering_dunders(self) -> Option<(Dunder, Dunder)> {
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

impl From<CmpOp> for HirCmpOp {
    fn from(op: CmpOp) -> Self {
        match op {
            CmpOp::Eq => Self::Eq,
            CmpOp::NotEq => Self::NotEq,
            CmpOp::Lt => Self::Lt,
            CmpOp::LtE => Self::LtE,
            CmpOp::Gt => Self::Gt,
            CmpOp::GtE => Self::GtE,
            CmpOp::Is => Self::Is,
            CmpOp::IsNot => Self::IsNot,
            CmpOp::In => Self::In,
            CmpOp::NotIn => Self::NotIn,
        }
    }
}

/// Short-circuit boolean operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HirBoolOp {
    And,
    Or,
}

impl From<BoolOp> for HirBoolOp {
    fn from(op: BoolOp) -> Self {
        match op {
            BoolOp::And => Self::And,
            BoolOp::Or => Self::Or,
        }
    }
}

/// Unary operator in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HirUnaryOp {
    Invert,
    Not,
    UAdd,
    USub,
}

impl HirUnaryOp {
    /// Python source spelling of this unary operator.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Invert => "~",
            Self::Not => "not",
            Self::UAdd => "+",
            Self::USub => "-",
        }
    }

    /// Special method called by this unary operator, or `None` for `not`.
    pub(crate) const fn dunder(self) -> Option<Dunder> {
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

impl From<UnaryOp> for HirUnaryOp {
    fn from(op: UnaryOp) -> Self {
        match op {
            UnaryOp::Invert => Self::Invert,
            UnaryOp::Not => Self::Not,
            UnaryOp::UAdd => Self::UAdd,
            UnaryOp::USub => Self::USub,
        }
    }
}

/// Target Python release version in HIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct HirPythonVersion {
    pub(crate) major: u8,
    pub(crate) minor: u8,
}

impl HirPythonVersion {
    #[allow(dead_code)]
    pub(crate) const PY311: Self = Self {
        major: 3,
        minor: 11,
    };
    #[allow(dead_code)]
    pub(crate) const PY312: Self = Self {
        major: 3,
        minor: 12,
    };
    pub(crate) const PY313: Self = Self {
        major: 3,
        minor: 13,
    };
    pub(crate) const PY314: Self = Self {
        major: 3,
        minor: 14,
    };
}

impl From<PythonVersion> for HirPythonVersion {
    fn from(version: PythonVersion) -> Self {
        Self {
            major: version.major,
            minor: version.minor,
        }
    }
}
