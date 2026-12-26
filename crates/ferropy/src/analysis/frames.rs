//! The local names of the frame that runs a read, as `CPython`'s
//! "Did you mean" hint for a `NameError` lists them.

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{
    Alias, Comprehension, Expr, ExprDictComp, ExprName, ExprRef, Parameters, PythonVersion, Stmt,
    visitor::{self, Visitor},
};
use ty_python_core::{
    FileScopeId, SemanticIndex, scope::NodeWithScopeKind, scope::ScopeKind, semantic_index,
    symbol::Symbol,
};
use ty_python_semantic::types::Type;
use ty_python_semantic::{HasType, SemanticModel};

/// The local names of a frame and the type of its `self`.
pub(crate) struct Frame<'db> {
    /// The names in the order the hint searches them.
    pub(crate) locals: Vec<String>,
    /// The declared type of the frame's `self` parameter, when the hint
    /// checks its attributes.
    pub(crate) receiver: Option<Type<'db>>,
}

/// The frame that runs `read` on `python`: the function, lambda or
/// generator expression around it, or a comprehension before 3.12 inlined
/// list, set and dict comprehensions.
///
/// 3.11 and 3.12 list every parameter and local the code object stores in
/// its fast locals, which leaves out locals that nested functions capture.
/// Later releases list the frame's locals, then its captured locals and
/// the variables it reads from enclosing functions, each sorted, as
/// `frame.f_locals` holds them. Every local counts as bound.
pub(crate) fn frame<'db>(
    model: &SemanticModel<'db>,
    parsed: &ParsedModuleRef,
    read: &ExprName,
    python: PythonVersion,
) -> Frame<'db> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let frames = Frames { index, python };
    let frame = frames.frame_of(index.expression_scope_id(&ExprRef::Name(read)));
    let node = index.scope(frame).node();
    let Some((parameters, order)) = frames.code(node, parsed) else {
        return Frame {
            locals: Vec::new(),
            receiver: None,
        };
    };
    let locals = frames.locals(frame, &parameters, order);
    let receiver = node
        .as_function()
        .filter(|_| locals.iter().any(|name| name == "self"))
        .and_then(|def| {
            def.node(parsed)
                .parameters
                .iter_non_variadic_params()
                .find(|parameter| parameter.name() == "self")
                .and_then(|parameter| parameter.inferred_type(model))
        });
    Frame { locals, receiver }
}

// The names of a function's or lambda's parameters in the order its code
// object lists them.
fn parameters(parameters: &Parameters) -> Vec<String> {
    let positional = parameters.posonlyargs.iter().chain(&parameters.args);
    let keyword = parameters.kwonlyargs.iter();
    let mut names: Vec<String> = positional
        .chain(keyword)
        .map(|parameter| parameter.name().to_string())
        .collect();
    names.extend(
        parameters
            .vararg
            .iter()
            .map(|vararg| vararg.name.to_string()),
    );
    names.extend(parameters.kwarg.iter().map(|kwarg| kwarg.name.to_string()));
    names
}

fn entry(comp: &ExprDictComp) -> Vec<&Expr> {
    comp.key
        .as_deref()
        .into_iter()
        .chain([&*comp.value])
        .collect()
}

// A comprehension's code object takes its first iterator as `.0`.
fn iterator() -> Vec<String> {
    vec![".0".to_owned()]
}

struct Frames<'i, 'db> {
    index: &'i SemanticIndex<'db>,
    python: PythonVersion,
}

impl Frames<'_, '_> {
    // The parameters of the code that runs as `node`, and the names it
    // reads or binds in the order it runs them, or `None` for module code.
    fn code(
        &self,
        node: &NodeWithScopeKind,
        parsed: &ParsedModuleRef,
    ) -> Option<(Vec<String>, Vec<String>)> {
        let mut order = Order::new(self);
        let parameters = match node {
            NodeWithScopeKind::Function(def) => {
                let def = def.node(parsed);
                order.visit_body(&def.body);
                parameters(&def.parameters)
            }
            NodeWithScopeKind::Lambda(lambda) => {
                let lambda = lambda.node(parsed);
                order.visit_expr(&lambda.body);
                lambda
                    .parameters
                    .as_deref()
                    .map_or_else(Vec::new, parameters)
            }
            NodeWithScopeKind::ListComprehension(comp) => {
                let comp = comp.node(parsed);
                order.generators(&comp.generators, &[&comp.elt], true);
                iterator()
            }
            NodeWithScopeKind::SetComprehension(comp) => {
                let comp = comp.node(parsed);
                order.generators(&comp.generators, &[&comp.elt], true);
                iterator()
            }
            NodeWithScopeKind::DictComprehension(comp) => {
                let comp = comp.node(parsed);
                order.generators(&comp.generators, &entry(comp), true);
                iterator()
            }
            NodeWithScopeKind::GeneratorExpression(generator) => {
                let generator = generator.node(parsed);
                order.generators(&generator.generators, &[&generator.elt], true);
                iterator()
            }
            _ => return None,
        };
        Some((parameters, order.names))
    }

    // The local names of `frame` in the order the hint searches them.
    //
    // From 3.13 the hint runs after an inlined comprehension has cleared
    // its variables, so only the frame's own scope counts.
    fn locals(&self, frame: FileScopeId, parameters: &[String], order: Vec<String>) -> Vec<String> {
        let mut members = Vec::new();
        self.members(frame, &mut members);
        let (cells, mut free) = self.captures(frame, &members);
        if self.python >= PythonVersion::PY313 {
            members.truncate(1);
        }
        let bound = members.iter().flat_map(|&member| {
            self.index
                .place_table(member)
                .symbols()
                .filter(|symbol| symbol.is_local())
                .map(|symbol| symbol.name().to_string())
        });
        let bound: Vec<String> = bound.collect();
        let mut locals = parameters.to_vec();
        for name in order.into_iter().chain(bound.iter().cloned()) {
            if bound.contains(&name) && !locals.contains(&name) {
                locals.push(name);
            }
        }
        let captured = |name: &String| cells.contains(name) && !parameters.contains(name);
        locals.retain(|name| !captured(name));
        if self.python >= PythonVersion::PY313 {
            let mut captured_locals: Vec<String> = cells
                .iter()
                .filter(|name| captured(name))
                .cloned()
                .collect();
            captured_locals.sort();
            free.sort();
            locals.extend(captured_locals);
            locals.extend(free);
        }
        locals
    }

    // 3.12 runs list, set and dict comprehensions in the frame around them.
    fn inlined(&self, scope: FileScopeId) -> bool {
        self.python >= PythonVersion::PY312
            && matches!(
                self.index.scope(scope).node(),
                NodeWithScopeKind::ListComprehension(_)
                    | NodeWithScopeKind::SetComprehension(_)
                    | NodeWithScopeKind::DictComprehension(_)
            )
    }

    fn frame_of(&self, mut scope: FileScopeId) -> FileScopeId {
        while self.inlined(scope)
            && let Some(parent) = self.index.scope(scope).parent()
        {
            scope = parent;
        }
        scope
    }

    // The scopes whose names live in `frame`: itself and the comprehensions
    // inlined into it.
    fn members(&self, frame: FileScopeId, members: &mut Vec<FileScopeId>) {
        members.push(frame);
        for (child, _) in self.index.child_scopes(frame) {
            if self.inlined(child) {
                self.members(child, members);
            }
        }
    }

    // The scope that binds `name` for code in `scope` that reads it without
    // binding it, or `None` for a global or builtin.
    fn binder(&self, scope: FileScopeId, name: &str) -> Option<FileScopeId> {
        self.index
            .ancestor_scopes(scope)
            .skip(1)
            .filter(|(_, ancestor)| {
                matches!(
                    ancestor.kind(),
                    ScopeKind::Function | ScopeKind::Lambda | ScopeKind::Comprehension
                )
            })
            .find(|(ancestor, _)| {
                self.index
                    .place_table(*ancestor)
                    .symbol_by_name(name)
                    .is_some_and(Symbol::is_local)
            })
            .map(|(ancestor, _)| ancestor)
    }

    // The locals of `frame` that other frames read, and the names `frame`
    // reads from frames around it.
    fn captures(&self, frame: FileScopeId, members: &[FileScopeId]) -> (Vec<String>, Vec<String>) {
        let mut cells = Vec::new();
        let mut free = Vec::new();
        let mut pending = vec![frame];
        while let Some(scope) = pending.pop() {
            pending.extend(self.index.child_scopes(scope).map(|(child, _)| child));
            let inside = members.contains(&scope);
            for symbol in self.index.place_table(scope).symbols() {
                if symbol.is_local() || symbol.is_global() {
                    continue;
                }
                let name = symbol.name().to_string();
                let Some(binder) = self.binder(scope, &name) else {
                    continue;
                };
                let binder = self.frame_of(binder);
                let list = if binder == frame && !inside {
                    &mut cells
                } else if binder != frame
                    && self
                        .index
                        .ancestor_scopes(frame)
                        .any(|(ancestor, _)| ancestor == binder)
                {
                    &mut free
                } else {
                    continue;
                };
                if !list.contains(&name) {
                    list.push(name);
                }
            }
        }
        (cells, free)
    }
}

// Collect the names a frame's code reads or binds, in the order it runs
// them, without entering the scopes it defines except inlined
// comprehensions.
struct Order<'f, 'i, 'db> {
    frames: &'f Frames<'i, 'db>,
    names: Vec<String>,
}

impl<'f, 'i, 'db> Order<'f, 'i, 'db> {
    fn new(frames: &'f Frames<'i, 'db>) -> Self {
        Self {
            frames,
            names: Vec::new(),
        }
    }

    // A comprehension's own frame runs all but its first iterator.
    fn generators(&mut self, generators: &[Comprehension], elements: &[&Expr], own_frame: bool) {
        for (position, generator) in generators.iter().enumerate() {
            if position > 0 || !own_frame {
                self.visit_expr(&generator.iter);
            }
            self.visit_expr(&generator.target);
            for condition in &generator.ifs {
                self.visit_expr(condition);
            }
        }
        for element in elements {
            self.visit_expr(element);
        }
    }

    // A nested scope runs only its first iterator in this frame, unless it
    // is inlined.
    fn nested(&mut self, expr: &Expr, generators: &[Comprehension], elements: &[&Expr]) {
        let inlined =
            self.frames.python >= PythonVersion::PY312 && !matches!(expr, Expr::Generator(_));
        if inlined {
            self.generators(generators, elements, false);
        } else if let Some(first) = generators.first() {
            self.visit_expr(&first.iter);
        }
    }
}

impl<'a> Visitor<'a> for Order<'_, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Assign(assign) => {
                self.visit_expr(&assign.value);
                for target in &assign.targets {
                    self.visit_expr(target);
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.visit_expr(value);
                }
                self.visit_expr(&assign.target);
            }
            Stmt::For(stmt) => {
                self.visit_expr(&stmt.iter);
                self.visit_expr(&stmt.target);
                self.visit_body(&stmt.body);
                self.visit_body(&stmt.orelse);
            }
            Stmt::FunctionDef(def) => {
                for decorator in &def.decorator_list {
                    self.visit_expr(&decorator.expression);
                }
                for parameter in def.parameters.iter_non_variadic_params() {
                    if let Some(default) = parameter.default() {
                        self.visit_expr(default);
                    }
                }
                self.names.push(def.name.to_string());
            }
            Stmt::ClassDef(class) => self.names.push(class.name.to_string()),
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_alias(&mut self, alias: &'a Alias) {
        let bound = alias.asname.as_ref().map_or_else(
            || alias.name.split('.').next().unwrap_or_default(),
            |asname| asname.as_str(),
        );
        self.names.push(bound.to_owned());
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) => self.names.push(name.id.to_string()),
            Expr::Named(named) => {
                self.visit_expr(&named.value);
                self.visit_expr(&named.target);
            }
            Expr::Lambda(lambda) => {
                for parameter in lambda
                    .parameters
                    .iter()
                    .flat_map(|p| p.iter_non_variadic_params())
                {
                    if let Some(default) = parameter.default() {
                        self.visit_expr(default);
                    }
                }
            }
            Expr::ListComp(comp) => self.nested(expr, &comp.generators, &[&comp.elt]),
            Expr::SetComp(comp) => self.nested(expr, &comp.generators, &[&comp.elt]),
            Expr::DictComp(comp) => self.nested(expr, &comp.generators, &entry(comp)),
            Expr::Generator(generator) => {
                self.nested(expr, &generator.generators, &[&generator.elt]);
            }
            _ => visitor::walk_expr(self, expr),
        }
    }
}
