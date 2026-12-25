use std::collections::{HashMap, HashSet};

use ruff_text_size::{Ranged as _, TextRange};
use ty_python_core::{definition::Definition, scope::ScopeId};

use super::{
    Value, Values,
    graph::{Body, Engine, Inputs},
};

#[derive(Clone)]
pub(super) struct Frame {
    pub root: usize,
    pub declaration: usize,
    pub environment: Option<usize>,
    pub active: bool,
    pub creator: Option<usize>,
}
// Keys exclude dynamic call chains and receiver identities. Environments follow
// enclosing AST scopes; blocked frames degrade once and survive fact resets.
#[derive(Default)]
pub(super) struct Contexts<'db> {
    pub frames: Vec<Frame>,
    pub activations: HashMap<(usize, usize, TextRange, usize, usize), usize>,
    pub scopes: HashMap<ScopeId<'db>, usize>,
    pub declarations: HashMap<usize, ScopeId<'db>>,
    pub defaults: HashMap<(usize, usize, TextRange), Values>,
    pub blocked: HashSet<usize>,
    pub restart: bool,
}

impl Contexts<'_> {
    pub fn node(&mut self, id: usize) {
        self.frames.push(Frame {
            root: id,
            declaration: id,
            environment: None,
            active: false,
            creator: None,
        });
    }
}

impl<'db> Engine<'_, 'db> {
    fn scope_owner(&self, mut scope: ScopeId<'db>) -> usize {
        let db = self.program.modules[0].model.db();
        loop {
            if let Some(&owner) = self.contexts.scopes.get(&scope) {
                return owner;
            }
            let Some(parent) = scope.scope(db).parent() else {
                return self
                    .program
                    .module_index(scope.file(db))
                    .expect("loaded lexical scope");
            };
            scope = parent.to_scope_id(db, scope.program_file(db));
        }
    }

    pub fn environment(&self, mut node: usize, scope: ScopeId<'db>) -> Option<usize> {
        let owner = self.scope_owner(scope);
        if owner < self.program.modules.len() {
            return Some(owner);
        }
        loop {
            if self.contexts.frames[node].declaration == owner {
                return Some(node);
            }
            node = self.contexts.frames[node].environment?;
        }
    }

    pub fn function_value(&self, node: usize, function: usize) -> Value {
        let Some(&scope) = self.contexts.declarations.get(&function) else {
            return Value::Unknown;
        };
        self.environment(node, scope)
            .map_or(Value::Unknown, |environment| {
                Value::Function(function, environment)
            })
    }

    pub fn activation(
        &mut self,
        caller: usize,
        range: TextRange,
        function: usize,
        environment: usize,
        sensitive: bool,
    ) -> usize {
        let module = self.bodies[caller].0;
        let root = self.contexts.frames[caller].root;
        let key = (root, module, range, function, environment);
        if let Some(&id) = self.contexts.activations.get(&key) {
            if sensitive
                && self.contexts.frames[id].creator != Some(caller)
                && self.contexts.blocked.insert(id)
            {
                self.contexts.restart = true;
            }
            return id;
        }
        let (module, range, body) = self.bodies[function];
        let id = self.node(module, range, body);
        self.contexts.frames[id] = Frame {
            root,
            declaration: function,
            environment: Some(environment),
            active: false,
            creator: Some(caller),
        };
        self.contexts.activations.insert(key, id);
        id
    }

    pub fn binding(&self, node: usize, definition: Definition<'db>) -> Values {
        let db = self.program.modules[0].model.db();
        let Some(module) = self.program.module_index(definition.file(db)) else {
            return Values::new();
        };
        let Some(environment) = self.environment(node, definition.scope(db)) else {
            return Values::from([Value::Unknown]);
        };
        if self.contexts.blocked.contains(&environment) {
            return Values::from([Value::Unknown]);
        }
        let range = definition
            .focus_range(db, &self.program.modules[module].parsed)
            .range();
        self.bindings
            .get(&(environment, module, range))
            .cloned()
            .unwrap_or_default()
    }

    pub fn initialize_contexts(&mut self) {
        for id in 0..self.bodies.len() {
            let body = self.bodies[id].2;
            if matches!(body, Body::Module | Body::Function(_)) {
                self.contexts.frames[id].active = true;
            }
            if let Some(&scope) = self.contexts.declarations.get(&id) {
                let owner = self.scope_owner(scope);
                if owner != id {
                    self.contexts.frames[id].environment = Some(owner);
                }
            }
        }
    }

    pub fn reset_facts(&mut self) {
        self.bindings.clear();
        self.pending.clear();
        for values in &mut self.returns {
            values.clear();
        }
        for values in &mut self.yields {
            values.clear();
        }
        for effects in &mut self.effects {
            effects.clear();
        }
        self.edges.clear();
        self.iterators.clear();
        self.receivers.clear();
        self.contexts.defaults.clear();
        for site in self.sites.values_mut() {
            site.inputs = Inputs::default();
            site.retained.clear();
        }
        for (id, frame) in self.contexts.frames.iter_mut().enumerate() {
            frame.active = frame.declaration == id
                && matches!(self.bodies[id].2, Body::Module | Body::Function(_));
        }
        self.contexts.restart = false;
        self.changed = true;
    }
}
