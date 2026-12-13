//! Collect signatures before emitting bodies so recursive calls can resolve.

use anyhow::{Result, anyhow, bail};
use ruff_python_ast::StmtFunctionDef;
use ruff_text_size::Ranged;

use super::{Emitter, Signature, stmt};
use crate::rust_type::RustType;

// An int parameter can receive a bool. An annotation never coerces the argument.
fn boundary(ty: RustType) -> RustType {
    match ty {
        RustType::Int | RustType::F64 | RustType::Complex => RustType::Number,
        other => other,
    }
}

impl Emitter<'_> {
    pub(super) fn declare(&mut self, def: &StmtFunctionDef) -> Result<()> {
        let args = &def.parameters;
        if def.is_async
            || !def.decorator_list.is_empty()
            || def.type_params.is_some()
            || args.vararg.is_some()
            || args.kwarg.is_some()
            || !args.kwonlyargs.is_empty()
        {
            bail!(
                "{}: unsupported function signature",
                self.location(def.start())
            );
        }
        let mut params = Vec::new();
        for param in args.iter_non_variadic_params() {
            if param.default.is_some() {
                bail!(
                    "{}: default arguments are unsupported",
                    self.location(param.start())
                );
            }
            let annotation = param.parameter.annotation.as_deref().ok_or_else(|| {
                anyhow!("{}: unannotated parameter", self.location(param.start()))
            })?;
            params.push(boundary(self.ty(annotation)?));
        }
        let annotation = def
            .returns
            .as_deref()
            .ok_or_else(|| anyhow!("{}: unannotated return", self.location(def.start())))?;
        let signature = Signature {
            id: format!("f{}", self.functions.len()),
            params,
            returns: boundary(self.ty(annotation)?),
        };
        if self
            .functions
            .insert(def.name.to_string(), signature)
            .is_some()
        {
            bail!("{}: duplicate function", self.location(def.start()));
        }
        Ok(())
    }

    pub(super) fn function(&mut self, def: &StmtFunctionDef) -> Result<()> {
        let sig = self.functions[def.name.as_str()].clone();
        for (param, &ty) in def.parameters.iter_non_variadic_params().zip(&sig.params) {
            self.bind_parameter(param.name().as_str(), ty);
        }
        self.returns = Some(sig.returns);
        let start = self.output.len();
        self.block(&def.body)?;
        if !stmt::always_returns(&def.body) {
            if sig.returns == RustType::None {
                self.line("    Ok(())");
            } else {
                // ty can prove more paths unreachable than rustc can.
                self.line("    unreachable!(\"ty ruled out implicit return\")");
            }
        }
        let args = def
            .parameters
            .iter_non_variadic_params()
            .map(|p| self.locals[p.name().as_str()].declaration())
            .collect::<Vec<_>>()
            .join(", ");
        let header = format!(
            "fn {}({args}) -> rt::Result<{}> {{",
            sig.id,
            sig.returns.as_rust()
        );
        self.finish_scope(start, &header, sig.params.len());
        self.returns = None;
        Ok(())
    }
}
