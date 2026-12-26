use std::collections::HashMap;

use ruff_python_ast::{ExprGenerator, ExprLambda, StmtFunctionDef, visitor::Visitor as _};
use ruff_text_size::Ranged;
use ty_python_semantic::HasDefinition as _;

use super::super::{
    Cause, Effect, Invocation, Phase,
    graph::{Body, Engine},
};
use super::{Collector, plain, unknown};
use crate::analysis;

pub(in super::super) fn collect(engine: &mut Engine<'_, '_>, node: usize) {
    let (module, range, body) = engine.bodies[node];
    if engine.contexts.blocked.contains(&node) {
        engine.record(node, range, Effect::Unknown, Cause::DynamicBinding);
        engine.result(node, &unknown());
        engine.yielded(node, &unknown());
        return;
    }
    match body {
        Body::Module => {
            let suite = engine.program.modules[module].parsed.suite();
            Collector {
                engine,
                node,
                class_depth: 0,
            }
            .visit_body(suite);
        }
        Body::Function(def) => function(engine, node, def),
        Body::Lambda(lambda) => collect_lambda(engine, node, lambda),
        Body::Generator(generator) => collect_generator(engine, node, generator),
        Body::Bound => {}
        Body::Site => {
            let site = engine.sites[&node].clone();
            for &effect in site.summary.effects {
                engine.record(
                    node,
                    range,
                    effect,
                    Cause::Primitive("verified runtime primitive"),
                );
            }
            if !site.summary.complete {
                engine.record(node, range, Effect::Unknown, Cause::OpaqueCall);
            }
            let mut collector = Collector {
                engine,
                node,
                class_depth: 0,
            };
            for callback in site.summary.callbacks {
                let values = collector.engine.argument(node, callback.argument);
                if !values.is_empty() {
                    collector.activate(
                        &values,
                        callback.phase,
                        callback.invocation,
                        &range,
                        &[],
                        &HashMap::new(),
                    );
                }
            }
        }
    }
}

fn function<'a>(engine: &mut Engine<'a, '_>, node: usize, def: &'a StmtFunctionDef) {
    let module = engine.bodies[node].0;
    let model = &engine.program.modules[module].model;
    if engine.contexts.frames[node].declaration == node {
        for parameter in def.parameters.iter_non_variadic_params() {
            engine.bind(node, parameter.parameter.definition(model), &unknown());
            let environment = engine.contexts.frames[node].environment.unwrap_or(module);
            let definition = parameter.parameter.definition(model);
            let focus = definition
                .focus_range(model.db(), &engine.program.modules[module].parsed)
                .range();
            if let Some(default) = engine
                .contexts
                .defaults
                .get(&(environment, node, focus))
                .cloned()
            {
                engine.bind(node, definition, &default);
            }
        }
    }
    if !def.parameters.is_empty() {
        engine.record(
            node,
            def.parameters.range(),
            Effect::Unknown,
            Cause::Lifetime,
        );
    }
    if !analysis::flow::always_returns(
        &engine.program.modules[engine.bodies[node].0].model,
        &def.body,
    ) {
        engine.result(node, &plain());
    }
    Collector {
        engine,
        node,
        class_depth: 0,
    }
    .visit_body(&def.body);
}

fn collect_lambda<'a>(engine: &mut Engine<'a, '_>, node: usize, lambda: &'a ExprLambda) {
    let module = engine.bodies[node].0;
    if let Some(parameters) = &lambda.parameters {
        let model = &engine.program.modules[module].model;
        if engine.contexts.frames[node].declaration == node {
            for parameter in parameters.iter_non_variadic_params() {
                engine.bind(node, parameter.parameter.definition(model), &unknown());
            }
        }
    }
    let mut collector = Collector {
        engine,
        node,
        class_depth: 0,
    };
    collector.uncertain(lambda, Cause::Lifetime);
    let values = collector.expr(&lambda.body);
    collector.engine.result(node, &values);
}

fn collect_generator<'a>(engine: &mut Engine<'a, '_>, node: usize, generator: &'a ExprGenerator) {
    let outer = engine.iterators.get(&node).cloned().unwrap_or_default();
    let mut collector = Collector {
        engine,
        node,
        class_depth: 0,
    };
    for (index, comprehension) in generator.generators.iter().enumerate() {
        let iterated = if index == 0 {
            outer.clone()
        } else {
            collector.expr(&comprehension.iter)
        };
        let yielded = collector.activate(
            &iterated,
            Phase::Iterated,
            Invocation::Direct,
            &comprehension.iter,
            &[],
            &HashMap::new(),
        );
        collector.target(&comprehension.target, &yielded);
        for condition in &comprehension.ifs {
            collector.expr(condition);
        }
        collector.uncertain(comprehension, Cause::Protocol);
    }
    let values = collector.expr(&generator.elt);
    collector.engine.yielded(node, &values);
    collector.record(
        generator,
        Effect::Suspend,
        Cause::Primitive("generator expression"),
    );
}
