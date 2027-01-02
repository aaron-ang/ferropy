//! `match` statements. The cases become one `if` chain, whose conditions
//! test a pattern, bind the names it captures and then test the guard.

use std::{collections::HashSet, mem};

use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Emitter, exceptions,
    expr::{self, Typed},
};
use ferropy_hir::body::{ExprId, HirBody, HirMatchCase};
use ferropy_hir::rust_type::RustType;
use ferropy_hir::span::{Span, Spanned};
use ferropy_hir::syntax::{
    ExprNode, HirPattern, HirSingleton, MatchClassNode, MatchMapNode, MatchOrNode, MatchSeqNode,
    PatternNode,
};

// A value that a pattern tests: the subject, or an item of a container.
#[derive(Clone)]
struct Tested {
    place: Ident,
    ty: RustType,
    // Whether nothing reads the place after a capture takes its value.
    last: bool,
}

struct Capture {
    name: (String, Span),
    value: Typed,
}

// What a pattern tests, as operands of `&&`, and the values it captures,
// which exist once every test passes.
#[derive(Default)]
struct Test {
    conditions: Vec<TokenStream>,
    captures: Vec<Capture>,
    // How many items the conditions name.
    items: usize,
}

impl Test {
    fn item(&mut self) -> Ident {
        let item = format_ident!("item{}", self.items);
        self.items += 1;
        item
    }

    fn condition(&self) -> TokenStream {
        let conditions = &self.conditions;
        if conditions.is_empty() {
            quote!(true)
        } else {
            quote!(#(#conditions)&&*)
        }
    }

    // Bind an item for `pattern` to test, or none for a wildcard.
    fn bind(&mut self, pattern: PatternNode<'_>) -> (TokenStream, Option<Tested>) {
        if pattern.is_ignored_wildcard() {
            return (quote!(_), None);
        }
        let place = self.item();
        let tested = Tested {
            place: place.clone(),
            ty: RustType::Value,
            last: true,
        };
        (quote!(#place), Some(tested))
    }
}

// Whether a pattern can test a value of this type without a tag.
fn scalar(ty: RustType) -> bool {
    matches!(
        ty,
        RustType::Bool | RustType::Int | RustType::F64 | RustType::String | RustType::Bytes
    )
}

// Whether a pattern reads the class, attributes or items of its subject.
fn structural(pattern: PatternNode<'_>) -> bool {
    match pattern.kind() {
        HirPattern::Sequence(_) | HirPattern::Mapping(_) | HirPattern::Class(_) => true,
        HirPattern::As { pattern, .. } => pattern.is_some_and(structural),
        HirPattern::Or(or_pat) => or_pat.patterns().into_iter().any(structural),
        HirPattern::Value(_) | HirPattern::Singleton(_) | HirPattern::Star => false,
    }
}

impl Emitter<'_> {
    pub(super) fn match_statement(
        &mut self,
        hir_body: &HirBody,
        subject_id: ExprId,
        cases: &[HirMatchCase],
        exhaustive: bool,
    ) -> Result<()> {
        let subject_expr = self.syntax.expr(hir_body.expr(subject_id).ast);
        let ty = self.ty(subject_expr)?;
        let scalar = scalar(ty)
            && !cases
                .iter()
                .any(|case| structural(self.syntax.pattern(case.pattern)));
        let before = self.bound.clone();
        let (value, ty) = if scalar {
            self.expr_id(hir_body, subject_id)?
        } else {
            (self.boxed(subject_expr)?, RustType::Value)
        };
        self.bind_named(&before, subject_expr, None);
        let subject = Tested {
            place: format_ident!("subject"),
            ty,
            last: false,
        };

        let before = self.bound.clone();
        let poisoned = self.poisoned.clone();
        let mut poisoned_after = HashSet::new();
        let mut after = None;
        let mut code = TokenStream::new();
        for case in cases {
            self.bound.clone_from(&before);
            self.poisoned.clone_from(&poisoned);
            let mut test = Test::default();
            self.pattern(self.syntax.pattern(case.pattern), &subject, &mut test)?;
            let captures = mem::take(&mut test.captures);
            let bind = self.capture(|scope| scope.bind_captures(captures))?;
            let otherwise = (!code.is_empty()).then(|| quote!(else));
            if test.conditions.is_empty() && case.guard.is_none() {
                let body = self.block(hir_body, case.body)?;
                code.extend(quote!(#otherwise { #bind #body }));
            } else {
                if !bind.is_empty() {
                    test.conditions.push(quote!({ #bind true }));
                }
                if let Some(guard_id) = case.guard {
                    let guard = self.syntax.expr(hir_body.expr(guard_id).ast);
                    let matched = self.bound.clone();
                    test.conditions.push(self.truth(guard)?);
                    self.bind_named(&matched, guard, Some(true));
                }
                let condition = test.condition();
                let body = self.block(hir_body, case.body)?;
                code.extend(quote!(#otherwise if #condition { #body }));
            }
            poisoned_after.extend(self.poisoned.drain());
            if !hir_body.block(case.body).diverges {
                after
                    .get_or_insert_with(|| self.bound.clone())
                    .retain(|name| self.bound.contains(name));
            }
        }
        if !exhaustive {
            poisoned_after.extend(poisoned);
        }
        self.poisoned = poisoned_after;
        self.bound = match after {
            Some(after) if exhaustive => after,
            Some(after) => &before & &after,
            None => before,
        };
        self.push(quote!({ let subject = #value; #code }));
        Ok(())
    }

    fn bind_captures(&mut self, captures: Vec<Capture>) -> Result<()> {
        for Capture {
            name: (name, range),
            value,
        } in captures
        {
            let (value, ty) = match value {
                (value, RustType::Value | RustType::Union(_)) => {
                    expr::unbox(value, self.resolve().pattern_capture_type(&name, range))?
                }
                value => value,
            };
            self.bind(&name, range, value, ty)?;
        }
        Ok(())
    }

    fn pattern(
        &mut self,
        pattern: PatternNode<'_>,
        tested: &Tested,
        test: &mut Test,
    ) -> Result<()> {
        let place = &tested.place;
        match pattern.kind() {
            HirPattern::Value(value) => {
                let condition = self.equals(tested, value)?;
                test.conditions.push(condition);
            }
            HirPattern::Singleton(singleton) => {
                let expected = singleton == HirSingleton::True;
                test.conditions.push(match (singleton, tested.ty) {
                    (HirSingleton::None, RustType::Value | RustType::Union(_)) => {
                        quote!(#place.is_none())
                    }
                    (HirSingleton::True, RustType::Bool) => quote!(#place),
                    (HirSingleton::False, RustType::Bool) => quote!((!#place)),
                    (_, RustType::Value | RustType::Union(_)) => {
                        quote!(rt::patterns::is_bool(&#place, #expected))
                    }
                    (_, RustType::Number) => {
                        quote!(rt::patterns::is_bool_number(&#place, #expected))
                    }
                    _ => quote!(false),
                });
            }
            HirPattern::Sequence(pattern) => self.sequence(pattern, place, test)?,
            HirPattern::Mapping(pattern) => self.mapping(pattern, place, test)?,
            HirPattern::As { pattern, name } => {
                if let Some(pattern) = pattern {
                    let tested = Tested {
                        last: tested.last && name.is_none(),
                        ..tested.clone()
                    };
                    self.pattern(pattern, &tested, test)?;
                }
                if let Some(name) = name {
                    let value = if tested.ty.is_copy() || (tested.last && pattern.is_none()) {
                        quote!(#place)
                    } else {
                        quote!(#place.clone())
                    };
                    test.captures.push(Capture {
                        name: (name.0.to_owned(), name.1),
                        value: (value, tested.ty),
                    });
                }
            }
            HirPattern::Or(pattern) => self.alternatives(pattern, tested, test)?,
            HirPattern::Class(pattern) => self.class_pattern(pattern, tested, test)?,
            HirPattern::Star => {
                bail!("{}: unsupported pattern", self.location(pattern.start()))
            }
        }
        Ok(())
    }

    // Test `subject == value`.
    fn equals(
        &mut self,
        Tested { place, ty, .. }: &Tested,
        value: ExprNode<'_>,
    ) -> Result<TokenStream> {
        if let Some(text) = value.string_literal() {
            return Ok(match ty {
                RustType::String => quote!((#place == #text)),
                RustType::Value | RustType::Union(_) => {
                    quote!(rt::patterns::is_str(&#place, #text)?)
                }
                _ => quote!(false),
            });
        }
        if ty.is_tagged() {
            let value = self.boxed(value)?;
            return Ok(quote!(#place.equals(&#value)?));
        }
        let (value, other) = self.expr(value)?;
        Ok(if *ty == other {
            quote!((#place == #value))
        } else if ty.is_numeric() && other.is_numeric() {
            let subject = expr::number((quote!(#place.clone()), *ty));
            let value = expr::number((value, other));
            quote!((#subject == #value))
        } else if matches!(
            other,
            RustType::Value | RustType::Union(_) | RustType::Optional(_)
        ) {
            let subject = expr::boxed((quote!(#place.clone()), *ty));
            let value = expr::boxed((value, other));
            quote!(#subject.equals(&#value)?)
        } else {
            quote!(false)
        })
    }

    fn sequence(
        &mut self,
        pattern: MatchSeqNode<'_>,
        place: &Ident,
        test: &mut Test,
    ) -> Result<()> {
        let patterns = pattern.patterns();
        let star = patterns
            .iter()
            .copied()
            .position(PatternNode::is_match_star);
        let mut items = Vec::new();
        let mut nested = Vec::new();
        for &pattern in &patterns {
            if pattern.is_match_star() {
                continue;
            }
            let (item, tested) = test.bind(pattern);
            items.push(item);
            nested.extend(tested.map(|tested| (pattern, tested)));
        }
        let condition = if let Some(star) = star {
            let (before, after) = items.split_at(star);
            let before = quote!([#(#before),*]);
            let after = quote!([#(#after),*]);
            if let Some(name) = patterns[star].capture_name() {
                let between = test.item();
                test.captures.push(Capture {
                    name: (name.to_owned(), patterns[star].range()),
                    value: (quote!(#between), RustType::List),
                });
                quote!(let Some((#before, #between, #after)) = rt::patterns::starred(&#place))
            } else {
                quote!(let Some((#before, #after)) = rt::patterns::ends(&#place))
            }
        } else {
            quote!(let Some([#(#items),*]) = rt::patterns::sequence(&#place))
        };
        test.conditions.push(condition);
        for (pattern, tested) in nested {
            self.pattern(pattern, &tested, test)?;
        }
        Ok(())
    }

    fn mapping(&mut self, pattern: MatchMapNode<'_>, place: &Ident, test: &mut Test) -> Result<()> {
        let mut keys = Vec::new();
        let mut items = Vec::new();
        let mut nested = Vec::new();
        for (key, pattern) in pattern.key_pattern_pairs() {
            keys.push(self.boxed(key)?);
            let (item, tested) = test.bind(pattern);
            items.push(item);
            nested.extend(tested.map(|tested| (pattern, tested)));
        }
        let keys = quote!([#(#keys),*]);
        test.conditions
            .push(quote!(let Some([#(#items),*]) = rt::patterns::mapping(&#place, &#keys)?));
        if let Some(name) = pattern.rest() {
            test.captures.push(Capture {
                name: (name.0.to_owned(), name.1),
                value: (quote!(rt::patterns::rest(&#place, &#keys)?), RustType::Dict),
            });
        }
        for (pattern, tested) in nested {
            self.pattern(pattern, &tested, test)?;
        }
        Ok(())
    }

    fn class_pattern(
        &mut self,
        pattern: MatchClassNode<'_>,
        tested: &Tested,
        test: &mut Test,
    ) -> Result<()> {
        let place = &tested.place;
        let cls = pattern.cls();
        // ty gives the class no type where it finds that no value gets here.
        if self.resolve().is_never(cls) {
            test.conditions.push(quote!(false));
            let resolve = self.resolve();
            for name in pattern
                .all_argument_patterns()
                .flat_map(|pat| resolve.pattern_captures(pat))
            {
                test.captures.push(Capture {
                    name,
                    value: (quote!(Value::None), RustType::Value),
                });
            }
            return Ok(());
        }
        let classes = self.classes(cls)?;
        test.conditions
            .push(quote!(#place.is_instance(&[#(#classes),*])));
        if self.resolve().class_pattern_is_builtin(cls) {
            // The one positional pattern tests the subject itself.
            return pattern
                .positionals()
                .into_iter()
                .try_for_each(|pattern| self.pattern(pattern, tested, test));
        }
        let (subject, attributes) = if let Some((index, true)) = self.class_of(cls)? {
            let mut attributes = self.resolve().class_pattern_attributes(index, pattern)?;
            attributes.retain(|(name, pattern)| {
                !pattern.is_ignored_wildcard()
                    || !self.resolve().is_plain_class_attribute(index, name)
            });
            (self.classes.object(index), attributes)
        } else {
            let attributes = self
                .resolve()
                .class_pattern_keywords(pattern)
                .into_iter()
                .filter(|(_, pattern)| !pattern.is_ignored_wildcard())
                .collect();
            (RustType::Exception, attributes)
        };
        if attributes.is_empty() {
            return Ok(());
        }
        let object = test.item();
        let (value, _) = expr::unbox(quote!(#place.clone()), subject)?;
        test.conditions
            .push(quote!(let Some(#object) = Some(#value)));
        let mut nested = Vec::new();
        for (name, pattern) in attributes {
            let (value, ty) = if let RustType::Object(class) = subject {
                self.pattern_attribute(&pattern, &quote!(#object), class, &name)?
            } else {
                exceptions::inherited(&(quote!(#object), subject), &name)?
            };
            let (value, ty) = if scalar(ty) && !structural(pattern) {
                (value, ty)
            } else {
                (expr::boxed((value, ty)), RustType::Value)
            };
            let (item, tested) = test.bind(pattern);
            test.conditions
                .push(quote!(let Some(#item) = rt::patterns::attribute(|| Ok(#value))?));
            nested.extend(tested.map(|tested| (pattern, Tested { ty, ..tested })));
        }
        for (pattern, tested) in nested {
            self.pattern(pattern, &tested, test)?;
        }
        Ok(())
    }

    // Every alternative captures the same names, so the first that matches
    // passes on its values.
    fn alternatives(
        &mut self,
        pattern: MatchOrNode<'_>,
        tested: &Tested,
        test: &mut Test,
    ) -> Result<()> {
        let mut names: Vec<(String, Span)> = Vec::new();
        let mut branches = TokenStream::new();
        let mut conditions = Vec::new();
        for pattern in pattern.patterns() {
            let mut alternative = Test::default();
            let tested = Tested {
                last: false,
                ..tested.clone()
            };
            self.pattern(pattern, &tested, &mut alternative)?;
            let condition = alternative.condition();
            let nested = alternative
                .conditions
                .iter()
                .any(|condition| condition.to_string().starts_with("let "));
            conditions.push(if nested {
                quote!((if #condition { true } else { false }))
            } else {
                quote!((#condition))
            });
            if names.is_empty() {
                names = alternative
                    .captures
                    .iter()
                    .map(|capture| capture.name.clone())
                    .collect();
            }
            let mut captures = alternative.captures;
            captures
                .sort_by_key(|capture| names.iter().position(|(name, _)| *name == capture.name.0));
            let values = captures
                .into_iter()
                .map(|capture| expr::boxed(capture.value));
            branches.extend(quote!(if #condition { Some([#(#values),*]) } else));
        }
        if names.is_empty() {
            test.conditions.push(quote!((#(#conditions)||*)));
            return Ok(());
        }
        let items: Vec<Ident> = names.iter().map(|_| test.item()).collect();
        test.conditions
            .push(quote!(let Some([#(#items),*]) = #branches { None }));
        test.captures
            .extend(names.into_iter().zip(items).map(|(name, item)| Capture {
                name,
                value: (quote!(#item), RustType::Value),
            }));
        Ok(())
    }
}
