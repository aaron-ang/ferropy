mod signatures;
mod wrappers;

use anyhow::{Context, Result};
use ferropy_hir::Crate;
use quote::quote;

use crate::codegen;
use crate::db::TranspilerDb;
use crate::diagnostics::{OutputFormat, Report};
use crate::emit::{self, Checked};
use crate::hir::resolve::Program;
use crate::hir::resolve::SystemPath;
use crate::hir::span::SpanExt;
use crate::units;

#[doc(hidden)]
pub const SUPPORT: &str = include_str!("c_abi/support.rs.in");

pub(crate) fn emit(
    program: &Program,
    db: &TranspilerDb,
    path: &SystemPath,
    format: OutputFormat,
) -> Result<String> {
    let (code, hir, mut report) = match emit::check(program, db, Crate::CLibrary)? {
        Checked::Accepted(code, hir) => (
            Some(code),
            Some(hir),
            Report::from_ty_all(program.modules.iter().map(|module| &module.model)),
        ),
        Checked::Rejected(mut report, silenced, hir) => {
            if let Some(silenced) = silenced {
                let silenced: Vec<_> = silenced
                    .into_iter()
                    .map(|(module, range)| (module, range.into_text_range()))
                    .collect();
                units::report_strict(program, &mut report, &silenced);
            }
            (None, hir, report)
        }
        // The signatures can name the alias.
        Checked::Endless(report) => {
            let file = program.modules[0].model.file();
            return Err(report.render(db, file, path, format).into());
        }
    };
    let functions = signatures::check(program, hir.as_deref(), &mut report);
    if let Err(report) = report.check() {
        return Err(report
            .render(db, program.modules[0].model.file(), path, format)
            .into());
    }
    let code = code.context("internal error: a rejected C ABI library had no diagnostics")?;
    let support = syn::parse_str::<syn::File>(SUPPORT)
        .context("internal error: invalid C ABI boundary support")?;
    let strings = functions
        .iter()
        .any(|function| function.returns.scalar == signatures::Scalar::Str);
    let wrappers = functions
        .iter()
        .map(|function| wrappers::function(function, strings));
    let take = strings.then(|| wrappers::take_string(&program.modules[0].name));
    codegen::pretty(quote! {
        #code
        mod __ferropy_c_abi {
            #support
            #(#wrappers)*
            #take
        }
    })
    .context("internal error: the C ABI emitter produced invalid Rust")
}

#[cfg(test)]
mod tests;
