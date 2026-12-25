use std::collections::{BTreeSet, HashMap, HashSet};

use petgraph::{algo, graphmap::DiGraphMap};
use ruff_python_ast::{
    Expr, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{definition::Definition, place::ScopedPlaceId, scope::NodeWithScopeRef};
use ty_python_semantic::HasDefinition as _;

use super::{
    Analysis, Argument, Cause, Effect, Invocation, Origin, Phase, Summary, Value, Values,
    context::Contexts, lower,
};
use crate::program::Program;

#[derive(Clone, Copy)]
pub(super) enum Body<'a> {
    Module,
    Function(&'a StmtFunctionDef),
    Lambda(&'a ruff_python_ast::ExprLambda),
    Generator(&'a ruff_python_ast::ExprGenerator),
    Site,
    Bound,
}

#[derive(Clone, Default)]
pub(super) struct Inputs {
    pub args: Vec<Values>,
    pub keywords: HashMap<String, Values>,
    pub receiver: Values,
}

#[derive(Clone)]
pub(super) struct Site {
    pub target: (String, String),
    pub summary: Summary,
    pub inputs: Inputs,
    pub retained: Values,
}

pub(super) struct Engine<'a, 'db> {
    pub program: &'a Program<'db>,
    pub bodies: Vec<(usize, TextRange, Body<'a>)>,
    pub definitions: HashMap<Definition<'db>, usize>,
    pub bindings: HashMap<(usize, usize, TextRange), Values>,
    pub pending: HashSet<(usize, usize, TextRange)>,
    pub contexts: Contexts<'db>,
    pub yields: Vec<Values>,
    pub returns: Vec<Values>,
    pub effects: Vec<BTreeSet<Origin>>,
    pub edges: DiGraphMap<usize, BTreeSet<(Phase, Invocation)>>,
    pub sites: HashMap<usize, Site>,
    pub iterators: HashMap<usize, Values>,
    pub locations: HashMap<(usize, TextRange), usize>,
    pub external_locations: HashMap<(usize, TextRange, String, String), usize>,
    pub globals: HashMap<(usize, ScopedPlaceId), usize>,
    pub method_locations: HashMap<(usize, TextRange, usize), usize>,
    pub receivers: HashMap<usize, Values>,
    pub external_methods: HashMap<(usize, TextRange, String, String), usize>,
    pub changed: bool,
}

impl<'a, 'db> Engine<'a, 'db> {
    fn propagate(&mut self) {
        // Propagate execution reachability through recursive call groups without
        // interpreting a recursive function by recursively walking its AST.
        for component in algo::kosaraju_scc(&self.edges) {
            loop {
                let mut changed = false;
                for &caller in &component {
                    for target in self.edges.neighbors(caller).collect::<Vec<_>>() {
                        let effects = self.effects[target].clone();
                        let before = self.effects[caller].len();
                        self.effects[caller].extend(effects);
                        changed |= before != self.effects[caller].len();
                    }
                }
                if !changed {
                    break;
                }
            }
        }
    }

    pub fn node(&mut self, module: usize, range: TextRange, body: Body<'a>) -> usize {
        let id = self.bodies.len();
        self.bodies.push((module, range, body));
        self.returns.push(Values::new());
        self.yields.push(Values::new());
        self.contexts.node(id);
        self.effects.push(BTreeSet::new());
        self.edges.add_node(id);
        self.changed = true;
        id
    }

    pub fn record(&mut self, node: usize, range: TextRange, effect: Effect, cause: Cause) {
        self.changed |= self.effects[node].insert(Origin {
            module: self.bodies[node].0,
            range,
            effect,
            cause,
        });
    }

    pub fn edge(&mut self, caller: usize, target: usize, phase: Phase, invocation: Invocation) {
        if !self.contexts.frames[target].active {
            self.contexts.frames[target].active = true;
            self.changed = true;
        }
        if let Some(kinds) = self.edges.edge_weight_mut(caller, target) {
            self.changed |= kinds.insert((phase, invocation));
        } else {
            self.edges
                .add_edge(caller, target, BTreeSet::from([(phase, invocation)]));
            self.changed = true;
        }
    }

    pub fn bind(&mut self, node: usize, definition: Definition<'db>, values: &Values) {
        let db = self.program.modules[0].model.db();
        if let Some(module) = self.program.module_index(definition.file(db))
            && let Some(environment) = self.environment(node, definition.scope(db))
        {
            let range = definition
                .focus_range(db, &self.program.modules[module].parsed)
                .range();
            self.bind_at(environment, module, range, values);
        }
    }

    pub fn bind_at(
        &mut self,
        environment: usize,
        module: usize,
        range: TextRange,
        values: &Values,
    ) {
        let known = self
            .bindings
            .entry((environment, module, range))
            .or_default();
        let before = known.len();
        known.extend(values.iter().cloned());
        self.changed |= before != known.len();
    }

    pub fn yielded(&mut self, node: usize, values: &Values) {
        let before = self.yields[node].len();
        self.yields[node].extend(values.iter().cloned());
        self.changed |= before != self.yields[node].len();
    }

    pub fn result(&mut self, node: usize, values: &Values) {
        let before = self.returns[node].len();
        self.returns[node].extend(values.iter().cloned());
        self.changed |= before != self.returns[node].len();
    }

    pub fn site(
        &mut self,
        caller: usize,
        range: TextRange,
        target: (String, String),
        summary: Summary,
        inputs: Inputs,
    ) -> usize {
        let module = self.bodies[caller].0;
        let key = (caller, range, target.0.clone(), target.1.clone());
        let id = if let Some(&id) = self.external_locations.get(&key) {
            id
        } else {
            let id = self.node(module, range, Body::Site);
            self.contexts.frames[id].root = self.contexts.frames[caller].root;
            self.contexts.frames[id].environment = Some(caller);
            self.external_locations.insert(key, id);
            self.sites.insert(
                id,
                Site {
                    target,
                    summary,
                    inputs: Inputs::default(),
                    retained: Values::new(),
                },
            );
            id
        };
        let Inputs {
            args,
            keywords,
            receiver,
        } = inputs;
        let site = self.sites.get_mut(&id).expect("registered site");
        while site.inputs.args.len() < args.len() {
            site.inputs.args.push(Values::new());
        }
        for (known, new) in site.inputs.args.iter_mut().zip(args) {
            let before = known.len();
            known.extend(new);
            self.changed |= known.len() != before;
        }
        for (key, new) in keywords {
            let known = site.inputs.keywords.entry(key).or_default();
            let before = known.len();
            known.extend(new);
            self.changed |= known.len() != before;
        }
        let before = site.inputs.receiver.len();
        site.inputs.receiver.extend(receiver);
        self.changed |= site.inputs.receiver.len() != before;
        let mut retained = Values::new();
        for argument in summary.retains {
            retained.extend(self.argument(id, *argument));
        }
        let site = self.sites.get_mut(&id).expect("registered site");
        let before = site.retained.len();
        site.retained.extend(retained);
        self.changed |= site.retained.len() != before;
        id
    }

    pub fn method(
        &mut self,
        caller: usize,
        range: TextRange,
        function: usize,
        environment: usize,
        values: &Values,
    ) -> Value {
        let module = self.bodies[caller].0;
        let key = (caller, range, function);
        let id = if let Some(&id) = self.method_locations.get(&key) {
            id
        } else {
            let id = self.node(module, range, Body::Bound);
            self.method_locations.insert(key, id);
            id
        };
        let known = self.receivers.entry(id).or_default();
        let before = known.len();
        known.extend(values.iter().cloned());
        self.changed |= known.len() != before;
        Value::BoundFunction(function, environment, id)
    }

    pub fn external_method(
        &mut self,
        caller: usize,
        range: TextRange,
        target: (String, String),
        values: &Values,
    ) -> Value {
        let key = (caller, range, target.0.clone(), target.1.clone());
        let id = if let Some(&id) = self.external_methods.get(&key) {
            id
        } else {
            let id = self.node(self.bodies[caller].0, range, Body::Bound);
            self.external_methods.insert(key, id);
            id
        };
        let known = self.receivers.entry(id).or_default();
        let before = known.len();
        known.extend(values.iter().cloned());
        self.changed |= known.len() != before;
        Value::BoundExternal(target.0, target.1, id)
    }

    pub fn argument(&self, site: usize, argument: Argument) -> Values {
        let site = &self.sites[&site];
        match argument {
            Argument::Position(index) => site.inputs.args.get(index).cloned().unwrap_or_default(),
            Argument::Keyword(name) => site.inputs.keywords.get(name).cloned().unwrap_or_default(),
            Argument::Parameter { position, name } => site
                .inputs
                .args
                .get(position)
                .or_else(|| site.inputs.keywords.get(name))
                .cloned()
                .unwrap_or_default(),
            Argument::Receiver => site
                .inputs
                .receiver
                .iter()
                .flat_map(|value| match value {
                    Value::Retained(id) => self.sites[id].retained.clone(),
                    _ => Values::from([Value::Unknown]),
                })
                .collect(),
        }
    }
}

struct Index<'e, 'a, 'db> {
    engine: &'e mut Engine<'a, 'db>,
    module: usize,
}
impl<'a> Index<'_, 'a, '_> {
    fn scope(&mut self, id: usize, node: NodeWithScopeRef<'a>) {
        let model = &self.engine.program.modules[self.module].model;
        let db = model.db();
        let index = ty_python_core::semantic_index(db, model.program_file());
        if let Some(file_scope) = index.try_node_scope(node) {
            let scope = file_scope.to_scope_id(db, model.program_file());
            self.engine.contexts.scopes.insert(scope, id);
            if !self.engine.contexts.declarations.contains_key(&id)
                && let Some(parent) = scope.scope(db).parent()
            {
                self.engine
                    .contexts
                    .declarations
                    .insert(id, parent.to_scope_id(db, model.program_file()));
            }
        }
    }
}

impl<'a> Visitor<'a> for Index<'_, 'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if let Stmt::FunctionDef(def) = stmt {
            let definition = def.definition(&self.engine.program.modules[self.module].model);
            let id = self
                .engine
                .node(self.module, def.range(), Body::Function(def));
            self.engine.definitions.insert(definition, id);
            self.engine.contexts.declarations.insert(
                id,
                definition.scope(self.engine.program.modules[self.module].model.db()),
            );
            self.scope(id, NodeWithScopeRef::Function(def));
            visitor::walk_stmt(self, stmt);
        } else {
            visitor::walk_stmt(self, stmt);
        }
    }
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Generator(generator) = expr {
            let id = self
                .engine
                .node(self.module, generator.range(), Body::Generator(generator));
            self.engine
                .locations
                .insert((self.module, generator.range()), id);
            self.scope(id, NodeWithScopeRef::GeneratorExpression(generator));
        }
        if let Expr::Lambda(lambda) = expr {
            let id = self
                .engine
                .node(self.module, lambda.range(), Body::Lambda(lambda));
            self.engine
                .locations
                .insert((self.module, lambda.range()), id);
            self.scope(id, NodeWithScopeRef::Lambda(lambda));
        }
        visitor::walk_expr(self, expr);
    }
}

pub(super) fn analyze(program: &Program<'_>) -> Analysis {
    let mut engine = Engine {
        program,
        bodies: Vec::new(),
        definitions: HashMap::new(),
        bindings: HashMap::new(),
        pending: HashSet::new(),
        contexts: Contexts::default(),
        yields: Vec::new(),
        returns: Vec::new(),
        effects: Vec::new(),
        edges: DiGraphMap::new(),
        sites: HashMap::new(),
        iterators: HashMap::new(),
        locations: HashMap::new(),
        external_locations: HashMap::new(),
        globals: HashMap::new(),
        method_locations: HashMap::new(),
        receivers: HashMap::new(),
        external_methods: HashMap::new(),
        changed: false,
    };
    for (module, source) in program.modules.iter().enumerate() {
        engine.node(module, TextRange::default(), Body::Module);
        let db = source.model.db();
        let scope = ty_python_core::global_scope(db, source.model.program_file());
        for (_, definition, _) in ty_python_core::use_def_map(db, scope).definitions_with_usage() {
            if definition
                .kind(db)
                .category(source.model.file().is_stub(db), &source.parsed)
                .is_binding()
            {
                *engine
                    .globals
                    .entry((module, definition.place(db)))
                    .or_default() += 1;
            }
        }
    }
    for (module, source) in program.modules.iter().enumerate() {
        let mut index = Index {
            engine: &mut engine,
            module,
        };
        index.visit_body(source.parsed.suite());
    }
    engine.initialize_contexts();
    loop {
        engine.changed = false;
        for node in 0..engine.bodies.len() {
            if engine.contexts.frames[node].active {
                lower::collect(&mut engine, node);
            }
        }
        if engine.contexts.restart {
            engine.reset_facts();
            continue;
        }
        if !engine.changed {
            let mut missing = false;
            for key in engine.pending.clone() {
                let values = engine.bindings.entry(key).or_default();
                if values.is_empty() {
                    values.insert(Value::Unknown);
                    missing = true;
                }
            }
            if !missing {
                break;
            }
        }
    }
    engine.propagate();
    Analysis {
        modules: engine.effects[..program.modules.len()]
            .iter()
            .map(|values| values.iter().copied().collect())
            .collect(),
        functions: engine
            .bodies
            .iter()
            .enumerate()
            .filter(|(id, (_, _, body))| {
                matches!(body, Body::Function(_)) && engine.contexts.frames[*id].declaration == *id
            })
            .map(|(id, (module, range, _))| {
                (
                    (*module, *range),
                    engine.effects[id].iter().copied().collect(),
                )
            })
            .collect(),
    }
}
