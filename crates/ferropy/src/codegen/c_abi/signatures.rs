use ruff_text_size::{Ranged, TextRange, TextSize};

use crate::codegen::{defaults::takes_given, operands::Operand};
use crate::diagnostics::Report;
use crate::hir::decl::{HirExport, HirProgram};
use crate::hir::nodes::ExprNode;
use crate::hir::resolve::File;
pub(super) use crate::hir::resolve::c_abi::{AbiType as Type, Scalar};
use crate::program::Program;
use crate::syntax;

const UNSUPPORTED_ANNOTATION: &str = "a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None`";

pub(super) struct Function<'a> {
    pub(super) export: &'a HirExport<'a>,
    pub(super) parameters: Vec<Type>,
    /// Whether each parameter has a flag that says if the caller gives it.
    pub(super) given: Vec<bool>,
    pub(super) returns: Type,
}

pub(super) fn check<'a>(
    program: &'a Program,
    hir: Option<&'a HirProgram<'a>>,
    report: &mut Report,
) -> Vec<Function<'a>> {
    let module = &program.modules[0];
    let Some(hir) = hir else {
        return Vec::new();
    };
    if !module.parsed.has_valid_syntax() {
        return Vec::new();
    }
    let file = module.model.file();
    if !portable_name(&module.name) || module.name.ends_with('_') {
        reject(
            report,
            file,
            TextRange::empty(TextSize::ZERO),
            "a C ABI module name that is not a portable C identifier",
        );
    }
    let mut functions = Vec::new();
    let mut strings = false;
    for export in &hir.exports {
        strings |= export
            .c_abi_return
            .is_some_and(|ty: Type| ty.scalar == Scalar::Str);
        if let Some(function) = check_export(export, file, report) {
            functions.push(function);
        }
    }
    if hir.exports.is_empty() {
        reject(
            report,
            file,
            TextRange::empty(TextSize::ZERO),
            "a C ABI module without exported functions",
        );
    }
    if strings {
        for export in &hir.exports {
            if export.name == "take_string" {
                reject(
                    report,
                    file,
                    export.def.name.range(),
                    "a C ABI export named `take_string` in a module that exports a `str` result",
                );
            }
        }
    }
    functions
}

fn check_export<'a>(
    export: &'a HirExport<'a>,
    file: File,
    report: &mut Report,
) -> Option<Function<'a>> {
    if !portable_name(&export.name) {
        reject(
            report,
            file,
            export.def.name.range(),
            "a C ABI export name that is not a portable C identifier",
        );
    }
    if export.has_variadic {
        reject(
            report,
            file,
            export.def.name.range(),
            "a C ABI export with a `*args` or `**kwargs` parameter",
        );
    }
    let parameters: Vec<_> = export
        .non_variadic_params()
        .map(|parameter| {
            if let Some(annotation) = parameter.annotation
                && parameter.c_abi_type.is_none()
            {
                reject(report, file, annotation.range(), UNSUPPORTED_ANNOTATION);
            }
            parameter.c_abi_type
        })
        .collect();
    let parameters: Option<Vec<_>> = parameters.into_iter().collect();
    if let Some(annotation) = export.returns_annotation
        && export.c_abi_return.is_none()
    {
        reject(report, file, annotation.range(), UNSUPPORTED_ANNOTATION);
    }
    let (Some(parameters), Some(returns)) = (parameters, export.c_abi_return) else {
        return None;
    };
    let given = export
        .non_variadic_params()
        .zip(&parameters)
        .map(|(parameter, ty)| {
            takes_given(
                parameter
                    .default
                    .map(|expr| Operand::Expr(ExprNode::from_ast(expr)))
                    .as_ref(),
                ty.optional,
            )
        })
        .collect();
    Some(Function {
        export,
        parameters,
        given,
        returns,
    })
}

fn reject(report: &mut Report, file: File, range: TextRange, construct: &str) {
    report.add(
        file,
        range,
        "unsupported-syntax",
        syntax::Unsupported::new(construct.to_owned(), false).message(),
    );
}

fn portable_name(name: &str) -> bool {
    // C++ reserves every identifier containing a double underscore.
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.contains("__")
}
