//! Frontend conversions between `ruff_python_ast` operators/versions and
//! `ferropy_hir::ops`.

use ruff_python_ast::{BoolOp, CmpOp, Operator, PythonVersion, UnaryOp};

pub(crate) use ferropy_hir::ops::{
    HirBoolOp, HirCmpOp, HirOperator, HirPythonVersion, HirUnaryOp, accepts, formats_text,
};

/// Convert a `ruff_python_ast::Operator` into a [`HirOperator`].
pub(crate) fn from_operator(op: Operator) -> HirOperator {
    match op {
        Operator::Add => HirOperator::Add,
        Operator::Sub => HirOperator::Sub,
        Operator::Mult => HirOperator::Mult,
        Operator::MatMult => HirOperator::MatMult,
        Operator::Div => HirOperator::Div,
        Operator::Mod => HirOperator::Mod,
        Operator::Pow => HirOperator::Pow,
        Operator::LShift => HirOperator::LShift,
        Operator::RShift => HirOperator::RShift,
        Operator::BitOr => HirOperator::BitOr,
        Operator::BitXor => HirOperator::BitXor,
        Operator::BitAnd => HirOperator::BitAnd,
        Operator::FloorDiv => HirOperator::FloorDiv,
    }
}

/// Convert a `ruff_python_ast::CmpOp` into a [`HirCmpOp`].
pub(crate) fn from_cmp_op(op: CmpOp) -> HirCmpOp {
    match op {
        CmpOp::Eq => HirCmpOp::Eq,
        CmpOp::NotEq => HirCmpOp::NotEq,
        CmpOp::Lt => HirCmpOp::Lt,
        CmpOp::LtE => HirCmpOp::LtE,
        CmpOp::Gt => HirCmpOp::Gt,
        CmpOp::GtE => HirCmpOp::GtE,
        CmpOp::Is => HirCmpOp::Is,
        CmpOp::IsNot => HirCmpOp::IsNot,
        CmpOp::In => HirCmpOp::In,
        CmpOp::NotIn => HirCmpOp::NotIn,
    }
}

/// Convert a `ruff_python_ast::BoolOp` into a [`HirBoolOp`].
pub(crate) fn from_bool_op(op: BoolOp) -> HirBoolOp {
    match op {
        BoolOp::And => HirBoolOp::And,
        BoolOp::Or => HirBoolOp::Or,
    }
}

/// Convert a `ruff_python_ast::UnaryOp` into a [`HirUnaryOp`].
pub(crate) fn from_unary_op(op: UnaryOp) -> HirUnaryOp {
    match op {
        UnaryOp::Invert => HirUnaryOp::Invert,
        UnaryOp::Not => HirUnaryOp::Not,
        UnaryOp::UAdd => HirUnaryOp::UAdd,
        UnaryOp::USub => HirUnaryOp::USub,
    }
}

/// Convert a `ruff_python_ast::PythonVersion` into a [`HirPythonVersion`].
pub(crate) fn from_python_version(version: PythonVersion) -> HirPythonVersion {
    HirPythonVersion {
        major: version.major,
        minor: version.minor,
    }
}
