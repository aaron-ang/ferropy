//! Frontend-independent declaration HIR for lowered Python programs.

use std::ops::Range;

use crate::body::HirBody;
use crate::handles::{ClassDefHandle, ExprHandle, FunctionDefHandle, StmtHandle};
use crate::query::{Admitted, Role};
use crate::rust_type::RustType;
use crate::span::Span;

/// Supported C ABI scalar type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scalar {
    Float,
    Bool,
    Int,
    Str,
}

/// A builtin C ABI annotation, or one of them with `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbiType {
    pub scalar: Scalar,
    pub optional: bool,
}

/// Lowered declaration tables for an entire Python program.
#[derive(Clone, Debug)]
pub struct HirProgram {
    pub modules: Vec<HirModule>,
    pub classes: Vec<HirClass>,
    pub exports: Vec<HirExport>,
}

/// Lowered declaration tables for a single Python module.
#[derive(Clone, Debug)]
pub struct HirModule {
    pub name: String,
    pub cyclic: bool,
    /// Reachable top-level statements in source order.
    pub reachable: Vec<StmtHandle>,
    /// Lowered structured body HIR for top-level module execution.
    pub body: HirBody,
    /// Module-scope functions (top-level and in top-level blocks), in source order.
    pub functions: Vec<HirFunction>,
    /// Indices into [`HirProgram::classes`] for module-level classes, in source order.
    pub classes: Vec<usize>,
    /// Indices into [`HirProgram::classes`] for function-local classes.
    pub local_classes: Vec<usize>,
    /// Module-level global bindings and `Final` constants, in source order.
    pub globals: Vec<HirGlobal>,
}

/// Execution kind of a lowered function or method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirFunctionKind {
    Sync,
    Async { resists_exit: bool },
    Generator,
    AsyncGenerator,
}

impl HirFunctionKind {
    #[must_use]
    pub fn is_async(self) -> bool {
        matches!(self, Self::Async { .. } | Self::AsyncGenerator)
    }

    #[must_use]
    pub fn yields(self) -> bool {
        matches!(self, Self::Generator | Self::AsyncGenerator)
    }

    #[must_use]
    pub fn coroutine_resists_exit(self) -> Option<bool> {
        match self {
            Self::Async { resists_exit } => Some(resists_exit),
            _ => None,
        }
    }
}

/// How a call can pass a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirParameterKind {
    PositionalOnly,
    Positional,
    KeywordOnly,
    /// `*args`, which holds the other positional arguments.
    Variadic,
    /// `**kwargs`, which holds the other keyword arguments.
    Keywords,
}

impl HirParameterKind {
    #[must_use]
    pub fn is_variadic(self) -> bool {
        matches!(self, Self::Variadic | Self::Keywords)
    }
}

/// Classification of a lowered Python class declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirClassRole {
    Plain,
    Dataclass { frozen: bool, slots: bool },
    Enum,
    Exception,
    Metaclass,
}

/// A compile-time constant literal for a `Final` module global.
#[derive(Clone, Debug, PartialEq)]
pub enum HirLiteral {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
}

/// A lowered parameter of a function or method.
#[derive(Clone, Debug)]
pub struct HirParameter {
    pub name: String,
    pub kind: HirParameterKind,
    /// Lowered parameter type from its annotation, if annotated and supported.
    pub ty: Option<RustType>,
    /// Extra runtime check required by the annotation, if any.
    pub admitted: Option<Admitted>,
    pub annotation: Option<ExprHandle>,
    pub default: Option<ExprHandle>,
    /// Whether this is the implicit `self` / `cls` parameter of a method.
    pub is_implicit: bool,
}

/// A lowered return specification of a function or method.
#[derive(Clone, Debug)]
pub struct HirReturn {
    /// Lowered return type from its annotation, if annotated and supported.
    pub ty: Option<RustType>,
    pub annotation: Option<ExprHandle>,
}

/// A lowered function or method declaration.
#[derive(Clone, Debug)]
pub struct HirFunction {
    pub name: String,
    /// Unique key in the module's function table (e.g. `foo`, `C.m`, `f.<locals>.g`).
    pub key: String,
    /// Statement index in [`HirModule::reachable`] for top-level functions.
    pub stmt_index: Option<usize>,
    /// Whether the `def` lives inside a nested block (`if`, `try`, etc.).
    pub block: bool,
    pub kind: HirFunctionKind,
    pub role: Option<Role>,
    pub decorated: bool,
    pub exported: bool,
    pub params: Vec<HirParameter>,
    pub returns: HirReturn,
    /// Functions defined directly or in blocks inside this function's body.
    pub nested: Vec<HirFunction>,
    /// Lowered structured body HIR for this function.
    pub body: HirBody,
    /// Original AST node handle, retained for signature/diagnostic metadata.
    pub def: FunctionDefHandle,
}

/// A lowered class field declaration (dataclass field or annotated class attribute).
#[derive(Clone, Debug)]
pub struct HirField {
    pub name: String,
    pub ty: Option<RustType>,
    pub keyword_only: bool,
    pub has_default: bool,
    pub annotation: Option<ExprHandle>,
}

/// A lowered class declaration.
#[derive(Clone, Debug)]
pub struct HirClass {
    pub index: usize,
    pub name: String,
    pub key: String,
    pub stmt_index: Option<usize>,
    pub role: HirClassRole,
    /// Program class indices in this class's direct bases.
    pub base_classes: Vec<usize>,
    /// Built-in exception bases, if any.
    pub exception_bases: Vec<&'static str>,
    /// Lowered fields (dataclass fields or declared class attributes).
    pub fields: Vec<HirField>,
    /// Methods declared in the class body, in source order (excluding `@overload` stubs).
    pub methods: Vec<HirFunction>,
    /// Original AST node handle for the class declaration.
    pub statement: ClassDefHandle,
}

/// A module-level global binding or `Final` constant.
#[derive(Clone, Debug)]
pub struct HirGlobal {
    pub name: String,
    pub ty: Option<RustType>,
    pub is_final: bool,
    pub literal: Option<HirLiteral>,
    pub stmt_index: usize,
    pub stmt: StmtHandle,
}

/// A lowered parameter of an exported library / C ABI function.
#[derive(Clone, Debug)]
pub struct HirExportParam {
    pub name: String,
    pub kind: HirParameterKind,
    pub annotation: Option<ExprHandle>,
    pub default: Option<ExprHandle>,
    /// Whether `default` is a literal `None` expression.
    pub default_is_none_literal: bool,
    pub c_abi_type: Option<AbiType>,
}

/// A lowered library / C ABI export entry from the entry module.
#[derive(Clone, Debug)]
pub struct HirExport {
    /// 0-based position among exports, used to name C ABI default getters.
    pub position: usize,
    pub name: String,
    /// Source span of the exported function's identifier.
    pub name_range: Span,
    pub symbol: String,
    /// Dedented Python docstring extracted from the function body.
    pub doc: String,
    /// Byte range of the function header (`def ... -> ...`) in the entry module source.
    pub header_range: Range<usize>,
    pub has_variadic: bool,
    pub params: Vec<HirExportParam>,
    pub returns_annotation: Option<ExprHandle>,
    pub c_abi_return: Option<AbiType>,
    pub def: FunctionDefHandle,
}

impl HirExport {
    /// Iterate over all parameters other than `*args` and `**kwargs`.
    pub fn non_variadic_params(&self) -> impl Iterator<Item = &HirExportParam> {
        self.params.iter().filter(|param| !param.kind.is_variadic())
    }
}

/// The key of a function in the body of `class`, whose signature the class's
/// module holds. Each accessor of a property has its own.
#[must_use]
pub fn method_key(class: &str, name: &str, role: Role) -> String {
    match role {
        Role::Setter => format!("{class}.{name}.setter"),
        Role::Deleter => format!("{class}.{name}.deleter"),
        _ => format!("{class}.{name}"),
    }
}

/// The key of a function defined in the function with key `outer`, which no
/// Python name can spell.
#[must_use]
pub fn nested_key(outer: &str, name: &str) -> String {
    format!("{outer}.<locals>.{name}")
}

/// Lower a parameter type that outlives the call (default, generator, coroutine).
#[must_use]
pub fn held_type(ty: RustType) -> RustType {
    match ty {
        RustType::Callable(_) => RustType::Function,
        other => other,
    }
}
