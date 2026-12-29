//! The temporaries that keep operands in the order that Python evaluates them,
//! where the Rust code reads them in another order, reads them twice, or
//! converts one of them only after the others have run.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::Expr;

use super::{Emitter, expr::Typed, stmt};

/// Statements that run in order before the code that reads their results.
#[derive(Default)]
pub(super) struct Sequence(TokenStream);

impl Sequence {
    /// Evaluate `code` now, and return the temporary `name` that holds it.
    pub(super) fn bind(&mut self, name: &str, code: TokenStream) -> TokenStream {
        let (name, code) = (format_ident!("{name}"), stmt::ungroup(code));
        self.0.extend(quote!(let #name = #code;));
        quote!(#name)
    }

    pub(super) fn run(&mut self, statements: TokenStream) {
        self.0.extend(statements);
    }

    /// Run the statements of `other` after these.
    pub(super) fn append(&mut self, other: Self) {
        self.run(other.0);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `code`, after the statements in a block of their own.
    pub(super) fn block(self, code: TokenStream) -> TokenStream {
        let statements = self.0;
        if statements.is_empty() {
            code
        } else {
            quote!({ #statements #code })
        }
    }

    /// `code` as an operand, after the statements. Parentheses keep a block at
    /// the start of a statement from ending it.
    pub(super) fn value(self, code: TokenStream) -> TokenStream {
        if self.is_empty() {
            code
        } else {
            let block = self.block(code);
            quote!((#block))
        }
    }
}

impl Emitter<'_, '_> {
    /// Evaluate `expr`, whose code is `code`, before the operands after it.
    /// Reading a stable operand in place later gives the same value.
    pub(super) fn hold_code(
        &self,
        sequence: &mut Sequence,
        name: &str,
        expr: &Expr,
        code: TokenStream,
    ) -> TokenStream {
        if self.stable(expr) {
            code
        } else {
            sequence.bind(name, code)
        }
    }

    /// Hold an operand with its type.
    pub(super) fn hold_operand(
        &self,
        sequence: &mut Sequence,
        name: &str,
        expr: &Expr,
        (code, ty): Typed,
    ) -> Typed {
        (self.hold_code(sequence, name, expr, code), ty)
    }
}
