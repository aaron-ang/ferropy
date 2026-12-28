//! Emit a top-level function or a method of a top-level class: its locals,
//! its body and its vectorcall entry.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    ExceptHandler, Expr, ExprContext, Keyword, Parameter, PythonVersion, Stmt, StmtClassDef,
    StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::SemanticModel;

use super::numbers::{self, Pending};
use super::sites::{Check, Site};
use super::values::{self, Item, Repr, Shape, Value};
use super::{Blocked, ident, order};
use crate::analysis::dunder::Dunder;
use crate::program::Program;
use crate::{
    analysis::{self, aliases::InferredType},
    exports,
};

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

/// The name that the items of `def`, a method of `class` if given, are
/// named after. Items of functions that share it are told apart by how many
/// came before.
pub(super) fn item_name(def: &StmtFunctionDef, class: Option<&StmtClassDef>) -> String {
    match class {
        Some(class) => format!("{}_{}", class.name, def.name),
        None => def.name.to_string(),
    }
}

/// Emit `def`, a top-level function of module `module`, or a method of
/// `class`, whose item name `earlier` functions of the module before it
/// share.
///
/// # Errors
///
/// Returns [`Blocked`] if the function runs from source, and any other
/// error on a bug in the emitter.
pub(super) fn emit(
    program: &Program,
    module: usize,
    def: &StmtFunctionDef,
    class: Option<&StmtClassDef>,
    earlier: usize,
) -> Result<Code> {
    let model = &program.modules[module].model;
    let implicit = signature(program, module, def, class)?;
    if let Some(class) = class {
        method(def, class)?;
    }
    let locals = locals(def)?;
    let super_attr = !names_super(program.modules[module].parsed.suite());
    let mut emitter = Emitter::new(model, def, class, super_attr);
    let params = emitter.params(def, implicit)?;
    emitter.lists = emitter.native_lists(def);
    emitter.targets = numbers::loop_targets(def, &emitter.lists);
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
                // Only displays bind a native list, so its holding is known
                // before any pass, which keeps earlier passes from widening
                // what its items are stored in.
                let list = emitter.lists.get(name).map(|&item| Repr::List(item));
                let repr = match (param, stored) {
                    _ if list.is_some() => list.expect("checked"),
                    (Some(param), Some(stored)) => param.join(stored),
                    (Some(repr), None) | (None, Some(repr)) => repr,
                    (None, None) => Repr::Obj,
                };
                (name.clone(), repr)
            })
            .collect();
        let before = (emitter.stores.clone(), emitter.escaped());
        emitter.globals.clear();
        emitter.next = 0;
        emitter.sites.clear();
        let body = emitter.suite(&def.body)?;
        if (emitter.stores.clone(), emitter.escaped()) == before {
            break body;
        }
    };
    let declarations = emitter.declarations(def, &params);
    let slots = emitter.slot_declarations();
    let body = emitter.outlived(&quote! {
        #body
        #[allow(unreachable_code)]
        Ok(py.None().into_bound(py))
    });
    // A function that redefines another gets its own items.
    let prefix = |prefix: &str| match earlier {
        0 => prefix.to_owned(),
        _ => format!("{prefix}{earlier}"),
    };
    let item = item_name(def, class);
    let name = ident(&prefix("f"), &item);
    let entry = ident(&prefix("e"), &item);
    let places = ident(&prefix("s"), &item);
    let positional = def.parameters.posonlyargs.len() + def.parameters.args.len();
    let init = reach_init(def, class);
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
            unsafe {
                #init
                entry::call(func, args, nargsf, kwnames, &SIGNATURE, &#places, #name)
            }
        }

        fn #name<'py>(
            py: Python<'py>,
            frame: &Frame<'py>,
            args: &[Bound<'py, PyAny>],
        ) -> PyResult<Bound<'py, PyAny>> {
            #declarations
            #slots
            #body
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

// A class whose `__init__` is native gives its instances an allocator of
// its own, so that calls of the class reach the entry, before any call runs
// the source.
fn reach_init(def: &StmtFunctionDef, class: Option<&StmtClassDef>) -> Option<TokenStream> {
    (class.is_some() && def.name.as_str().parse::<Dunder>() == Ok(Dunder::Init))
        .then(|| quote!(classes::reach_init(args, nargsf);))
}

// Every parameter but `*args` and `**kwargs` binds as the entry binds it.
// A method may stack the decorators that return the native function or a
// descriptor that calls it as the function, such as `property`, `staticmethod`
// and `classmethod`. Returns whether the function's first parameter takes an
// implicit argument: a method's instance or class, unless it is static.
fn signature(
    program: &Program,
    module: usize,
    def: &StmtFunctionDef,
    class: Option<&StmtClassDef>,
) -> Result<bool> {
    let model = &program.modules[module].model;
    let parameters = &def.parameters;
    let (decorated, implicit) = match (def.decorator_list.as_slice(), class) {
        ([], _) => (false, class.is_some()),
        ([_], None) if exports::marked(program, module, def) => (false, false),
        (decorators, Some(_)) => (
            !decorators
                .iter()
                .all(|decorator| kept(model, &decorator.expression)),
            !decorators
                .iter()
                .any(|decorator| analysis::builtin(model, &decorator.expression, "staticmethod")),
        ),
        _ => (true, false),
    };
    let construct = if def.is_async {
        Some("an `async` function")
    } else if decorated {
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
        None => Ok(implicit),
    }
}

// Whether a method's decorator keeps the native function as the function's
// own call: a builtin descriptor, a library decorator that returns the
// function it is given, or an accessor of a property.
fn kept(model: &SemanticModel, expr: &Expr) -> bool {
    analysis::builtin(model, expr, "staticmethod")
        || analysis::builtin(model, expr, "classmethod")
        || library(model, expr, &["builtins"], "property")
        || library(model, expr, &["abc"], "abstractmethod")
        || library(model, expr, &["typing", "typing_extensions"], "final")
        || library(model, expr, &["typing", "typing_extensions"], "override")
        || library(model, expr, &["functools"], "cached_property")
        || accessor(model, expr)
}

// Whether `expr` is the `setter`, `getter` or `deleter` method of a property.
// ty types a property as a property instance rather than a class instance,
// so the method is the check: builtins defines it on `property` alone.
fn accessor(model: &SemanticModel, expr: &Expr) -> bool {
    let Expr::Attribute(attribute) = expr else {
        return false;
    };
    matches!(attribute.attr.as_str(), "setter" | "getter" | "deleter")
        && library(model, expr, &["builtins"], attribute.attr.as_str())
}

// Whether ty resolves `expr` to the definition `name` of one of `modules`,
// so that an alias or a re-export counts as the library's own.
fn library(model: &SemanticModel, expr: &Expr, modules: &[&str], name: &str) -> bool {
    let db = model.db();
    let Some(definition) = expr
        .inferred_type(model)
        .and_then(|ty| ty.definition(db, &model.program_environment()))
        .and_then(|definition| definition.definition())
    else {
        return false;
    };
    definition.name(db).as_deref() == Some(name)
        && modules.iter().any(|module| {
            model
                .resolve_module(Some(module), 0)
                .and_then(|resolved| resolved.file(db))
                == Some(definition.file(db))
        })
}

fn first(def: &StmtFunctionDef) -> Option<String> {
    let parameters = &def.parameters;
    parameters
        .posonlyargs
        .iter()
        .chain(&parameters.args)
        .next()
        .map(|param| param.name().to_string())
}

// A method's body runs as the class's code compiled it, which the emitter
// does not reproduce where the compiler treats a class's code apart:
// bindings of `__class__`, the cell that `super()` reads, or of `super`,
// private names that are not attributes, which CPython mangles with the
// class's name, and the scope of a generic class's type parameters, which
// its methods read as free variables. `super()` reads the method's first
// argument, which therefore stays bound.
fn method(def: &StmtFunctionDef, class: &StmtClassDef) -> Result<()> {
    struct Find {
        first: Option<String>,
        blocked: Option<Blocked>,
        // Where the body unbinds its first parameter, and where it calls
        // `super()` without arguments.
        unbinds: Option<TextRange>,
        supers: bool,
    }

    impl Find {
        fn block(&mut self, range: TextRange, construct: &str) {
            self.blocked
                .get_or_insert(Blocked::Proven(range, construct.to_owned()));
        }

        fn private(&mut self, name: &str, range: TextRange) {
            if name.starts_with("__") && !name.ends_with("__") {
                self.block(range, "a private name in a method");
            }
        }

        fn binding(&mut self, name: &str, range: TextRange, unbinds: bool) {
            self.private(name, range);
            if matches!(name, "super" | "__class__") {
                self.block(range, "a binding of `super` or `__class__` in a method");
            }
            if unbinds && self.first.as_deref() == Some(name) {
                self.unbinds.get_or_insert(range);
            }
        }
    }

    impl<'a> Visitor<'a> for Find {
        fn visit_expr(&mut self, expr: &'a Expr) {
            match expr {
                Expr::Name(name) => match name.ctx {
                    ExprContext::Load => self.private(&name.id, name.range),
                    ExprContext::Del => self.binding(&name.id, name.range, true),
                    _ => self.binding(&name.id, name.range, false),
                },
                Expr::Call(call)
                    if call.arguments.is_empty()
                        && matches!(&*call.func, Expr::Name(name) if name.id == "super") =>
                {
                    self.supers = true;
                }
                _ => {}
            }
            visitor::walk_expr(self, expr);
        }

        fn visit_keyword(&mut self, keyword: &'a Keyword) {
            if let Some(arg) = &keyword.arg {
                self.private(arg, arg.range);
            }
            visitor::walk_keyword(self, keyword);
        }

        fn visit_parameter(&mut self, parameter: &'a Parameter) {
            self.binding(&parameter.name, parameter.name.range, false);
            visitor::walk_parameter(self, parameter);
        }

        fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
            let ExceptHandler::ExceptHandler(clause) = handler;
            if let Some(name) = &clause.name {
                // The clause unbinds its name as it ends.
                self.binding(name, name.range, true);
            }
            visitor::walk_except_handler(self, handler);
        }
    }

    if class.type_params.is_some() {
        let construct = "a method of a class with type parameters".to_owned();
        return Err(Blocked::Proven(def.name.range(), construct).into());
    }
    let mut find = Find {
        first: first(def),
        blocked: None,
        unbinds: None,
        supers: false,
    };
    visitor::walk_parameters(&mut find, &def.parameters);
    find.visit_body(&def.body);
    if let (None, Some(range), true) = (&find.blocked, find.unbinds, find.supers) {
        find.block(
            range,
            "unbinding the first parameter of a method that calls `super()`",
        );
    }
    match find.blocked {
        Some(blocked) => Err(blocked.into()),
        None => Ok(()),
    }
}

/// Whether the module's own scope names `super`, which keeps `CPython` from
/// compiling `super(...).attr` to `LOAD_SUPER_ATTR` anywhere in it, as
/// `can_optimize_super_call` checks: a use of `super` outside every
/// function's body, or a `global super` statement. A class body, a
/// comprehension or an annotation counts as the module's scope here, which
/// may refuse more than `CPython` does but never less.
fn names_super(suite: &[Stmt]) -> bool {
    #[derive(Default)]
    struct Find {
        depth: usize,
        found: bool,
    }

    impl<'a> Visitor<'a> for Find {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::Global(global) if global.names.iter().any(|name| name == "super") => {
                    self.found = true;
                }
                Stmt::FunctionDef(def) => {
                    for decorator in &def.decorator_list {
                        self.visit_decorator(decorator);
                    }
                    if let Some(type_params) = &def.type_params {
                        self.visit_type_params(type_params);
                    }
                    self.visit_parameters(&def.parameters);
                    if let Some(returns) = &def.returns {
                        self.visit_annotation(returns);
                    }
                    self.depth += 1;
                    self.visit_body(&def.body);
                    self.depth -= 1;
                    return;
                }
                _ => {}
            }
            visitor::walk_stmt(self, stmt);
        }

        fn visit_expr(&mut self, expr: &'a Expr) {
            match expr {
                Expr::Name(name) if self.depth == 0 && name.id == "super" => self.found = true,
                Expr::Lambda(lambda) => {
                    if let Some(parameters) = &lambda.parameters {
                        self.visit_parameters(parameters);
                    }
                    self.depth += 1;
                    self.visit_expr(&lambda.body);
                    self.depth -= 1;
                    return;
                }
                _ => {}
            }
            visitor::walk_expr(self, expr);
        }
    }

    let mut find = Find::default();
    find.visit_body(suite);
    find.found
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
    /// The locals that hold the lists their displays build natively, and
    /// how each holds its items.
    pub(super) lists: BTreeMap<String, Item>,
    /// Whether code uses each local's value as an object, over every pass.
    pub(super) escapes: BTreeMap<String, Rc<Cell<bool>>>,
    /// The loop targets that step through native lists, and the local of
    /// the list each steps through.
    pub(super) targets: BTreeMap<String, String>,
    /// The native copies of native lists' items that code being emitted
    /// may still pass to Python code, innermost last.
    pub(super) pending: Vec<Pending>,
    /// The global names the body reads.
    pub(super) globals: BTreeSet<String>,
    /// The enclosing loops, innermost last.
    pub(super) labels: Vec<Label>,
    /// How many closures enclose the code being emitted: one for each block
    /// of a `try` statement it is in.
    pub(super) depth: usize,
    /// How many `except` and `finally` blocks the code being emitted is in.
    pub(super) handling: usize,
    pub(super) next: usize,
    /// Where each operation emitted so far is in the function's code.
    pub(super) sites: Vec<Site>,
    /// Whether the function is a method, whose closure holds the
    /// `__class__` cell first if its body reads `__class__` or `super`.
    pub(super) method: bool,
    /// The name of the class that a method belongs to, which mangles its
    /// private attributes.
    pub(super) class: Option<String>,
    /// A method's first positional parameter, which `super()` passes.
    pub(super) first: Option<String>,
    /// Whether `CPython` compiles `super(...).attr` in the module to
    /// `LOAD_SUPER_ATTR`.
    pub(super) super_attr: bool,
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

impl<'a, 'db> Emitter<'a, 'db> {
    // The state before emitting `def`, a method of `class` if it is one, in a
    // module where `super(...).attr` compiles to `LOAD_SUPER_ATTR` if
    // `super_attr`.
    fn new(
        model: &'a SemanticModel<'db>,
        def: &StmtFunctionDef,
        class: Option<&StmtClassDef>,
        super_attr: bool,
    ) -> Self {
        let method = class.is_some();
        Emitter {
            model,
            storage: BTreeMap::new(),
            stores: BTreeMap::new(),
            lists: BTreeMap::new(),
            escapes: BTreeMap::new(),
            targets: BTreeMap::new(),
            pending: Vec::new(),
            globals: BTreeSet::new(),
            labels: Vec::new(),
            depth: 0,
            handling: 0,
            next: 0,
            sites: Vec::new(),
            method,
            class: class.map(|class| class.name.to_string()),
            first: if method { first(def) } else { None },
            super_attr,
        }
    }

    // The name under which an attribute access in the body reads or stores
    // `attr`, which a method mangles with its class's name if private.
    pub(super) fn attr_name(&self, attr: &str) -> String {
        match &self.class {
            Some(class) => analysis::classes::mangle(class, attr),
            None => attr.to_owned(),
        }
    }
}

impl Emitter<'_, '_> {
    // The locals whose values code has used as objects so far.
    fn escaped(&self) -> BTreeSet<String> {
        self.escapes
            .iter()
            .filter(|(_, escapes)| escapes.get())
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The flag that a read of the local `name` sets once code uses the
    /// value as an object.
    pub(super) fn escapes(&mut self, name: &str) -> Rc<Cell<bool>> {
        self.escapes.entry(name.to_owned()).or_default().clone()
    }

    // The declaration of each local, which binds the parameters `params`.
    // Rust drops the locals from the last declared to the first. A frame
    // that ends drops its variables from the first to the last, and from
    // 3.14 from the last to the first.
    fn declarations(&self, def: &StmtFunctionDef, params: &[(String, Repr)]) -> TokenStream {
        let mut names = order::names(def);
        // The rest are only annotated, and never hold a value.
        let locals = self.storage.keys().map(String::as_str);
        let rest: Vec<_> = locals.filter(|name| !names.contains(name)).collect();
        names.extend(rest);
        let db = self.model.db();
        let version = self.model.program_file().program(db).python_version(db);
        if version < PythonVersion::PY314 {
            names.reverse();
        }
        let locals = names
            .into_iter()
            .filter_map(|name| self.storage.get_key_value(name));
        let declarations = locals.map(|(name, repr)| {
            let local = local_ident(name);
            let ty = repr.rust();
            if let Some(index) = params.iter().position(|(param, _)| param == name) {
                let value = Value::object(quote!(args[#index].clone())).into_repr(*repr);
                quote!(let mut #local: Option<#ty> = Some(#value);)
            } else {
                quote!(let mut #local: Option<#ty> = None;)
            }
        });
        quote!(#(#declarations)*)
    }

    // `body`, the whole of the function's, in a closure that the variables
    // outlive, so that tracebacks can keep them.
    fn outlived(&self, body: &TokenStream) -> TokenStream {
        let save = self.save();
        if save.is_empty() {
            return body.clone();
        }
        quote! {
            let result = (|| -> PyResult<Bound<'py, PyAny>> { #body })();
            #save
            result
        }
    }

    /// A statement that stores the function's variables in the frame that
    /// tracebacks hold, if one does.
    pub(super) fn save(&self) -> TokenStream {
        if self.sites.is_empty() || self.storage.is_empty() {
            return TokenStream::new();
        }
        // Sharing a native list shares its items' copies first.
        let (lists, others): (Vec<_>, Vec<_>) = self
            .storage
            .iter()
            .partition(|(_, repr)| matches!(repr, Repr::List(_)));
        let values = lists
            .into_iter()
            .chain(others)
            .map(|(name, &repr)| self.saved(name, repr));
        quote!(if frame.traced() { frame.save([#(#values),*]); })
    }

    /// A statement that stores the new value of the variable `name` in the
    /// frame if that holds the old one, which this drops. Only the blocks
    /// that handle an exception run while the frame holds variables. Only
    /// a subclass of `int` or `float` can tell when a number drops, so the
    /// stores of numbers stay native.
    pub(super) fn resave(&self, name: &str) -> TokenStream {
        let repr = self.storage[name];
        if self.handling == 0 || self.sites.is_empty() || repr != Repr::Obj {
            return TokenStream::new();
        }
        let value = self.saved(name, repr);
        quote!(if frame.bound() { frame.save([#value]); })
    }

    // The name and the value of the variable `name`, as the frame saves it.
    fn saved(&self, name: &str, repr: Repr) -> TokenStream {
        let local = local_ident(name);
        let value = match repr {
            Repr::Obj => quote!(#local.clone()),
            Repr::Bool => {
                quote!(#local.map(|value| PyBool::new(py, value).to_owned().into_any()))
            }
            Repr::Int | Repr::Float => quote!(#local.as_mut().map(|value| value.share(py))),
            Repr::List(_) => {
                let copies = self.share_copies(name);
                quote!({ #copies #local.as_mut().map(|value| value.share(py)) })
            }
        };
        quote!((pyo3::intern!(py, #name), #value))
    }

    /// The shape ty proves for a node's value.
    // Each parameter's name and the holding its annotation gives an
    // argument, in the order of the signature. A first parameter that takes
    // an implicit argument, a method's instance or class, needs no
    // annotation and is held as an object.
    fn params(&self, def: &StmtFunctionDef, implicit: bool) -> Result<Vec<(String, Repr)>> {
        let positional = def.parameters.posonlyargs.len() + def.parameters.args.len();
        def.parameters
            .iter_non_variadic_params()
            .enumerate()
            .map(|(index, param)| {
                if implicit && index == 0 && positional > 0 && param.parameter.annotation.is_none()
                {
                    return Ok((param.name().to_string(), Repr::Obj));
                }
                let annotation = param
                    .parameter
                    .annotation
                    .as_deref()
                    .ok_or_else(|| Blocked::Dynamic(param.range()))?;
                Ok((param.name().to_string(), self.shape(annotation)?.incoming()))
            })
            .collect()
    }

    pub(super) fn shape(&self, node: &(impl InferredType + Ranged)) -> Result<Shape> {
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
