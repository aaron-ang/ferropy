//! The arguments of builtin functions and methods, which a call evaluates
//! from expressions and a function value receives already evaluated.

use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::quote;
use ruff_python_ast::{Expr, ExprSlice, Keyword};
use ruff_text_size::{Ranged, TextRange, TextSize};

use super::arguments::KeywordArg;
use super::expr::{self, Typed};
use super::{Emitter, Unsupported, sequence::Sequence};
use crate::{
    analysis::dunder::Dunder,
    hir::resolve::builtins,
    rust_type::{Receivers, RustType},
};

/// An argument of a builtin function or method.
pub(super) enum Operand<'e> {
    Expr(&'e Expr),
    /// A value that is already evaluated, with where the code passes it.
    Value(Typed, TextSize),
    /// A value that is already evaluated from an expression.
    Read(Typed, &'e Expr),
    /// A value from an expression that a temporary holds, so that the code
    /// can read it several times.
    Held(Typed, &'e Expr),
}

impl<'e> Operand<'e> {
    pub(super) fn start(&self) -> TextSize {
        match self {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => expr.start(),
            Operand::Value(_, at) => *at,
        }
    }

    pub(super) fn range(&self) -> TextRange {
        match self {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => expr.range(),
            Operand::Value(_, at) => TextRange::empty(*at),
        }
    }

    pub(super) fn is_none_literal(&self) -> bool {
        matches!(self, Operand::Expr(Expr::NoneLiteral(_)))
    }

    pub(super) fn is_name(&self) -> bool {
        matches!(self, Operand::Expr(Expr::Name(_)))
    }

    pub(super) fn is_attribute(&self) -> bool {
        matches!(self, Operand::Expr(expr) if expr.is_attribute_expr())
    }

    pub(super) fn is_starred(&self) -> bool {
        matches!(self, Operand::Expr(expr) if expr.is_starred_expr())
    }

    pub(super) fn string_literal(&self) -> Option<&'e str> {
        let Operand::Expr(Expr::StringLiteral(literal)) = self else {
            return None;
        };
        Some(literal.value.to_str())
    }

    pub(super) fn starred_inner(&self) -> Option<Operand<'e>> {
        let Operand::Expr(Expr::Starred(starred)) = self else {
            return None;
        };
        Some(Operand::Expr(starred.value.as_ref()))
    }

    pub(super) fn signed_literal(&self) -> Option<i64> {
        let (Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr)) = self else {
            return None;
        };
        builtins::signed_literal(expr)
    }

    pub(super) fn source_range(&self) -> Option<TextRange> {
        match self {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => {
                Some(expr.range())
            }
            Operand::Value(..) => None,
        }
    }
}

pub(super) fn slice_bounds(slice: &ExprSlice) -> [Option<Operand<'_>>; 3] {
    [&slice.lower, &slice.upper, &slice.step].map(|bound| bound.as_deref().map(Operand::Expr))
}

pub(super) fn positional_args(args: &[Expr]) -> Vec<Operand<'_>> {
    args.iter().map(Operand::Expr).collect()
}

pub(super) fn keyword_args(keywords: &[Keyword]) -> Vec<KeywordArg<'_>> {
    keywords
        .iter()
        .map(|keyword| KeywordArg {
            name: keyword.arg.as_deref(),
            start: keyword.start(),
            value: Operand::Expr(&keyword.value),
        })
        .collect()
}

impl Emitter<'_, '_> {
    pub(super) fn operand_type(&self, operand: &Operand) -> Result<RustType> {
        match operand {
            Operand::Expr(expr) => self.ty(*expr),
            Operand::Value((_, ty), _) | Operand::Read((_, ty), _) | Operand::Held((_, ty), _) => {
                Ok(*ty)
            }
        }
    }

    pub(super) fn borrowed_operand(&mut self, operand: &Operand) -> Result<Typed> {
        match operand {
            Operand::Expr(expr) => self.borrowed(expr),
            Operand::Value(value, _) | Operand::Read(value, _) | Operand::Held(value, _) => {
                Ok(value.clone())
            }
        }
    }

    pub(super) fn value_operand(&mut self, operand: &Operand) -> Result<Typed> {
        match operand {
            Operand::Expr(expr) => self.expr(expr),
            Operand::Value(value, _) | Operand::Read(value, _) => Ok(value.clone()),
            Operand::Held((code, ty), _) if ty.is_copy() => Ok((code.clone(), *ty)),
            Operand::Held((code, ty), _) => Ok((quote!(#code.clone()), *ty)),
        }
    }

    // The type of the items of a list or dict operand. A value that no
    // expression types has items of any kind.
    pub(super) fn item_operand_type(
        &self,
        operand: &Operand,
        container: RustType,
    ) -> Result<RustType> {
        match operand {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => {
                self.mutable_item_type(expr, container)
            }
            Operand::Value(..) => Ok(RustType::Value),
        }
    }

    pub(super) fn tagged_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        match operand {
            Operand::Expr(expr) => self.tagged(expr),
            Operand::Held((code, ty), _) if ty.is_tagged() => Ok(code.clone()),
            _ => self.boxed_operand(operand),
        }
    }

    pub(super) fn boxed_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        match operand {
            Operand::Expr(expr) => self.boxed(expr),
            _ => Ok(expr::boxed(self.value_operand(operand)?)),
        }
    }

    pub(super) fn expected_operand(
        &mut self,
        operand: &Operand,
        target: RustType,
    ) -> Result<TokenStream> {
        if let Operand::Expr(expr) = operand {
            self.expected(expr, target)
        } else {
            let value = self.value_operand(operand)?;
            self.converted(value, target, operand.start())
        }
    }

    pub(super) fn string_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let (value, ty) = self.borrowed_operand(operand)?;
        if ty != RustType::String {
            bail!("{}: expected a string", self.location(operand.start()));
        }
        Ok(value)
    }

    pub(super) fn numeric_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        self.expected_operand(operand, RustType::Number)
    }

    // An integer argument that a call converts after it evaluates the others,
    // so an object's `__index__` runs where the argument is the last one.
    pub(super) fn integer_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        if self.converts_index(self.operand_type(operand)?) {
            let object = self.value_operand(operand)?;
            return self.object_index(operand.range(), object);
        }
        self.expected_operand(operand, RustType::Int)
    }

    pub(super) fn index_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        if matches!(operand, Operand::Expr(_)) {
            self.index(operand)
        } else {
            let value = self.integer_operand(operand)?;
            Ok(quote!(&{ #value }))
        }
    }

    // Reject a builtin as a function value that receives a value of any type
    // when a class of the program defines `dunder`, since the runtime does not
    // call the method. The strict gate checks the argument of a direct call.
    pub(super) fn check_unknown_object(&self, operand: &Operand, dunder: Dunder) -> Result<()> {
        if matches!(operand, Operand::Value((_, ty), _) if ty.is_tagged()) && self.defines(dunder) {
            return Err(Unsupported::operation(
                &operand.range(),
                format!(
                    "a builtin as a function value that can receive an object with a `{dunder}`"
                ),
            ));
        }
        Ok(())
    }

    // Report whether a class of the program defines `dunder`.
    pub(super) fn defines(&self, dunder: Dunder) -> bool {
        (0..self.classes.entries.len())
            .any(|class| self.classes.method_owner(class, dunder).is_some())
    }

    // As `check_unknown_object`, for an argument that converts to a `float`.
    pub(super) fn check_unknown_float(&self, operand: &Operand) -> Result<()> {
        self.check_unknown_object(operand, Dunder::Float)?;
        self.check_unknown_object(operand, Dunder::Index)
    }

    pub(super) fn source_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        match operand {
            Operand::Expr(expr) => self.direct_source(expr),
            Operand::Read(_, expr) | Operand::Held(_, expr) => {
                let value = self.value_operand(operand)?;
                self.source_of(value, expr.range(), Some(self.python_type(*expr)))
            }
            Operand::Value(value, at) => self.source_of(value.clone(), TextRange::empty(*at), None),
        }
    }

    pub(super) fn stored_operand(&self, operand: &Operand) -> Option<(TokenStream, RustType)> {
        let Operand::Expr(Expr::Name(name)) = operand else {
            return None;
        };
        self.stored(name)
    }

    pub(super) fn observed_operand(&mut self, operand: &Operand) -> Result<Typed> {
        match operand {
            Operand::Expr(expr) if expr.is_attribute_expr() => self.observed(expr),
            _ => self.borrowed_operand(operand),
        }
    }

    pub(super) fn hold_non_literal_operand(
        &mut self,
        setup: &mut Sequence,
        name: &str,
        operand: &mut Operand<'_>,
    ) -> Result<()> {
        if let Operand::Expr(expr) = *operand
            && !expr.is_literal_expr()
        {
            let (code, ty) = self.expr(expr)?;
            let held = setup.bind(name, code);
            *operand = Operand::Held((held, ty), expr);
        }
        Ok(())
    }

    pub(super) fn operand_python_type(&self, operand: &Operand) -> Option<String> {
        match operand {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => {
                Some(self.python_type(*expr))
            }
            Operand::Value(..) => None,
        }
    }

    pub(super) fn iterable_source_operand(
        &mut self,
        operand: &Operand,
        name: &Ident,
        stored: bool,
    ) -> Result<(TokenStream, TokenStream)> {
        if let Operand::Expr(expr) = operand {
            return self.iterable_source(expr, name, stored);
        }
        let value = self.value_operand(operand)?;
        let python = self.operand_python_type(operand);
        let source = self.source_of((quote!(#name), value.1), operand.range(), python)?;
        Ok((value.0, source))
    }

    pub(super) fn object_receivers_operand(
        &mut self,
        operand: &Operand,
    ) -> Result<(TokenStream, Receivers)> {
        if let Operand::Expr(expr) = operand {
            return self.object_receivers(expr);
        }
        let (code, ty) = self.borrowed_operand(operand)?;
        let Some(receivers) = ty.receivers() else {
            bail!("{}: expected object", self.location(operand.start()));
        };
        Ok((code, receivers))
    }

    pub(super) fn operand_elements(&mut self, operands: &[Operand]) -> Result<TokenStream> {
        if !operands.iter().any(Operand::is_starred) {
            let values = operands
                .iter()
                .map(|operand| self.boxed_operand(operand))
                .collect::<Result<Vec<_>>>()?;
            return Ok(quote!(vec![#(#values),*]));
        }
        let mut steps = Vec::new();
        for operand in operands {
            if let Some(inner) = operand.starred_inner() {
                let iterable = self.starred(&inner)?;
                steps.push(quote!(values.extend(#iterable.starred()?);));
            } else {
                let value = self.boxed_operand(operand)?;
                steps.push(quote!(values.push(#value);));
            }
        }
        Ok(quote!({
            let mut values = Vec::new();
            #(#steps)*
            values
        }))
    }

    pub(super) fn read_int_name_operand(&mut self, operand: &Operand) -> Result<Option<TokenStream>> {
        let Operand::Expr(Expr::Name(name)) = operand else {
            return Ok(None);
        };
        let (value, ty) = self.read(name, false)?;
        Ok((ty == RustType::Int).then_some(value))
    }

    pub(super) fn iterable_operand(&mut self, operand: &Operand) -> Result<Typed> {
        if let Operand::Expr(expr) = operand {
            self.iterable(expr)
        } else {
            self.value_operand(operand)
        }
    }

    pub(super) fn item_type_operand(&self, operand: &Operand) -> RustType {
        match operand {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => {
                self.item_type(expr)
            }
            Operand::Value(..) => RustType::Value,
        }
    }
}
