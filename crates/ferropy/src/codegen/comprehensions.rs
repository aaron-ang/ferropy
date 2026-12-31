//! Emit comprehensions as loops in a block, with their own scope, and a
//! generator expression that a `for` loop consumes as loops around its body.
//! One that the program stores, returns or passes becomes the suspended body
//! of a generator, and any other a lazy iterator chain.

use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::{Result, bail};
use proc_macro2::{Ident, Span, TokenStream, TokenTree};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Comprehension, Expr, ExprDictComp, ExprGenerator, ExprListComp, ExprSetComp, PythonVersion,
    StmtFor,
};
use ruff_text_size::{Ranged, TextRange};
use syn::Lifetime;

use super::loops::Head;
use super::stmt::{self, Source};
use super::{Emitter, classes, expr::Typed, unwind};
use crate::analysis::{self, closure};
use crate::rust_type::RustType;

// The names a comprehension's targets bind, which only its own code sees.
#[derive(Clone)]
pub(super) struct Frame {
    names: Vec<String>,
    bound: HashMap<String, Typed>,
}

impl Frame {
    pub(super) fn diagnostic(bound: HashMap<String, Typed>) -> Self {
        Self {
            names: bound.keys().cloned().collect(),
            bound,
        }
    }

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
    pub(super) fn frame(&self, name: &str) -> Option<usize> {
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
        let generators = &comprehension.generators;
        let loops = self.building(generators, &[&comprehension.elt], |scope| {
            let element = scope.boxed(&comprehension.elt)?;
            scope.push(quote!(#result.push(#element);));
            Ok(())
        })?;
        Ok(quote!({ let mut #result = Vec::new(); #loops PyList::new(#result) }))
    }

    pub(super) fn set_comprehension(&mut self, comprehension: &ExprSetComp) -> Result<TokenStream> {
        let result = self.result();
        let generators = &comprehension.generators;
        let loops = self.building(generators, &[&comprehension.elt], |scope| {
            let element = scope.boxed(&comprehension.elt)?;
            scope.push(quote!(#result.add(#element)?;));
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
        let key = comprehension.key.as_deref();
        let elements: Vec<_> = key.into_iter().chain([&*comprehension.value]).collect();
        let loops = self.building(&comprehension.generators, &elements, |scope| {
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

    // Each item the generator yields runs the loop body, so `continue`
    // resumes the generator and `break` leaves all of its loops.
    pub(super) fn for_generator(
        &mut self,
        stmt: &StmtFor,
        generator: &ExprGenerator,
    ) -> Result<()> {
        let mut exits = self.exits(&stmt.body, &stmt.orelse, generator.generators.len());
        let label = exits.next.clone();
        let loops = self.comprehension(&generator.generators, label.as_ref(), false, |scope| {
            let (item, ty) = scope.expr(&generator.elt)?;
            let item = stmt::ungroup(item);
            let frame = scope.comprehensions.pop().expect("the generator's frame");
            scope.forget_deleted(&stmt.body);
            let body = scope.loop_body(&stmt.body, &mut exits, |scope| {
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
        self.finish_loop(&loops, exits, Some(&stmt.orelse))
    }

    // A generator expression that its consumer iterates where it is
    // written, as an iterator of results. The first iterable is evaluated
    // here, and each later step runs when the consumer asks for an item.
    // A `gen` block can replace the chain once Rust stabilizes them (#262).
    pub(super) fn generator_items(&mut self, generator: &ExprGenerator) -> Result<TokenStream> {
        let (first, rest) = split(generator);
        let head = self.head(&first.iter, &first.target)?;
        self.comprehensions.push(Frame::new(&generator.generators));
        let step = self.lazy_step(&head, first, rest, &generator.elt);
        self.comprehensions.pop();
        Ok(head.flat_map(&step?))
    }

    // A generator expression that the program stores, returns or passes.
    // Its body runs after its scope goes on, so it reads the variables that
    // the scope may bind or delete later at their current value.
    pub(super) fn stored_generator(&mut self, generator: &ExprGenerator) -> Result<TokenStream> {
        let parsed = &self.program.modules[self.module].parsed;
        for shared in closure::shared(&self.model, parsed, generator) {
            let name = shared.reads[0];
            let key = name.id.as_str();
            // Module code keeps the variable as module state.
            if self.returns.is_none() && !self.is_global(key) {
                let ty = self.ty(name)?;
                self.global(self.module, key, ty);
                self.retry = true;
            }
            if self.cells.insert(key.to_owned()) && self.returns.is_some() {
                self.retry = true;
            }
        }
        let (first, rest) = split(generator);
        let produces = analysis::awaits_in(&generator.generators, &[&generator.elt]);
        // A generator expression that this one iterates runs its steps later
        // too.
        let nested = usize::from(first.iter.is_generator_expr());
        self.generating += nested;
        let head = self.clause_head(first);
        self.generating -= nested;
        let head = head?;
        let items = head.evaluate();
        let depth = self.comprehensions.len();
        self.comprehensions.push(Frame::new(&generator.generators));
        self.generating += 1;
        let body = self.capture(|scope| {
            scope.generator(&head, None, first, rest, |scope| {
                let element = scope.boxed(&generator.elt)?;
                scope.yield_value(&element, produces);
                Ok(())
            })
        });
        self.generating -= 1;
        self.comprehensions.pop();
        let body = body?;
        let outer = self.caught.iter().map(|(id, _)| id.to_string()).collect();
        let clones = self.clones(&body, depth, &outer, generator.range())?;
        let created = if produces {
            let name = match &self.function {
                Some(function) => format!("{}.<locals>.<genexpr>", classes::original(function)),
                None => "<genexpr>".to_owned(),
            };
            quote!(rt::AsyncGenerator::new(#name, move |yields| async move {
                let yields = &yields;
                #body
                Ok(())
            }))
        } else {
            quote!(rt::Generator::suspended(move |yields| async move { #body Ok(()) }))
        };
        Ok(quote!({ #items #clones #created }))
    }

    // The closure that maps an item of `head` to the items it yields. It
    // owns clones of the variables it reads from outside, so the iterator
    // outlives the scope that creates it.
    fn lazy_step(
        &mut self,
        head: &Head,
        generator: &Comprehension,
        rest: &[Comprehension],
        element: &Expr,
    ) -> Result<TokenStream> {
        let depth = self.comprehensions.len() - 1;
        let outer: HashSet<String> = self.comprehensions[depth]
            .bound
            .values()
            .map(|(place, _)| place.to_string())
            .chain(self.caught.iter().map(|(id, _)| id.to_string()))
            .collect();
        let body = self.capture(|scope| {
            scope.bind_head(head)?;
            for condition in &generator.ifs {
                let test = scope.condition(condition)?;
                scope.push(quote!(if !(#test) { return Ok(rt::skipped()); }));
            }
            let items = match rest.split_first() {
                None => {
                    let element = scope.boxed(element)?;
                    quote!(rt::yielded(#element))
                }
                Some((next, rest)) => {
                    let head = scope.head(&next.iter, &next.target)?;
                    let step = scope.lazy_step(&head, next, rest, element)?;
                    let items = head.flat_map(&step);
                    quote!(rt::chained(#items))
                }
            };
            scope.push(quote!(Ok(#items)));
            Ok(())
        })?;
        let clones = self.clones(&body, depth, &outer, generator.range())?;
        Ok(quote!({ #clones move |item| rt::generate(|| { #body }) }))
    }

    // Clone the variables that `body`, the code of the generator at `depth`,
    // reads from outside it.
    fn clones(
        &mut self,
        body: &TokenStream,
        depth: usize,
        outer: &HashSet<String>,
        range: TextRange,
    ) -> Result<TokenStream> {
        let mut captured = BTreeSet::new();
        captures(
            self.ownership.places(body.clone())?,
            depth,
            outer,
            &mut captured,
        );
        // A lambda's parameters take slots past the locals bound so far.
        captured
            .retain(|name| !is_local(name) || self.locals.values().any(|local| local.id() == name));
        let clones = captured.iter().map(|name| {
            let id = Ident::new(name, Span::call_site());
            let value = if is_local(name) {
                self.ownership.read(id.clone(), range)
            } else {
                quote!(#id.clone())
            };
            quote!(let #id = #value;)
        });
        Ok(quote!(#(#clones)*))
    }

    // Emit the loops of a comprehension, running `finish` for each item, with
    // `label` on the innermost. The first iterable is evaluated in the
    // enclosing scope. `coroutine` tells that the rest runs in a coroutine of
    // its own, out of which no `StopIteration` comes.
    fn comprehension(
        &mut self,
        generators: &[Comprehension],
        label: Option<&Lifetime>,
        coroutine: bool,
        finish: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let (first, rest) = generators
            .split_first()
            .expect("a comprehension has a generator");
        let head = self.clause_head(first)?;
        self.comprehensions.push(Frame::new(generators));
        let result = self.capture(|scope| {
            scope.push(head.evaluate());
            if !coroutine {
                return scope.generator(&head, label, first, rest, finish);
            }
            let number = scope.tries;
            scope.tries += 1;
            let loops =
                scope.capture(|scope| scope.generator(&head, label, first, rest, finish))?;
            let done = unwind::label("next", number);
            let attempt = unwind::try_label(number);
            scope.push(quote!(#done: {
                let raised: rt::Exception = #attempt: { #loops break #done; };
                return Err(rt::Coroutine::raised(raised));
            }));
            Ok(())
        });
        self.comprehensions.pop();
        result
    }

    fn clause_head<'a>(&mut self, clause: &'a Comprehension) -> Result<Head<'a>> {
        if clause.is_async {
            self.async_head(&clause.iter, &clause.target)
        } else {
            self.head(&clause.iter, &clause.target)
        }
    }

    // Emit the loops of a comprehension that builds a container. They may
    // never run, so names they assign stay as they were.
    fn building(
        &mut self,
        generators: &[Comprehension],
        elements: &[&Expr],
        finish: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let before = self.bound.clone();
        // An async comprehension is a coroutine before Python 3.12.
        let coroutine = self.python() < PythonVersion::PY312
            && self.shared.stop_iteration
            && analysis::awaits_in(generators, elements);
        let loops = self.comprehension(generators, None, coroutine, finish)?;
        self.bound = before;
        Ok(loops)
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
                let before = scope.bound.clone();
                tests.push(scope.condition(condition)?);
                scope.bind_named(&before, condition, Some(true));
            }
            Ok(())
        })?;
        let mut inner = self.capture(|scope| match rest.split_first() {
            None => finish(scope),
            Some((next, rest)) => {
                let head = scope.clause_head(next)?;
                scope.push(head.evaluate());
                scope.generator(&head, label, next, rest, finish)
            }
        })?;
        for test in tests.into_iter().rev() {
            inner = quote!(if #test { #inner });
        }
        body.extend(inner);
        let label = label.filter(|_| rest.is_empty());
        self.push(head.repeat(label, &body));
        Ok(())
    }
}

fn split(generator: &ExprGenerator) -> (&Comprehension, &[Comprehension]) {
    generator
        .generators
        .split_first()
        .expect("a generator expression has a generator")
}

pub(super) fn is_local(name: &str) -> bool {
    name.strip_prefix('v')
        .is_some_and(|slot| !slot.is_empty() && slot.bytes().all(|b| b.is_ascii_digit()))
}

// Collect the variables that code in the comprehension at `depth` reads from
// outside its current step, or a lambda there from outside its body: locals,
// the variables of enclosing comprehensions and the targets in `outer` that
// earlier steps bound.
pub(super) fn captures(
    code: TokenStream,
    depth: usize,
    outer: &HashSet<String>,
    out: &mut BTreeSet<String>,
) {
    for tree in code {
        match tree {
            TokenTree::Group(group) => captures(group.stream(), depth, outer, out),
            TokenTree::Ident(id) => {
                let name = id.to_string();
                let enclosing = name
                    .strip_prefix('c')
                    .and_then(|rest| rest.split_once('_'))
                    .and_then(|(frame, _)| frame.parse::<usize>().ok())
                    .is_some_and(|frame| frame < depth);
                if is_local(&name) || enclosing || outer.contains(&name) {
                    out.insert(name);
                }
            }
            _ => {}
        }
    }
}
