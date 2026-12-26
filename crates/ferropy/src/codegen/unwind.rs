//! Route the exceptions, returns and loop exits of a `try` statement's
//! clauses to the code that handles them.
//!
//! The emitter writes every clause as ordinary code inside a labeled block.
//! This pass then rewrites what leaves the block early. In a `'try` block, an
//! exception becomes the block's value. In a `'finally` block, so does a
//! return, a `break` or a `continue` that leaves the block, as an `rt::Exit`.

use std::mem;

use anyhow::{Context, Result, anyhow};
use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::{
    Block, Expr, Item, Label, Lifetime, Macro, Token, parse::Parser, parse_quote,
    punctuated::Punctuated, visit_mut, visit_mut::VisitMut,
};

const TRY: &str = "try";
const FINALLY: &str = "finally";
const LOOP: &str = "l";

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

/// Rewrite the body of a function that holds `try` statements.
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
    // Any other labeled block, which an unlabeled `break` cannot cross.
    Block(Lifetime),
    // A loop, which gets a label once a `break` or `continue` needs one, or
    // the labeled block around it.
    Loop(Option<Lifetime>),
}

#[derive(Default)]
struct Router {
    frames: Vec<Frame>,
    loops: usize,
    error: Option<anyhow::Error>,
}

impl Router {
    fn within(&mut self, frame: Frame, visit: impl FnOnce(&mut Self)) -> Option<Frame> {
        self.frames.push(frame);
        visit(self);
        self.frames.pop()
    }

    // The expression that hands an exception to the innermost clause around
    // it, or `None` where it leaves the function.
    fn raise(&self, exception: &Expr) -> Option<Expr> {
        self.frames.iter().rev().find_map(|frame| match frame {
            Frame::Try(label) => Some(parse_quote!(break #label #exception)),
            Frame::Finally(label) => Some(parse_quote!(break #label rt::Exit::Raise(#exception))),
            Frame::Block(_) | Frame::Loop(_) => None,
        })
    }

    fn leave(&mut self, value: &Expr) -> Option<Expr> {
        if let Expr::Call(call) = value
            && let Expr::Path(path) = call.func.as_ref()
            && let Some(argument) = call.args.first()
        {
            if path.path.is_ident("Err") {
                return self.raise(argument);
            }
            if path.path.is_ident("Ok") {
                return self.frames.iter().rev().find_map(|frame| match frame {
                    Frame::Finally(label) => {
                        Some(parse_quote!(break #label rt::Exit::Return(#argument)))
                    }
                    _ => None,
                });
            }
        }
        if self.raise(value).is_some() {
            self.error.get_or_insert_with(|| {
                anyhow!("internal error: a clause returns neither `Ok` nor `Err`")
            });
        }
        None
    }

    // Send a `break` or `continue` to its loop, through the innermost
    // `finally` clause between them.
    fn exit(&mut self, target: &mut Option<Lifetime>, exit: &Expr) -> Option<Expr> {
        let block =
            |frame: &Frame| matches!(frame, Frame::Block(label) if Some(label) == target.as_ref());
        if self.frames.iter().any(block) {
            return None;
        }
        let mut crossed = false;
        for frame in self.frames.iter_mut().rev() {
            match frame {
                Frame::Finally(label) => return Some(parse_quote!(break #label #exit)),
                Frame::Try(_) | Frame::Block(_) => crossed = true,
                Frame::Loop(label) => {
                    if target.is_some() && target != label {
                        continue;
                    }
                    if crossed && target.is_none() {
                        *target = Some(
                            label
                                .get_or_insert_with(|| {
                                    self.loops += 1;
                                    self::label("loop", self.loops - 1)
                                })
                                .clone(),
                        );
                    }
                    return None;
                }
            }
        }
        None
    }

    // Visit a loop, which can be labeled already, and return its label.
    fn body(&mut self, label: Option<Label>, block: &mut Block) -> Option<Label> {
        let label = label.map(|label| label.name);
        let frame = self.within(Frame::Loop(label), |router| router.visit_block_mut(block));
        match frame {
            Some(Frame::Loop(Some(name))) => Some(Label {
                name,
                colon_token: <Token![:]>::default(),
            }),
            _ => None,
        }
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
                let frame = match name.trim_end_matches(|c: char| c.is_ascii_digit()) {
                    TRY => Frame::Try(label),
                    FINALLY => Frame::Finally(label),
                    LOOP => Frame::Loop(Some(label)),
                    _ => Frame::Block(label),
                };
                self.within(frame, |router| router.visit_block_mut(&mut block.block));
            }
            Expr::Loop(repeat) => {
                repeat.label = self.body(repeat.label.take(), &mut repeat.body);
            }
            Expr::While(repeat) => {
                self.visit_expr_mut(&mut repeat.cond);
                repeat.label = self.body(repeat.label.take(), &mut repeat.body);
            }
            Expr::ForLoop(repeat) => {
                self.visit_expr_mut(&mut repeat.expr);
                repeat.label = self.body(repeat.label.take(), &mut repeat.body);
            }
            Expr::Break(leave) => {
                if let Some(value) = &mut leave.expr {
                    self.visit_expr_mut(value);
                } else if let Some(routed) =
                    self.exit(&mut leave.label, &parse_quote!(rt::Exit::Break))
                {
                    *expr = routed;
                }
            }
            Expr::Continue(leave) => {
                if let Some(routed) = self.exit(&mut leave.label, &parse_quote!(rt::Exit::Continue))
                {
                    *expr = routed;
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
        if self.frames.is_empty() {
            return;
        }
        let arguments = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(mac.tokens.clone());
        match arguments {
            Ok(mut arguments) => {
                for argument in &mut arguments {
                    self.visit_expr_mut(argument);
                }
                mac.tokens = arguments.into_token_stream();
            }
            Err(error) if fallible(mac.tokens.clone()) => {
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
