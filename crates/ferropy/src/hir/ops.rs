//! HIR-owned operator and Python-version enums.
//!
//! Decouples HIR nodes, operator analysis, and Rust code generation from
//! `ruff_python_ast`'s operator and version types.

use std::fmt;

use ruff_python_ast::{BoolOp, CmpOp, Operator, PythonVersion, UnaryOp};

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

    /// Forward dunder method name for this operator.
    pub(crate) const fn dunder(self) -> &'static str {
        match self {
            Self::Add => "__add__",
            Self::Sub => "__sub__",
            Self::Mult => "__mul__",
            Self::MatMult => "__matmul__",
            Self::Div => "__truediv__",
            Self::Mod => "__mod__",
            Self::Pow => "__pow__",
            Self::LShift => "__lshift__",
            Self::RShift => "__rshift__",
            Self::BitOr => "__or__",
            Self::BitXor => "__xor__",
            Self::BitAnd => "__and__",
            Self::FloorDiv => "__floordiv__",
        }
    }

    /// Reflected dunder method name for this operator.
    pub(crate) const fn reflected_dunder(self) -> &'static str {
        match self {
            Self::Add => "__radd__",
            Self::Sub => "__rsub__",
            Self::Mult => "__rmul__",
            Self::MatMult => "__rmatmul__",
            Self::Div => "__rtruediv__",
            Self::Mod => "__rmod__",
            Self::Pow => "__rpow__",
            Self::LShift => "__rlshift__",
            Self::RShift => "__rrshift__",
            Self::BitOr => "__ror__",
            Self::BitXor => "__rxor__",
            Self::BitAnd => "__rand__",
            Self::FloorDiv => "__rfloordiv__",
        }
    }

    /// In-place dunder method name for this operator.
    pub(crate) const fn in_place_dunder(self) -> &'static str {
        match self {
            Self::Add => "__iadd__",
            Self::Sub => "__isub__",
            Self::Mult => "__imul__",
            Self::MatMult => "__imatmul__",
            Self::Div => "__itruediv__",
            Self::Mod => "__imod__",
            Self::Pow => "__ipow__",
            Self::LShift => "__ilshift__",
            Self::RShift => "__irshift__",
            Self::BitOr => "__ior__",
            Self::BitXor => "__ixor__",
            Self::BitAnd => "__iand__",
            Self::FloorDiv => "__ifloordiv__",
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
