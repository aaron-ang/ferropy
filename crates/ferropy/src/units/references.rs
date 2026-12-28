use ruff_python_ast::{
    Expr, ExprCall, ExprContext, ExprName, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::Type;

use super::{
    Kind, Layout, Reference, Unit,
    bindings::{self, Binding, Owners},
};
use crate::analysis::{self, aliases::InferredType};
use crate::program::{self, Program};

/// Fill in each unit's references, in source order: the program functions
/// ty resolves its calls and uses to, and the other units that bind the
/// globals it reads or binds.
pub(super) fn collect(
    program: &Program,
    units: &mut [Unit],
    layout: &Layout,
    owners: &Owners,
    bindings: &[Binding],
) {
    // A method binds no global.
    let names: Vec<_> = units
        .iter()
        .map(|unit| {
            unit.function
                .filter(|_| unit.class.is_none())
                .map(|def| def.name.to_string())
        })
        .collect();
    for (index, module) in program.modules.iter().enumerate() {
        for (unit, piece) in layout.pieces(index, module.parsed.suite()) {
            // Code that never runs depends on nothing, as the emitter skips it.
            if analysis::unreachable(&module.model, piece.stmt().range()) {
                continue;
            }
            let mut collector = Collector {
                program,
                module: index,
                layout,
                owners,
                names: &names,
                references: Vec::new(),
            };
            piece.visit(&mut collector);
            units[unit].references.extend(collector.references);
        }
    }
    for binding in bindings {
        let writes = owners.get(binding.module, &binding.name);
        units[binding.unit]
            .references
            .extend(writes.into_iter().map(|(target, star)| Reference {
                target,
                kind: Kind::Write,
                name: binding.spelling.clone(),
                range: binding.range,
                star: star.map(str::to_owned),
            }));
    }
    for (index, unit) in units.iter_mut().enumerate() {
        // A decorated function that uses its own name depends on its
        // decorators, whatever its body needs.
        let decorated = unit
            .function
            .is_some_and(|def| !def.decorator_list.is_empty());
        unit.references
            .retain(|reference| decorated || reference.target != index);
        unit.references
            .sort_by_key(|reference| reference.range.start());
    }
}

struct Collector<'p, 'db> {
    program: &'p Program<'db>,
    module: usize,
    layout: &'p Layout,
    owners: &'p Owners,
    names: &'p [Option<String>],
    references: Vec<Reference>,
}

impl Collector<'_, '_> {
    fn load(&mut self, expr: &Expr, call: bool) {
        let kind = |function: bool| match (call, function) {
            (true, _) => Kind::Call,
            (false, true) => Kind::Use,
            (false, false) => Kind::Read,
        };
        let spelling = bindings::written(self.program, self.module, expr);
        if let Some(target) = self.function(expr) {
            self.push(target, kind(true), spelling.clone(), expr.range(), None);
        }
        let (module, name) = match expr {
            Expr::Name(name) if self.global(name) => (self.module, name.id.as_str()),
            Expr::Attribute(attribute) => {
                let Some(module) = self.program.module_of(self.module, &attribute.value) else {
                    return;
                };
                (module, attribute.attr.as_str())
            }
            _ => return,
        };
        for (target, star) in self.owners.get(module, name) {
            let function = self.names[target].as_deref() == Some(name);
            let star = star.map(str::to_owned);
            self.push(target, kind(function), spelling.clone(), expr.range(), star);
        }
    }

    fn setattr(&mut self, call: &ExprCall) {
        let Some((modules, None)) = bindings::setattr(self.program, self.module, call) else {
            return;
        };
        let object = bindings::written(self.program, self.module, &call.arguments.args[0]);
        for (name, target, star) in modules
            .into_iter()
            .flat_map(|module| self.owners.module(module))
        {
            let spelling = match name {
                Some(name) => bindings::attribute(&object, &name),
                None => bindings::spelling(self.program, self.module, call),
            };
            let star = star.map(str::to_owned);
            self.push(target, Kind::Write, spelling, call.range(), star);
        }
    }

    // The program function ty resolves `expr` to.
    fn function(&self, expr: &Expr) -> Option<usize> {
        let model = &self.program.modules[self.module].model;
        let db = model.db();
        // A method accessed on an instance is bound to it.
        let ty @ (Type::FunctionLiteral(_) | Type::BoundMethod(_)) = expr.inferred_type(model)?
        else {
            return None;
        };
        let definition = ty
            .definition(db, &model.program_environment())?
            .definition()?;
        let module = self.program.module_index(definition.file(db))?;
        let parsed = &self.program.modules[module].parsed;
        let start = definition.focus_range(db, parsed).range().start();
        self.layout.functions.get(&(module, start)).copied()
    }

    // Whether a name load may read a module global. Names ty cannot resolve
    // count as globals.
    fn global(&self, name: &ExprName) -> bool {
        let model = &self.program.modules[self.module].model;
        let db: &dyn ty_python_core::Db = model.db();
        model.reaching_definitions(name).is_none_or(|resolution| {
            let definitions = resolution.definitions();
            definitions.is_empty()
                || definitions
                    .iter()
                    .any(|definition| definition.file_scope(db).is_global())
        })
    }

    fn push(
        &mut self,
        target: usize,
        kind: Kind,
        name: String,
        range: TextRange,
        star: Option<String>,
    ) {
        self.references.push(Reference {
            target,
            kind,
            name,
            range,
            star,
        });
    }
}

impl<'a> Visitor<'a> for Collector<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        // Code that never runs depends on nothing, as the emitter skips it.
        let model = &self.program.modules[self.module].model;
        if analysis::unreachable(model, stmt.range()) {
            return;
        }
        // A named import reads its name from the source's owners.
        if let Stmt::ImportFrom(import) = stmt
            && let Some(source) = self.program.source_index(self.module, import)
        {
            let aliases = import
                .names
                .iter()
                .filter(|alias| alias.name.as_str() != "*");
            for alias in aliases {
                let name = program::bound_name(alias, true);
                for (target, star) in self.owners.get(source, &alias.name) {
                    let kind = if self.names[target].as_deref() == Some(alias.name.as_str()) {
                        Kind::Use
                    } else {
                        Kind::Read
                    };
                    let star = star.map(str::to_owned);
                    self.push(target, kind, name.to_owned(), alias.range(), star);
                }
            }
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Call(call) => {
                self.setattr(call);
                self.load(&call.func, true);
                match &*call.func {
                    Expr::Name(_) => {}
                    Expr::Attribute(attribute) => self.visit_expr(&attribute.value),
                    func => self.visit_expr(func),
                }
                self.visit_arguments(&call.arguments);
            }
            Expr::Name(name) if name.ctx == ExprContext::Load => self.load(expr, false),
            Expr::Attribute(attribute) if attribute.ctx == ExprContext::Load => {
                self.load(expr, false);
                self.visit_expr(&attribute.value);
            }
            _ => visitor::walk_expr(self, expr),
        }
    }
}
