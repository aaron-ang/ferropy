mod calls;
mod collection;
mod expressions;
mod statements;

pub(super) use collection::collect;

use std::collections::HashMap;

use ruff_python_ast::{
    Expr, PythonVersion, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::HasDefinition as _;

use super::{
    Cause, Effect, Invocation, Phase, Value, Values,
    graph::{Body, Engine},
};

struct Collector<'e, 'a, 'db> {
    engine: &'e mut Engine<'a, 'db>,
    node: usize,
    class_depth: usize,
}

fn plain() -> Values {
    Values::from([Value::Plain])
}
fn unknown() -> Values {
    Values::from([Value::Unknown])
}

impl<'a> Collector<'_, 'a, '_> {
    fn module(&self) -> usize {
        self.engine.bodies[self.node].0
    }
    fn record(&mut self, node: &impl Ranged, effect: Effect, cause: Cause) {
        self.engine.record(self.node, node.range(), effect, cause);
    }
    fn uncertain(&mut self, node: &impl Ranged, cause: Cause) {
        self.record(node, Effect::Unknown, cause);
    }
    fn version(&self) -> PythonVersion {
        let model = &self.engine.program.modules[self.module()].model;
        model
            .program_file()
            .program(model.db())
            .python_version(model.db())
    }

    fn lifetime(&mut self, node: &impl Ranged, values: &Values) {
        if values
            .iter()
            .any(|value| !matches!(value, Value::Plain | Value::Function(_, _)))
        {
            self.uncertain(node, Cause::Lifetime);
        }
    }

    fn target(&mut self, target: &'a Expr, values: &Values) {
        match target {
            Expr::Name(name) => self
                .engine
                .bind_at(self.node, self.module(), name.range(), values),
            Expr::Tuple(tuple) => {
                for element in &tuple.elts {
                    self.target(element, &unknown());
                }
                self.uncertain(target, Cause::Protocol);
            }
            Expr::List(list) => {
                for element in &list.elts {
                    self.target(element, &unknown());
                }
                self.uncertain(target, Cause::Protocol);
            }
            _ => {
                self.uncertain(target, Cause::Protocol);
                visitor::walk_expr(self, target);
            }
        }
        self.lifetime(target, values);
    }

    fn arguments(&mut self, function: usize, args: &[Values], keywords: &HashMap<String, Values>) {
        let (module, _, body) = self.engine.bodies[function];
        let parameters = match body {
            Body::Function(def) => &*def.parameters,
            Body::Lambda(lambda) => {
                let Some(parameters) = &lambda.parameters else {
                    return;
                };
                parameters
            }
            _ => return,
        };
        let model = &self.engine.program.modules[module].model;
        let declaration = self.engine.contexts.frames[function].declaration;
        let environment = self.engine.contexts.frames[function]
            .environment
            .unwrap_or(module);
        for (position, parameter) in parameters.iter_non_variadic_params().enumerate() {
            let definition = parameter.parameter.definition(model);
            let range = definition
                .focus_range(model.db(), &self.engine.program.modules[module].parsed)
                .range();
            let values = args
                .get(position)
                .or_else(|| keywords.get(parameter.name().as_str()))
                .cloned()
                .or_else(|| {
                    self.engine
                        .contexts
                        .defaults
                        .get(&(environment, declaration, range))
                        .cloned()
                })
                .unwrap_or_else(unknown);
            self.engine.bind(function, definition, &values);
        }
    }

    fn default(
        &mut self,
        function: usize,
        parameter: &ruff_python_ast::Parameter,
        values: &Values,
    ) {
        let model = &self.engine.program.modules[self.module()].model;
        let definition = parameter.definition(model);
        let range = definition
            .focus_range(
                model.db(),
                &self.engine.program.modules[self.module()].parsed,
            )
            .range();
        let known = self
            .engine
            .contexts
            .defaults
            .entry((self.node, function, range))
            .or_default();
        let before = known.len();
        known.extend(values.iter().cloned());
        self.engine.changed |= known.len() != before;
    }

    fn activate(
        &mut self,
        values: &Values,
        phase: Phase,
        invocation: Invocation,
        node: &impl Ranged,
        args: &[Values],
        keywords: &HashMap<String, Values>,
    ) -> Values {
        let mut result = Values::new();
        for value in values {
            match value {
                Value::BoundFunction(function, environment, site) if phase == Phase::Immediate => {
                    let mut bound = vec![
                        self.engine
                            .receivers
                            .get(site)
                            .cloned()
                            .unwrap_or_else(unknown),
                    ];
                    bound.extend_from_slice(args);
                    result.extend(self.activate(
                        &Values::from([Value::Function(*function, *environment)]),
                        phase,
                        invocation,
                        node,
                        &bound,
                        keywords,
                    ));
                }
                Value::Function(function, environment) if phase == Phase::Immediate => {
                    let body = self.engine.bodies[*function].2;
                    let sensitive = match body {
                        Body::Function(def) => !def.parameters.is_empty(),
                        Body::Lambda(lambda) => lambda
                            .parameters
                            .as_ref()
                            .is_some_and(|parameters| !parameters.is_empty()),
                        _ => false,
                    };
                    let function = self.engine.activation(
                        self.node,
                        node.range(),
                        *function,
                        *environment,
                        sensitive,
                    );
                    self.arguments(function, args, keywords);
                    let deferred = match body {
                        Body::Function(def) => function_phase(def),
                        _ => Phase::Immediate,
                    };
                    if deferred == Phase::Immediate {
                        self.engine.edge(self.node, function, phase, invocation);
                        result.extend(self.engine.returns[function].iter().cloned());
                    } else {
                        result.insert(Value::Deferred(function, deferred));
                    }
                }
                Value::Deferred(function, expected) if phase == *expected => {
                    self.engine.edge(self.node, *function, phase, invocation);
                    if phase == Phase::Iterated {
                        result.extend(self.engine.yields[*function].iter().cloned());
                    } else {
                        result.extend(self.engine.returns[*function].iter().cloned());
                    }
                }
                Value::Plain => {
                    result.insert(Value::Plain);
                }
                _ => {
                    self.uncertain(node, Cause::OpaqueCall);
                    result.insert(Value::Unknown);
                }
            }
        }
        result
    }
}

pub(super) fn function_phase(def: &StmtFunctionDef) -> Phase {
    struct Yield(bool);
    impl<'a> Visitor<'a> for Yield {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if !matches!(stmt, Stmt::FunctionDef(_) | Stmt::ClassDef(_)) {
                visitor::walk_stmt(self, stmt);
            }
        }
        fn visit_expr(&mut self, expr: &'a Expr) {
            if matches!(expr, Expr::Yield(_) | Expr::YieldFrom(_)) {
                self.0 = true;
            } else if !matches!(expr, Expr::Lambda(_) | Expr::Generator(_)) {
                visitor::walk_expr(self, expr);
            }
        }
    }
    let mut yielded = Yield(false);
    yielded.visit_body(&def.body);
    if yielded.0 {
        Phase::Iterated
    } else if def.is_async {
        Phase::Awaited
    } else {
        Phase::Immediate
    }
}
