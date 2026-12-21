//! Emit comprehensions as loops in a block, with their own scope.

use std::collections::HashMap;

use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Comprehension, Expr, ExprDictComp, ExprListComp};
use ruff_text_size::Ranged;

use super::loops::Head;
use super::stmt;
use super::{Emitter, expr::Typed};
use crate::rust_type::RustType;

// The names a comprehension's targets bind, which only its own code sees.
pub(super) struct Frame {
    names: Vec<String>,
    bound: HashMap<String, Typed>,
}

impl Frame {
    fn new(generators: &[Comprehension]) -> Self {
        fn collect(target: &Expr, names: &mut Vec<String>) {
            match target {
                Expr::Name(name) if !names.contains(&name.id.to_string()) => {
                    names.push(name.id.to_string());
                }
                Expr::Tuple(tuple) => {
                    for element in &tuple.elts {
                        collect(element, names);
                    }
                }
                _ => {}
            }
        }
        let mut names = Vec::new();
        for generator in generators {
            collect(&generator.target, &mut names);
        }
        Self {
            names,
            bound: HashMap::new(),
        }
    }
}

// A comprehension variable, before or after its target is assigned.
pub(super) enum Variable {
    Unbound,
    Bound(Typed),
}

impl Emitter<'_, '_> {
    // Return the innermost comprehension that binds `name`, if any.
    fn frame(&self, name: &str) -> Option<usize> {
        self.comprehensions
            .iter()
            .rposition(|frame| frame.names.iter().any(|bound| bound == name))
    }

    // Return the variable of the innermost comprehension that binds `name`.
    pub(super) fn comprehension_variable(&self, name: &str) -> Option<Variable> {
        let frame = &self.comprehensions[self.frame(name)?];
        Some(
            frame
                .bound
                .get(name)
                .map_or(Variable::Unbound, |stored| Variable::Bound(stored.clone())),
        )
    }

    // Bind a comprehension variable for the rest of the iteration, and
    // report whether `name` is one.
    pub(super) fn bind_comprehension(
        &mut self,
        name: &str,
        value: &TokenStream,
        ty: RustType,
    ) -> bool {
        let Some(depth) = self.frame(name) else {
            return false;
        };
        let frame = &mut self.comprehensions[depth];
        let index = frame
            .names
            .iter()
            .position(|bound| bound == name)
            .expect("the frame binds the name");
        let id = format_ident!("c{depth}_{index}");
        frame.bound.insert(name.to_owned(), (quote!(#id), ty));
        let value = stmt::ungroup(value.clone());
        self.push(quote!(let #id: #ty = #value;));
        true
    }

    pub(super) fn list_comprehension(
        &mut self,
        comprehension: &ExprListComp,
    ) -> Result<TokenStream> {
        let result = self.result();
        let loops = self.comprehension(&comprehension.generators, |scope| {
            let element = scope.boxed(&comprehension.elt)?;
            scope.push(quote!(#result.push(#element);));
            Ok(())
        })?;
        Ok(quote!({ let mut #result = Vec::new(); #loops PyList::new(#result) }))
    }

    // Python evaluates each key before its value.
    pub(super) fn dict_comprehension(
        &mut self,
        comprehension: &ExprDictComp,
    ) -> Result<TokenStream> {
        let result = self.result();
        let loops = self.comprehension(&comprehension.generators, |scope| {
            let Some(key) = &comprehension.key else {
                bail!("{}: dict unpacking", scope.location(comprehension.start()));
            };
            let key = scope.boxed(key)?;
            let value = scope.boxed(&comprehension.value)?;
            scope.push(quote!(#result.set(#key, #value)?;));
            Ok(())
        })?;
        Ok(quote!({ let #result = PyDict::new(); #loops #result }))
    }

    fn result(&self) -> Ident {
        format_ident!("r{}", self.comprehensions.len())
    }

    // Emit the loops of a comprehension, running `finish` for each item.
    // The first iterable is evaluated in the enclosing scope.
    fn comprehension(
        &mut self,
        generators: &[Comprehension],
        finish: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let (first, rest) = generators
            .split_first()
            .expect("a comprehension has a generator");
        let head = self.head(&first.iter, &first.target)?;
        self.comprehensions.push(Frame::new(generators));
        let result = self.capture(|scope| scope.generator(&head, first, rest, finish));
        self.comprehensions.pop();
        result
    }

    fn generator(
        &mut self,
        head: &Head,
        generator: &Comprehension,
        rest: &[Comprehension],
        finish: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let mut tests = Vec::new();
        let mut body = self.capture(|scope| {
            scope.bind_head(head)?;
            for condition in &generator.ifs {
                tests.push(scope.condition(condition)?);
            }
            Ok(())
        })?;
        let mut inner = self.capture(|scope| match rest.split_first() {
            None => finish(scope),
            Some((next, rest)) => {
                let head = scope.head(&next.iter, &next.target)?;
                scope.generator(&head, next, rest, finish)
            }
        })?;
        for test in tests.into_iter().rev() {
            inner = quote!(if #test { #inner });
        }
        body.extend(inner);
        self.push(head.wrap(&body));
        Ok(())
    }
}
