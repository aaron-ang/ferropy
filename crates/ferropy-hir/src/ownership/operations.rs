use anyhow::{Context, Result};
use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};
use quote::quote;
use syn::{Block, ExprMacro};

use super::{Analysis, lower};
use crate::span::Span as HirSpan;

const READ: &str = "__ferropy_read";
pub(super) const FORMAT: &str = "__ferropy_format";
pub(super) const ALLOCATE: &str = "__ferropy_allocate";
pub(super) const OWNED: &str = "__ferropy_owned";
pub(super) const ITERATOR: &str = "__ferropy_iterator";

struct Read {
    place: Ident,
    range: HirSpan,
    owned: bool,
}

#[derive(Default)]
pub struct Operations(Vec<Read>);

impl Operations {
    #[must_use]
    pub fn formatted(value: TokenStream) -> TokenStream {
        Self::wrap(FORMAT, value)
    }

    /// Render internal ownership macros into final Rust tokens.
    ///
    /// # Errors
    ///
    /// Returns an error if `tokens` holds a malformed operation.
    pub fn render(tokens: TokenStream) -> Result<TokenStream> {
        Self::default().expand(tokens, &Analysis::default(), &[])
    }

    #[must_use]
    pub fn allocate(value: TokenStream) -> TokenStream {
        Self::wrap(ALLOCATE, value)
    }

    #[must_use]
    pub fn owned(value: TokenStream) -> TokenStream {
        Self::wrap(OWNED, value)
    }

    #[must_use]
    pub fn iterator(value: TokenStream) -> TokenStream {
        Self::wrap(ITERATOR, value)
    }

    fn wrap(kind: &str, value: TokenStream) -> TokenStream {
        let name = Ident::new(kind, Span::call_site());
        let value = Group::new(Delimiter::Parenthesis, value);
        quote!(#name!#value)
    }

    #[must_use]
    pub fn ungroup(value: TokenStream) -> TokenStream {
        let mut tokens = value.clone().into_iter();
        if let (Some(TokenTree::Group(group)), None) = (tokens.next(), tokens.next())
            && group.delimiter() == Delimiter::Parenthesis
            && !group.stream().is_empty()
        {
            return group.stream();
        }
        if let Some((name, inner)) = parse_macro_call(value.clone())
            && name == OWNED
        {
            return Self::owned(Self::ungroup(inner));
        }
        value
    }

    /// Expand `tokens` with every read cloning, to inspect the places they name.
    ///
    /// # Errors
    ///
    /// Fails if `tokens` holds a malformed operation.
    pub fn places(&self, tokens: TokenStream) -> Result<TokenStream> {
        self.expand(tokens, &Analysis::default(), &[])
    }

    #[must_use]
    pub fn consumes(&self, place: &Ident) -> bool {
        self.0.iter().any(|read| read.owned && &read.place == place)
    }

    pub fn read(&mut self, place: Ident, range: HirSpan) -> TokenStream {
        self.record(place, range, true)
    }

    pub fn borrow(&mut self, place: Ident, range: HirSpan) -> TokenStream {
        self.record(place, range, false)
    }

    fn record(&mut self, place: Ident, range: HirSpan, owned: bool) -> TokenStream {
        let index = self.0.len();
        self.0.push(Read {
            place,
            range,
            owned,
        });
        Self::wrap(READ, quote!(#index))
    }

    #[must_use]
    pub fn same_place(&self, left: &TokenStream, right: &TokenStream) -> bool {
        let place = |tokens: &TokenStream| {
            let mut iter = tokens.clone().into_iter();
            match (iter.next(), iter.next(), iter.next(), iter.next()) {
                (Some(TokenTree::Ident(id)), None, None, None) => Some(id),
                (
                    Some(TokenTree::Ident(id)),
                    Some(TokenTree::Punct(bang)),
                    Some(TokenTree::Group(group)),
                    None,
                ) if id == READ && bang.as_char() == '!' => {
                    let (index, _) = self.read_index(group.stream())?;
                    (!self.0[index].owned).then(|| self.0[index].place.clone())
                }
                _ => None,
            }
        };
        matches!((place(left), place(right)), (Some(left), Some(right)) if left == right)
    }

    pub(super) fn is_owned(&self, index: usize) -> bool {
        self.0[index].owned
    }

    /// Analyze ownership for `body` and rewrite read/borrow markers.
    ///
    /// # Errors
    ///
    /// Returns an error if `body` fails to parse as a Rust block or contains
    /// an invalid ownership marker.
    pub fn finish(
        self,
        parameters: &[Ident],
        borrowed: &[Ident],
        body: TokenStream,
        optimize: bool,
    ) -> Result<TokenStream> {
        let analysis = if optimize && self.0.iter().any(|read| read.owned) {
            let block = syn::parse2::<Block>(quote!({ #body }))
                .context("internal error: ownership analysis received invalid Rust")?;
            lower::function(&block, parameters, &self)
                .map_or_else(Analysis::default, |body| Analysis::body(&body))
        } else {
            Analysis::default()
        };
        self.expand(body, &analysis, borrowed)
    }

    pub(super) fn operation(&self, expr: &ExprMacro) -> Option<(usize, HirSpan)> {
        if !expr.mac.path.is_ident(READ) {
            return None;
        }
        self.read_index(expr.mac.tokens.clone())
    }

    fn read_index(&self, tokens: TokenStream) -> Option<(usize, HirSpan)> {
        let mut iter = tokens.into_iter();
        let (Some(TokenTree::Literal(literal)), None) = (iter.next(), iter.next()) else {
            return None;
        };
        let index = literal
            .to_string()
            .trim_end_matches("usize")
            .parse::<usize>()
            .ok()?;
        let read = self.0.get(index)?;
        Some((index, read.range))
    }

    pub(super) fn place(&self, index: usize) -> &Ident {
        &self.0[index].place
    }

    fn expand(
        &self,
        tokens: TokenStream,
        analysis: &Analysis,
        borrowed: &[Ident],
    ) -> Result<TokenStream> {
        let mut output = TokenStream::new();
        let mut tokens = tokens.into_iter().peekable();
        while let Some(token) = tokens.next() {
            if matches!(&token, TokenTree::Ident(id) if id == OWNED || id == ITERATOR || id == ALLOCATE || id == FORMAT)
                && matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '!')
            {
                tokens.next();
                let Some(TokenTree::Group(group)) = tokens.next() else {
                    anyhow::bail!("internal error: invalid owned-value operation");
                };
                output.extend([TokenTree::Group(Group::new(
                    Delimiter::None,
                    self.expand(group.stream(), analysis, borrowed)?,
                ))]);
            } else if matches!(&token, TokenTree::Ident(id) if id == READ)
                && matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '!')
            {
                tokens.next();
                let Some(TokenTree::Group(group)) = tokens.next() else {
                    anyhow::bail!("internal error: incomplete ownership operation");
                };
                let (index, range) = self
                    .read_index(group.stream())
                    .context("internal error: invalid ownership operation")?;
                let place = self.place(index);
                let value = if borrowed.contains(place) {
                    quote!((*#place))
                } else {
                    quote!(#place)
                };
                output.extend(if !self.is_owned(index) || analysis.can_move(range) {
                    value
                } else {
                    quote!(#value.clone())
                });
            } else if let TokenTree::Group(group) = token {
                let mut expanded = Group::new(
                    group.delimiter(),
                    self.expand(group.stream(), analysis, borrowed)?,
                );
                expanded.set_span(group.span());
                output.extend([TokenTree::Group(expanded)]);
            } else {
                output.extend([token]);
            }
        }
        Ok(output)
    }
}

fn parse_macro_call(tokens: TokenStream) -> Option<(Ident, TokenStream)> {
    let mut iter = tokens.into_iter();
    match (iter.next(), iter.next(), iter.next(), iter.next()) {
        (
            Some(TokenTree::Ident(name)),
            Some(TokenTree::Punct(bang)),
            Some(TokenTree::Group(group)),
            None,
        ) if bang.as_char() == '!' => Some((name, group.stream())),
        _ => None,
    }
}
