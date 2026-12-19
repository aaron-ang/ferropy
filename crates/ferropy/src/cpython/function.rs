//! Emit a top-level function: its locals, its body and its vectorcall
//! entry.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    ExceptHandler, Expr, ExprContext, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{HasType, SemanticModel};

use super::sites::{Check, Site};
use super::values::{self, Repr, Shape, Value};
use super::{Blocked, ident};
use crate::program::Program;

/// A native function's code.
pub(super) struct Code {
    /// The entry and the body, as items of the module's Rust module.
    pub(super) body: TokenStream,
    /// The entry's name.
    pub(super) entry: Ident,
    /// The name of the static that places the body's operations, which
    /// the module defines from the build's [`Code::sites`].
    pub(super) places: Ident,
    /// Where the body's operations are in the function's code.
    pub(super) sites: Vec<Site>,
    /// The global names the body reads.
    pub(super) globals: BTreeSet<String>,
}

/// Emit `def`, a top-level function of module `module` that `earlier`
/// functions of the module before it share a name with.
///
/// # Errors
///
/// Returns [`Blocked`] if the function runs from source, and any other
/// error on a bug in the emitter.
pub(super) fn emit(
    program: &Program,
    module: usize,
    def: &StmtFunctionDef,
    earlier: usize,
) -> Result<Code> {
    let model = &program.modules[module].model;
    signature(def)?;
    let locals = locals(def)?;
    let mut emitter = Emitter {
        model,
        storage: BTreeMap::new(),
        stores: BTreeMap::new(),
        globals: BTreeSet::new(),
        labels: Vec::new(),
        depth: 0,
        next: 0,
        sites: Vec::new(),
    };
    let params = emitter.params(def)?;
    // A local's holding joins every value stored in it. Each pass widens
    // at least one local up a finite lattice, or ends.
    let body = loop {
        emitter.storage = locals
            .iter()
            .map(|name| {
                let param = params
                    .iter()
                    .find(|(param, _)| param == name)
                    .map(|(_, repr)| *repr);
                let stored = emitter.stores.get(name).copied();
                let repr = match (param, stored) {
                    (Some(param), Some(stored)) => param.join(stored),
                    (Some(repr), None) | (None, Some(repr)) => repr,
                    (None, None) => Repr::Obj,
                };
                (name.clone(), repr)
            })
            .collect();
        let before = emitter.stores.clone();
        emitter.globals.clear();
        emitter.next = 0;
        emitter.sites.clear();
        let body = emitter.suite(&def.body)?;
        if emitter.stores == before {
            break body;
        }
    };
    let declarations = emitter.storage.iter().map(|(name, repr)| {
        let local = local_ident(name);
        let ty = repr.rust();
        if let Some(index) = params.iter().position(|(param, _)| param == name) {
            let value = Value::object(quote!(args[#index].clone())).into_repr(*repr);
            quote!(let mut #local: Option<#ty> = Some(#value);)
        } else {
            quote!(let mut #local: Option<#ty> = None;)
        }
    });
    // A function that redefines another gets its own items.
    let prefix = |prefix: &str| match earlier {
        0 => prefix.to_owned(),
        _ => format!("{prefix}{earlier}"),
    };
    let name = ident(&prefix("f"), def.name.as_str());
    let entry = ident(&prefix("e"), def.name.as_str());
    let places = ident(&prefix("s"), def.name.as_str());
    let positional = def.parameters.posonlyargs.len() + def.parameters.args.len();
    let posonly = def.parameters.posonlyargs.len();
    let names = params.iter().map(|(name, _)| name);
    let body = quote! {
        pub(super) unsafe extern "C" fn #entry(
            func: *mut ffi::PyObject,
            args: *const *mut ffi::PyObject,
            nargsf: usize,
            kwnames: *mut ffi::PyObject,
        ) -> *mut ffi::PyObject {
            const SIGNATURE: entry::Signature = entry::Signature {
                positional: #positional,
                posonly: #posonly,
                names: &[#(#names),*],
            };
            unsafe { entry::call(func, args, nargsf, kwnames, &SIGNATURE, &#places, #name) }
        }

        fn #name<'py>(
            py: Python<'py>,
            frame: &Frame<'py>,
            args: &[Bound<'py, PyAny>],
        ) -> PyResult<Bound<'py, PyAny>> {
            #(#declarations)*
            #body
            #[allow(unreachable_code)]
            Ok(py.None().into_bound(py))
        }
    };
    Ok(Code {
        body,
        entry,
        places,
        sites: emitter.sites,
        globals: emitter.globals,
    })
}

// Every parameter but `*args` and `**kwargs` binds as the entry binds it.
fn signature(def: &StmtFunctionDef) -> Result<()> {
    let parameters = &def.parameters;
    let construct = if def.is_async {
        Some("an `async` function")
    } else if !def.decorator_list.is_empty() {
        Some("a decorated function")
    } else if def.type_params.is_some() {
        Some("a generic function")
    } else if parameters.vararg.is_some() || parameters.kwarg.is_some() {
        Some("a function with `*args` or `**kwargs`")
    } else {
        None
    };
    match construct {
        Some(construct) => Err(Blocked::Proven(def.name.range(), construct.to_owned()).into()),
        None => Ok(()),
    }
}

/// The names the function binds, which are its locals, in order.
fn locals(def: &StmtFunctionDef) -> Result<BTreeSet<String>> {
    struct Collect {
        names: BTreeSet<String>,
        blocked: Option<Blocked>,
    }

    impl<'a> Visitor<'a> for Collect {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            let construct = match stmt {
                Stmt::Global(_) => Some("a `global` statement"),
                Stmt::Nonlocal(_) => Some("a `nonlocal` statement"),
                Stmt::FunctionDef(_) => Some("a nested function"),
                Stmt::ClassDef(_) => Some("a class in a function"),
                _ => None,
            };
            if let Some(construct) = construct {
                self.blocked
                    .get_or_insert(Blocked::Proven(stmt.range(), construct.to_owned()));
                return;
            }
            visitor::walk_stmt(self, stmt);
        }

        fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
            let ExceptHandler::ExceptHandler(clause) = handler;
            if let Some(name) = &clause.name {
                self.names.insert(name.to_string());
            }
            visitor::walk_except_handler(self, handler);
        }

        fn visit_expr(&mut self, expr: &'a Expr) {
            match expr {
                Expr::Name(name) if !matches!(name.ctx, ExprContext::Load) => {
                    self.names.insert(name.id.to_string());
                }
                Expr::Lambda(_)
                | Expr::ListComp(_)
                | Expr::SetComp(_)
                | Expr::DictComp(_)
                | Expr::Generator(_) => {
                    self.blocked
                        .get_or_insert(Blocked::Proven(expr.range(), "a nested scope".to_owned()));
                }
                Expr::Yield(_) | Expr::YieldFrom(_) | Expr::Await(_) => {
                    self.blocked.get_or_insert(Blocked::Proven(
                        expr.range(),
                        "a generator or coroutine".to_owned(),
                    ));
                }
                _ => visitor::walk_expr(self, expr),
            }
        }
    }

    let mut collect = Collect {
        names: def
            .parameters
            .iter_non_variadic_params()
            .map(|param| param.name().to_string())
            .collect(),
        blocked: None,
    };
    collect.visit_body(&def.body);
    match collect.blocked {
        Some(blocked) => Err(blocked.into()),
        None => Ok(collect.names),
    }
}

pub(super) fn local_ident(name: &str) -> Ident {
    ident("l", name)
}

/// The state of emitting one function's body.
pub(super) struct Emitter<'a, 'db> {
    pub(super) model: &'a SemanticModel<'db>,
    /// Each local's holding in this pass.
    pub(super) storage: BTreeMap<String, Repr>,
    /// The join of the holdings stored in each local, over every pass.
    pub(super) stores: BTreeMap<String, Repr>,
    /// The global names the body reads.
    pub(super) globals: BTreeSet<String>,
    /// The enclosing loops, innermost last.
    pub(super) labels: Vec<Label>,
    /// How many closures enclose the code being emitted: one for each block
    /// of a `try` statement it is in.
    pub(super) depth: usize,
    pub(super) next: usize,
    /// Where each operation emitted so far is in the function's code.
    pub(super) sites: Vec<Site>,
}

/// A loop that `break` and `continue` can leave.
pub(super) struct Label {
    /// The block that `break` leaves.
    pub(super) exit: syn::Lifetime,
    /// The loop that `continue` repeats.
    pub(super) repeat: syn::Lifetime,
    /// The number that a `Flow` of the runtime names the loop by when
    /// `break` or `continue` leaves a closure.
    pub(super) id: u32,
    /// The [`Emitter::depth`] of the loop.
    pub(super) depth: usize,
    /// Where the loop jumps back, which checks for signals.
    pub(super) back: Check,
}

impl Emitter<'_, '_> {
    /// The shape ty proves for a node's value.
    // Each parameter's name and the holding its annotation gives an
    // argument, in the order of the signature.
    fn params(&self, def: &StmtFunctionDef) -> Result<Vec<(String, Repr)>> {
        def.parameters
            .iter_non_variadic_params()
            .map(|param| {
                let annotation = param
                    .parameter
                    .annotation
                    .as_deref()
                    .ok_or_else(|| Blocked::Dynamic(param.range()))?;
                Ok((param.name().to_string(), self.shape(annotation)?.incoming()))
            })
            .collect()
    }

    pub(super) fn shape(&self, node: &(impl HasType + Ranged)) -> Result<Shape> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        node.inferred_type(self.model)
            .and_then(|ty| values::shape(db, &environment, ty))
            .ok_or_else(|| Blocked::Dynamic(node.range()).into())
    }

    /// A fresh name for a temporary or a label.
    pub(super) fn fresh(&mut self, prefix: &str) -> Ident {
        self.next += 1;
        format_ident!("{prefix}{}", self.next)
    }

    pub(super) fn lifetime(&mut self, prefix: &str) -> syn::Lifetime {
        self.next += 1;
        syn::Lifetime::new(
            &format!("'{prefix}{}", self.next),
            proc_macro2::Span::call_site(),
        )
    }

    /// Enter the loop at `range`, whose body is `body`, which
    /// [`Emitter::labels`] names until it is popped.
    pub(super) fn enter_loop(
        &mut self,
        range: TextRange,
        body: &[Stmt],
    ) -> (syn::Lifetime, syn::Lifetime) {
        let (exit, repeat) = (self.lifetime("exit"), self.lifetime("repeat"));
        let id = u32::try_from(self.next).expect("a function has fewer than 2^32 names");
        let body_end = body.last().map_or(range.end(), Ranged::end);
        let back = self.back_edge_site(range, body_end);
        self.labels.push(Label {
            exit: exit.clone(),
            repeat: repeat.clone(),
            id,
            depth: self.depth,
            back,
        });
        (exit, repeat)
    }

    pub(super) fn block(range: TextRange, construct: &str) -> anyhow::Error {
        Blocked::Proven(range, construct.to_owned()).into()
    }
}
