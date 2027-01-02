//! Route fallible `?` expressions and `return Err(...)` helpers inside `try`
//! and `finally` blocks to their enclosing `'try` or `'finally` label.
//!
//! Statement-level exits (`return`, `break`, `continue`, `raise`) and loop
//! labels needed across `try`/`with`/`finally` blocks are routed directly on
//! [`HirBody`](ferropy_hir::body::HirBody) during emission using
//! [`HirUnwind`](ferropy_hir::unwind::HirUnwind). This pass only rewrites
//! expression-level `?` operators (and any helper `return Err(...)`) inside
//! `'tryN` and `'finallyN` blocks.

use std::mem;

use anyhow::{Context, Result, anyhow};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::{
    Block, Expr, Item, Lifetime, Macro, Token, parse::Parser, parse_quote, punctuated::Punctuated,
    visit_mut, visit_mut::VisitMut,
};

const TRY: &str = "try";
const FINALLY: &str = "finally";
const LOOP: &str = "l";

/// Active control-flow frame tracked on [`Emitter`](super::Emitter) during HIR
/// statement emission so `return`, `break`, `continue`, and `raise` route
/// directly without `syn` post-rewriting.
#[derive(Clone)]
pub(super) enum ActiveFrame {
    Try(Lifetime),
    Finally(Lifetime),
    Loop,
}

pub(super) fn try_label(number: usize) -> Lifetime {
    label(TRY, number)
}

pub(super) fn finally_label(number: usize) -> Lifetime {
    label(FINALLY, number)
}

/// The label of a block that a `break` leaves instead of its loop.
pub(super) fn loop_label(depth: usize) -> Lifetime {
    label(LOOP, depth)
}

pub(super) fn label(name: &str, number: usize) -> Lifetime {
    Lifetime::new(&format!("'{name}{number}"), Span::call_site())
}

/// Rewrite fallible `?` expressions (and any helper `return Err(...)`) inside
/// `'try` / `'finally` blocks of a function that holds `try` statements.
pub(super) fn route(body: &TokenStream) -> Result<TokenStream> {
    let mut block = syn::parse2::<Block>(quote!({ #body }))
        .context("internal error: exception routing received invalid Rust")?;
    let mut router = Router::default();
    router.visit_block_mut(&mut block);
    if let Some(error) = router.error {
        return Err(error);
    }
    let statements = block.stmts;
    Ok(quote!(#(#statements)*))
}

enum Frame {
    Try(Lifetime),
    Finally(Lifetime),
}

#[derive(Default)]
struct Router {
    frames: Vec<Frame>,
    error: Option<anyhow::Error>,
}

impl Router {
    fn within(&mut self, frame: Frame, visit: impl FnOnce(&mut Self)) {
        self.frames.push(frame);
        visit(self);
        self.frames.pop();
    }

    // The expression that hands an exception to the innermost clause around
    // it, or `None` where it leaves the function.
    fn raise(&self, exception: &Expr) -> Option<Expr> {
        self.frames.last().map(|frame| match frame {
            Frame::Try(label) => parse_quote!(break #label #exception),
            Frame::Finally(label) => parse_quote!(break #label rt::Exit::Raise(#exception)),
        })
    }

    fn leave(&mut self, value: &Expr) -> Option<Expr> {
        if let Expr::Call(call) = value
            && let Expr::Path(path) = call.func.as_ref()
            && let Some(argument) = call.args.first()
            && path.path.is_ident("Err")
        {
            return self.raise(argument);
        }
        None
    }
}

impl VisitMut for Router {
    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Closure(closure) => {
                let frames = mem::take(&mut self.frames);
                visit_mut::visit_expr_closure_mut(self, closure);
                self.frames = frames;
            }
            Expr::Block(block) if let Some(label) = &block.label => {
                let label = label.name.clone();
                let name = label.ident.to_string();
                match name.trim_end_matches(|c: char| c.is_ascii_digit()) {
                    TRY => self.within(Frame::Try(label), |router| {
                        router.visit_block_mut(&mut block.block);
                    }),
                    FINALLY => self.within(Frame::Finally(label), |router| {
                        router.visit_block_mut(&mut block.block);
                    }),
                    _ => visit_mut::visit_block_mut(self, &mut block.block),
                }
            }
            Expr::Return(leave) => {
                if let Some(value) = &mut leave.expr {
                    self.visit_expr_mut(value);
                    if let Some(routed) = self.leave(value) {
                        *expr = routed;
                    }
                }
            }
            Expr::Try(fallible) => {
                self.visit_expr_mut(&mut fallible.expr);
                if let Some(raise) = self.raise(&parse_quote!(error)) {
                    let result = &fallible.expr;
                    *expr = parse_quote!(match #result {
                        Ok(value) => value,
                        Err(error) => #raise,
                    });
                }
            }
            _ => visit_mut::visit_expr_mut(self, expr),
        }
    }

    fn visit_item_mut(&mut self, item: &mut Item) {
        let frames = mem::take(&mut self.frames);
        visit_mut::visit_item_mut(self, item);
        self.frames = frames;
    }

    fn visit_macro_mut(&mut self, mac: &mut Macro) {
        let arguments = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(mac.tokens.clone());
        match arguments {
            Ok(mut arguments) => {
                for argument in &mut arguments {
                    self.visit_expr_mut(argument);
                }
                mac.tokens = arguments.into_token_stream();
            }
            Err(error) if !self.frames.is_empty() && fallible(mac.tokens.clone()) => {
                self.error.get_or_insert_with(|| {
                    anyhow!("internal error: exception routing met an unknown macro: {error}")
                });
            }
            Err(_) => {}
        }
    }
}

fn fallible(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Group(group) => fallible(group.stream()),
        TokenTree::Punct(punct) => punct.as_char() == '?',
        _ => false,
    })
}
