use ruff_db::parsed;
use ruff_python_ast::{
    Expr, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::{Definition, DefinitionKind};
use ty_python_semantic::{HasDefinition as _, types::Type};

use super::{
    Value, Values,
    graph::{Body, Engine},
    summaries,
};
use crate::analysis::aliases::InferredType as _;
use crate::program::Binding;

struct Member {
    range: TextRange,
    scope: Vec<String>,
    found: Option<String>,
}
impl<'a> Visitor<'a> for Member {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::ClassDef(class) => {
                self.scope.push(class.name.to_string());
                if class.range() == self.range {
                    self.found = Some(self.scope.join("."));
                } else {
                    visitor::walk_stmt(self, stmt);
                }
                self.scope.pop();
            }
            Stmt::FunctionDef(def) => {
                self.scope.push(def.name.to_string());
                if def.range() == self.range {
                    self.found = Some(self.scope.join("."));
                } else {
                    visitor::walk_stmt(self, stmt);
                }
                self.scope.pop();
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }
}

fn imported(engine: &Engine<'_, '_>, node: usize, definition: Definition<'_>) -> Option<Value> {
    let module = engine
        .program
        .module_index(definition.file(engine.program.modules[0].model.db()))?;
    let current = &engine.program.modules[module];
    let DefinitionKind::ImportFrom(import) = definition.kind(current.model.db()) else {
        return None;
    };
    let source = engine
        .program
        .source_index(module, import.import(&current.parsed))?;
    let Binding::Function(source, function) = engine
        .program
        .binding(source, import.alias(&current.parsed).name.as_str())
    else {
        return None;
    };
    if !function.decorator_list.is_empty() {
        return None;
    }
    let definition = function.definition(&engine.program.modules[source].model);
    let function = *engine.definitions.get(&definition)?;
    Some(engine.function_value(node, function))
}

fn member(
    engine: &Engine<'_, '_>,
    module: usize,
    definition: Definition<'_>,
) -> Option<(String, String)> {
    let model = &engine.program.modules[module].model;
    let db = model.db();
    definition.file(db).path(db).as_vendored_path()?;
    let namespace = summaries::MODULES.iter().find(|name| {
        model
            .resolve_module(Some(name), 0)
            .and_then(|module| module.file(db))
            == Some(definition.file(db))
    })?;
    let parsed = parsed::parsed_module(db, definition.python_file(db)).load(db);
    let mut finder = Member {
        range: definition.full_range(db, &parsed).range(),
        scope: Vec::new(),
        found: None,
    };
    finder.visit_body(parsed.suite());
    let name = finder.found?;
    Some(((*namespace).to_owned(), name))
}

pub(super) fn external(engine: &Engine<'_, '_>, node: usize, expr: &Expr) -> Option<Value> {
    let module = engine.bodies[node].0;
    let model = &engine.program.modules[module].model;
    let ty = expr.inferred_type(model)?;
    if !matches!(
        ty,
        Type::FunctionLiteral(_)
            | Type::BoundMethod(_)
            | Type::KnownBoundMethod(_)
            | Type::ClassLiteral(_)
    ) {
        return None;
    }
    let definition = ty
        .definition(model.db(), &model.program_environment())?
        .definition()?;
    let (module, name) = member(engine, module, definition)?;
    Some(Value::External(module, name))
}

pub(super) fn name(
    engine: &mut Engine<'_, '_>,
    node: usize,
    name: &ruff_python_ast::ExprName,
) -> Values {
    let module = engine.bodies[node].0;
    let model = &engine.program.modules[module].model;
    let Some(reaching) = model.reaching_definitions(name) else {
        return Values::from([Value::Unknown]);
    };
    let mut values = Values::new();
    let mut unstable = false;
    if !reaching.identifies_all_bindings() || reaching.crosses_scope_declaration() {
        values.insert(Value::Unknown);
    }
    for &definition in reaching.definitions() {
        let Some(source) = engine.program.module_index(definition.file(model.db())) else {
            if let Some((module, member)) = member(engine, module, definition) {
                values.insert(Value::External(module, member));
            }
            continue;
        };
        // Deferred global reads are not tied to the module's final binding:
        // a caller may run before a later definition or assignment executes.
        if !matches!(engine.bodies[node].2, Body::Module)
            && definition.scope(model.db())
                == ty_python_core::global_scope(
                    model.db(),
                    engine.program.modules[source].model.program_file(),
                )
            && engine
                .globals
                .get(&(source, definition.place(model.db())))
                .is_some_and(|count| *count > 1)
        {
            values.insert(Value::Unknown);
            unstable = true;
            continue;
        }
        if let Some(&function) = engine.definitions.get(&definition)
            && !matches!(engine.bodies[function].2, Body::Function(def) if !def.decorator_list.is_empty())
        {
            values.insert(engine.function_value(node, function));
        }
        if let Some(value) = imported(engine, node, definition) {
            values.insert(value);
        }
        let known = engine.binding(node, definition);
        if known.is_empty() {
            if matches!(
                definition.kind(model.db()),
                DefinitionKind::Assignment(_)
                    | DefinitionKind::AnnotatedAssignment(_)
                    | DefinitionKind::NamedExpression(_)
            ) {
                if let Some(environment) = engine.environment(node, definition.scope(model.db())) {
                    let range = definition
                        .focus_range(model.db(), &engine.program.modules[source].parsed)
                        .range();
                    engine.pending.insert((environment, source, range));
                }
            } else if !engine.definitions.contains_key(&definition) {
                values.insert(Value::Unknown);
            }
        }
        values.extend(known);
    }
    if !unstable && let Some(value) = external(engine, node, &Expr::Name(name.clone())) {
        values.insert(value);
    }
    if values.is_empty() && !unstable {
        let expression = Expr::Name(name.clone());
        if let Some(definition) = expression
            .inferred_type(model)
            .and_then(|ty| ty.definition(model.db(), &model.program_environment()))
            .and_then(|definition| definition.definition())
            && let Some(&function) = engine.definitions.get(&definition)
            && !matches!(engine.bodies[function].2, Body::Function(def) if !def.decorator_list.is_empty())
        {
            values.insert(engine.function_value(node, function));
        }
        if let Some(value) = external(engine, node, &expression) {
            values.insert(value);
        }
        if values.is_empty() && reaching.definitions().is_empty() {
            values.insert(Value::Unknown);
        }
    }
    values
}
