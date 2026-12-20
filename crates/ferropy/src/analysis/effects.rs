use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashMap},
};

use ruff_python_ast::{
    Expr, ExprCall, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::Definition;
use ty_python_semantic::{HasDefinition as _, HasType as _, SemanticModel};

use crate::program::Program;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    Thread,
    Process,
    Suspend,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Origin {
    module: usize,
    range: TextRange,
    effect: Effect,
}

impl Ord for Origin {
    fn cmp(&self, other: &Self) -> Ordering {
        (
            self.module,
            self.range.start(),
            self.range.end(),
            self.effect,
        )
            .cmp(&(
                other.module,
                other.range.start(),
                other.range.end(),
                other.effect,
            ))
    }
}

impl PartialOrd for Origin {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Default)]
struct Node {
    effects: BTreeSet<Origin>,
    calls: BTreeSet<usize>,
}

struct Graph {
    nodes: Vec<Node>,
}

fn definition<'db>(model: &SemanticModel<'db>, expr: &Expr) -> Option<Definition<'db>> {
    expr.inferred_type(model)?
        .definition(model.db(), &model.program_environment())?
        .definition()
}

fn identity(model: &SemanticModel<'_>, expr: &Expr) -> Option<(&'static str, String)> {
    const MODULES: [&str; 9] = [
        "_thread",
        "threading",
        "concurrent.futures._base",
        "concurrent.futures.thread",
        "concurrent.futures.process",
        "asyncio.threads",
        "asyncio.base_events",
        "asyncio.events",
        "asyncio.tasks",
    ];
    let db = model.db();
    let def = definition(model, expr)?;
    let file = def.file(db);
    file.path(db).as_vendored_path()?;
    let module = MODULES.into_iter().find(|module| {
        model
            .resolve_module(Some(module), 0)
            .and_then(|resolved| resolved.file(db))
            == Some(file)
    })?;
    Some((module, def.name(db)?.clone()))
}

struct Collector<'a, 'db> {
    program: &'a Program<'db>,
    functions: &'a HashMap<Definition<'db>, usize>,
    module: usize,
    node: &'a mut Node,
}

impl Collector<'_, '_> {
    fn record(&mut self, range: TextRange, effects: &[Effect]) {
        self.node
            .effects
            .extend(effects.iter().map(|&effect| Origin {
                module: self.module,
                range,
                effect,
            }));
    }

    fn callback(&mut self, expr: Option<&Expr>, range: TextRange) {
        let model = &self.program.modules[self.module].model;
        if let Some(index) = expr
            .and_then(|expr| definition(model, expr))
            .and_then(|def| self.functions.get(&def))
        {
            self.node.calls.insert(*index);
        } else {
            self.record(range, &[Effect::Unknown]);
        }
    }

    fn call(&mut self, call: &ExprCall) {
        let model = &self.program.modules[self.module].model;
        if let Some(index) = definition(model, &call.func).and_then(|def| self.functions.get(&def))
        {
            self.node.calls.insert(*index);
            for arg in call
                .arguments
                .args
                .iter()
                .chain(call.arguments.keywords.iter().map(|keyword| &keyword.value))
            {
                if let Some(index) = definition(model, arg).and_then(|def| self.functions.get(&def))
                {
                    self.node.calls.insert(*index);
                }
            }
            return;
        }
        let Some((module, name)) = identity(model, &call.func) else {
            self.record(call.range(), &[Effect::Unknown]);
            return;
        };
        match (module, name.as_str()) {
            ("_thread", "start_new_thread" | "start_joinable_thread")
            | ("asyncio.threads", "to_thread") => {
                self.record(call.range(), &[Effect::Thread]);
                self.callback(call.arguments.args.first(), call.range());
            }
            ("concurrent.futures._base", "submit" | "map") => {
                let receiver = match call.func.as_ref() {
                    Expr::Attribute(attr) => identity(model, &attr.value),
                    _ => None,
                };
                match receiver
                    .as_ref()
                    .map(|(module, name)| (*module, name.as_str()))
                {
                    Some(("concurrent.futures.thread", "ThreadPoolExecutor")) => {
                        self.record(call.range(), &[Effect::Thread]);
                    }
                    Some(("concurrent.futures.process", "ProcessPoolExecutor")) => {
                        self.record(call.range(), &[Effect::Thread, Effect::Process]);
                    }
                    _ => self.record(
                        call.range(),
                        &[Effect::Thread, Effect::Process, Effect::Unknown],
                    ),
                }
                self.callback(call.arguments.args.first(), call.range());
            }
            ("threading", "start")
            | (
                "asyncio.base_events" | "asyncio.events",
                "getaddrinfo" | "getnameinfo" | "run_in_executor",
            ) => {
                self.record(call.range(), &[Effect::Thread, Effect::Unknown]);
            }
            ("asyncio.tasks", "sleep") => {}
            _ => self.record(call.range(), &[Effect::Unknown]),
        }
    }
}

impl<'ast> Visitor<'ast> for Collector<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        match stmt {
            Stmt::FunctionDef(function) => {
                if function.returns.is_some()
                    || !function.decorator_list.is_empty()
                    || !function.parameters.posonlyargs.is_empty()
                    || !function.parameters.args.is_empty()
                    || !function.parameters.kwonlyargs.is_empty()
                    || function.parameters.vararg.is_some()
                    || function.parameters.kwarg.is_some()
                {
                    self.record(function.range(), &[Effect::Unknown]);
                }
            }
            Stmt::ClassDef(class) => self.record(class.range(), &[Effect::Unknown]),
            Stmt::Import(import) => {
                for alias in &import.names {
                    let modules = self.program.import_alias(self.module, alias);
                    if modules.is_empty() {
                        self.record(alias.range(), &[Effect::Unknown]);
                    }
                    self.node.calls.extend(modules);
                }
            }
            Stmt::ImportFrom(import) => {
                let modules = self.program.import_from(self.module, import);
                if modules.is_empty() {
                    self.record(import.range(), &[Effect::Unknown]);
                }
                self.node.calls.extend(modules);
            }
            Stmt::Expr(_) | Stmt::Assign(_) | Stmt::Return(_) | Stmt::Pass(_) => {
                visitor::walk_stmt(self, stmt);
            }
            _ => {
                self.record(stmt.range(), &[Effect::Unknown]);
                visitor::walk_stmt(self, stmt);
            }
        }
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        match expr {
            Expr::Call(call) => self.call(call),
            Expr::Await(awaited) => self.record(awaited.range(), &[Effect::Suspend]),
            Expr::Lambda(lambda) => {
                self.record(lambda.range(), &[Effect::Unknown]);
                return;
            }
            Expr::Name(_)
            | Expr::NumberLiteral(_)
            | Expr::StringLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_)
            | Expr::Tuple(_)
            | Expr::List(_) => {}
            _ => self.record(expr.range(), &[Effect::Unknown]),
        }
        visitor::walk_expr(self, expr);
    }
}

impl Graph {
    fn analyze(program: &Program<'_>) -> Self {
        let mut nodes: Vec<_> = program.modules.iter().map(|_| Node::default()).collect();
        let mut functions = HashMap::new();
        let mut bodies = Vec::new();
        for (module, source) in program.modules.iter().enumerate() {
            for stmt in source.parsed.suite() {
                if let Stmt::FunctionDef(function) = stmt {
                    functions.insert(function.definition(&source.model), nodes.len());
                    bodies.push((module, function));
                    nodes.push(Node::default());
                }
            }
        }
        for (module, source) in program.modules.iter().enumerate() {
            let mut collector = Collector {
                program,
                functions: &functions,
                module,
                node: &mut nodes[module],
            };
            for stmt in source.parsed.suite() {
                collector.visit_stmt(stmt);
            }
        }
        for (offset, (module, function)) in bodies.iter().enumerate() {
            let mut collector = Collector {
                program,
                functions: &functions,
                module: *module,
                node: &mut nodes[program.modules.len() + offset],
            };
            for stmt in &function.body {
                collector.visit_stmt(stmt);
            }
        }
        loop {
            let old: Vec<_> = nodes.iter().map(|node| node.effects.clone()).collect();
            let mut changed = false;
            for node in &mut nodes {
                for &callee in &node.calls {
                    let before = node.effects.len();
                    node.effects.extend(&old[callee]);
                    changed |= before != node.effects.len();
                }
            }
            if !changed {
                break;
            }
        }
        Self { nodes }
    }
}

#[cfg(test)]
mod tests;
