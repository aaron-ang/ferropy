//! The arguments of builtin functions and methods, which a call evaluates
//! from expressions and a function value receives already evaluated.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::Expr;
use ruff_text_size::{Ranged, TextRange, TextSize};

use super::expr::{self, Typed};
use super::{Emitter, Unsupported, sets};
use crate::{analysis::dunder::Dunder, rust_type::RustType};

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

impl Operand<'_> {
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

    // The separator of `str.split`, where `None` splits on whitespace.
    pub(super) fn separator_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let (value, ty) = self.borrowed_operand(operand)?;
        Ok(match ty {
            RustType::String => quote!(Some(&#value)),
            RustType::Optional(RustType::String) => quote!(#value.as_deref()),
            RustType::None => expr::discard(&value, quote!(None)),
            _ => bail!("{}: expected a separator", self.location(operand.start())),
        })
    }

    // An integer argument that a call converts after it evaluates the others,
    // so an object's `__index__` runs where the argument is the last one.
    pub(super) fn integer_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        if self.has_index(self.operand_type(operand)?) {
            let object = self.value_operand(operand)?;
            return self.object_index(operand.range(), object);
        }
        self.check_unknown_object(operand, Dunder::Index)?;
        self.expected_operand(operand, RustType::Int)
    }

    pub(super) fn index_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        if let Operand::Expr(expr) = operand {
            self.index(expr)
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
            return Err(Unsupported::error(
                &operand.range(),
                "unsupported-operation",
                format!(
                    "a builtin as a function value that can receive an object with a `{dunder}`"
                ),
                false,
            ));
        }
        Ok(())
    }

    // Report whether a class of the program defines `dunder`.
    pub(super) fn defines(&self, dunder: Dunder) -> bool {
        (0..self.classes.entries.len()).any(|class| self.classes.defined(class, dunder).is_some())
    }

    // As `check_unknown_object`, for an argument that converts to a `float`.
    pub(super) fn check_unknown_float(&self, operand: &Operand) -> Result<()> {
        self.check_unknown_object(operand, Dunder::Float)?;
        self.check_unknown_object(operand, Dunder::Index)
    }

    pub(super) fn source_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        match operand {
            Operand::Expr(expr) => self.source(expr),
            Operand::Read(_, expr) | Operand::Held(_, expr) => {
                let value = self.value_operand(operand)?;
                let value = expr::started(value, self.shared.next_method);
                sets::typed_source(value, expr.range(), Some(self.python_type(*expr)))
            }
            Operand::Value(value, at) => {
                sets::typed_source(value.clone(), TextRange::empty(*at), None)
            }
        }
    }
}
