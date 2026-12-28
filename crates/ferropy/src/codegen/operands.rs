//! The arguments of builtin functions and methods, which a call evaluates
//! from expressions and a function value receives already evaluated.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::Expr;
use ruff_text_size::{Ranged, TextRange, TextSize};

use super::expr::{self, Typed};
use super::{Emitter, sets};
use crate::rust_type::RustType;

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
            Operand::Held((code, RustType::Value), _) => Ok(code.clone()),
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
        if let Operand::Expr(expr) = operand
            && self.has_index(self.ty(*expr)?)
        {
            let object = self.expr(expr)?;
            return self.object_index(expr.range(), object);
        }
        self.expected_operand(operand, RustType::Int)
    }

    pub(super) fn index_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        if let Operand::Expr(expr) = operand {
            self.index(expr)
        } else {
            let value = self.expected_operand(operand, RustType::Int)?;
            Ok(quote!(&#value))
        }
    }

    pub(super) fn source_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        match operand {
            Operand::Expr(expr) => self.source(expr),
            Operand::Read(_, expr) | Operand::Held(_, expr) => {
                let value = self.value_operand(operand)?;
                sets::typed_source(value, expr.range(), Some(self.python_type(expr)))
            }
            Operand::Value(value, at) => {
                sets::typed_source(value.clone(), TextRange::empty(*at), None)
            }
        }
    }
}
