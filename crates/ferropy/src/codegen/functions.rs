//! Collect signatures before emitting bodies so recursive calls can resolve.

use anyhow::{Result, anyhow, bail};
use ruff_python_ast::{Expr, StmtFunctionDef, UnaryOp};
use ruff_text_size::Ranged;
use ty_python_semantic::{HasType, types::Type};

use super::{Emitter, Signature, expr, stmt};
use crate::rust_type::RustType;

// An int parameter can receive a bool. An annotation never coerces the argument.
fn boundary(ty: RustType) -> RustType {
    match ty {
        RustType::Int | RustType::F64 | RustType::Complex => RustType::Number,
        RustType::Optional(inner) => boundary(*inner).optional(),
        other => other,
    }
}

// A literal constant evaluates to an equal value every time, so a call can
// fill it in instead of keeping the value Python built at definition time.
fn constant(expr: &Expr) -> bool {
    match expr {
        Expr::NoneLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::StringLiteral(_)
        | Expr::BooleanLiteral(_) => true,
        Expr::UnaryOp(unary) => {
            matches!(unary.op, UnaryOp::USub | UnaryOp::UAdd)
                && matches!(*unary.operand, Expr::NumberLiteral(_))
        }
        _ => false,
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
        let mut defaults = Vec::new();
        for param in args.iter_non_variadic_params() {
            let annotation = param.parameter.annotation.as_deref().ok_or_else(|| {
                anyhow!("{}: unannotated parameter", self.location(param.start()))
            })?;
            let ty = boundary(self.ty(annotation)?);
            let default = match param.default.as_deref() {
                Some(default) if constant(default) => Some(self.expected(default, ty)?),
                Some(default) => bail!(
                    "{}: only literal constant defaults are supported",
                    self.location(default.start())
                ),
                None => None,
            };
            params.push(ty);
            defaults.push(default);
        }
        let annotation = def
            .returns
            .as_deref()
            .ok_or_else(|| anyhow!("{}: unannotated return", self.location(def.start())))?;
        let signature = Signature {
            id: format!("f{}", self.functions.len()),
            params,
            defaults,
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

    // A tagged return type joins any union, so check ty's type for `None`.
    fn returns_none(&self, def: &StmtFunctionDef) -> bool {
        let db = self.model.db();
        let Some(ty) = def
            .returns
            .as_deref()
            .and_then(|annotation| annotation.inferred_type(&self.model))
        else {
            return false;
        };
        match ty {
            Type::Union(union) => union.elements(db).iter().any(|item| item.is_none(db)),
            _ => ty.is_none(db),
        }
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
            // Falling off the end returns `None`, when the annotation allows it.
            if let Some(none) = expr::convert(("()".into(), RustType::None), sig.returns)
                .filter(|_| self.returns_none(def))
            {
                self.line(&format!("    Ok({none})"));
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
        let header = format!("fn {}({args}) -> rt::Result<{}> {{", sig.id, sig.returns);
        self.finish_scope(start, &header, sig.params.len());
        self.returns = None;
        Ok(())
    }
}
