//! Emit comprehensions as loops in a block, with their own scope, and a
//! generator expression that a `for` loop consumes as loops around its body.

use std::collections::HashMap;

use anyhow::{Result, bail};
use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Comprehension, ExceptHandler, Expr, ExprDictComp, ExprGenerator, ExprListComp, ExprSetComp,
    Stmt, StmtFor,
};
use ruff_text_size::Ranged;
use syn::Lifetime;

use super::loops::Head;
use super::stmt::{self, Source};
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
        let loops = self.comprehension(&comprehension.generators, None, |scope| {
            let element = scope.boxed(&comprehension.elt)?;
            scope.push(quote!(#result.push(#element);));
            Ok(())
        })?;
        Ok(quote!({ let mut #result = Vec::new(); #loops PyList::new(#result) }))
    }

    pub(super) fn set_comprehension(&mut self, comprehension: &ExprSetComp) -> Result<TokenStream> {
        let result = self.result();
        let loops = self.comprehension(&comprehension.generators, None, |scope| {
            let element = scope.boxed(&comprehension.elt)?;
            scope.push(quote!(#result.add(#element, PYTHON)?;));
            Ok(())
        })?;
        Ok(quote!({ let #result = PySet::new(); #loops #result }))
    }

    // Python evaluates each key before its value.
    pub(super) fn dict_comprehension(
        &mut self,
        comprehension: &ExprDictComp,
    ) -> Result<TokenStream> {
        let result = self.result();
        let loops = self.comprehension(&comprehension.generators, None, |scope| {
            let Some(key) = &comprehension.key else {
                bail!("{}: dict unpacking", scope.location(comprehension.start()));
            };
            let key = scope.boxed(key)?;
            let value = scope.boxed(&comprehension.value)?;
            scope.push(quote!(#result.set(#key, #value)?;));
            Ok(())
        })?;
        Ok(quote!({ let #result = PyDict::new(PYTHON); #loops #result }))
    }

    fn result(&self) -> Ident {
        format_ident!("r{}", self.comprehensions.len())
    }

    // Each item the generator yields runs the loop body, so `continue`
    // resumes the generator and `break` leaves its outermost loop.
    pub(super) fn for_generator(
        &mut self,
        stmt: &StmtFor,
        generator: &ExprGenerator,
    ) -> Result<()> {
        let label = (generator.generators.len() > 1 && breaks(&stmt.body))
            .then(|| Lifetime::new(&format!("'l{}", self.loop_depth), Span::call_site()));
        let loops = self.comprehension(&generator.generators, label.as_ref(), |scope| {
            let (item, ty) = scope.expr(&generator.elt)?;
            let item = stmt::ungroup(item);
            let frame = scope.comprehensions.pop().expect("the generator's frame");
            let body = scope.loop_body(&stmt.body, label.clone(), |scope| {
                if stmt.target.is_name_expr() {
                    scope.push(quote!(let item = #item;));
                    scope.assign_target(&stmt.target, quote!(item), Source::Typed(ty))
                } else {
                    let item = super::expr::boxed((item, ty));
                    scope.push(quote!(let item = #item;));
                    scope.bind_item(&stmt.target)
                }
            });
            scope.comprehensions.push(frame);
            scope.push(body?);
            Ok(())
        })?;
        self.push(loops);
        Ok(())
    }

    // Emit the loops of a comprehension, running `finish` for each item.
    // The first iterable is evaluated in the enclosing scope.
    fn comprehension(
        &mut self,
        generators: &[Comprehension],
        label: Option<&Lifetime>,
        finish: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let (first, rest) = generators
            .split_first()
            .expect("a comprehension has a generator");
        let head = self.head(&first.iter, &first.target)?;
        self.comprehensions.push(Frame::new(generators));
        let result = self.capture(|scope| scope.generator(&head, label, first, rest, finish));
        self.comprehensions.pop();
        result
    }

    fn generator(
        &mut self,
        head: &Head,
        label: Option<&Lifetime>,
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
                scope.generator(&head, None, next, rest, finish)
            }
        })?;
        for test in tests.into_iter().rev() {
            inner = quote!(if #test { #inner });
        }
        body.extend(inner);
        self.push(head.wrap(label, &body));
        Ok(())
    }
}

// Report whether `body` breaks out of its own loop.
fn breaks(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Break(_) => true,
        Stmt::If(branch) => {
            breaks(&branch.body)
                || branch
                    .elif_else_clauses
                    .iter()
                    .any(|clause| breaks(&clause.body))
        }
        Stmt::With(with) => breaks(&with.body),
        Stmt::Try(block) => {
            breaks(&block.body)
                || breaks(&block.orelse)
                || breaks(&block.finalbody)
                || block.handlers.iter().any(|handler| {
                    let ExceptHandler::ExceptHandler(handler) = handler;
                    breaks(&handler.body)
                })
        }
        Stmt::Match(block) => block.cases.iter().any(|case| breaks(&case.body)),
        _ => false,
    })
}
