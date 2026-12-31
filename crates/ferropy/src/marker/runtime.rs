use std::collections::HashSet;

use ruff_python_ast::Expr;
use ty_python_core::{
    FileScopeId,
    definition::{Definition, DefinitionKind},
    semantic_index,
};
use ty_python_semantic::types::Type;

use crate::analysis::aliases::InferredType as _;
use crate::program::Program;

/// How a decorator expression gets its value as the program runs.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Binding {
    /// Through names, attributes and imports that bind as the program runs.
    Runtime,
    /// Through some other expression, which ferropy does not follow.
    Computed,
    /// Through a name that only a type checker, or code that never runs,
    /// binds.
    Absent,
}

impl Binding {
    // The binding of a value that comes through both `self` and `other`.
    fn and(self, other: Self) -> Self {
        self.max(other)
    }
}

pub(super) fn binding(program: &Program, module: usize, expr: &Expr) -> Binding {
    Bindings {
        program,
        pending: HashSet::new(),
    }
    .value(module, expr)
}

struct Bindings<'a, 'db> {
    program: &'a Program<'db>,
    pending: HashSet<Definition<'db>>,
}

impl<'db> Bindings<'_, 'db> {
    fn value(&mut self, module: usize, expr: &Expr) -> Binding {
        let program = self.program;
        let model = &program.modules[module].model;
        match expr {
            Expr::Name(name) => {
                model
                    .reaching_definitions(name)
                    .map_or(Binding::Runtime, |reaching| {
                        reaching
                            .definitions()
                            .iter()
                            .fold(Binding::Runtime, |binding, &definition| {
                                binding.and(self.definition(definition))
                            })
                    })
            }
            Expr::Attribute(attr) => {
                let base = self.value(module, &attr.value);
                if base != Binding::Runtime {
                    return base;
                }
                let Some(Type::ModuleLiteral(literal)) = attr.value.inferred_type(model) else {
                    return Binding::Runtime;
                };
                literal
                    .module(model.db())
                    .file(model.db())
                    .and_then(|file| program.module_index(file))
                    .map_or(Binding::Runtime, |source| {
                        self.member(source, attr.attr.as_str())
                    })
            }
            _ => Binding::Computed,
        }
    }

    fn member(&mut self, module: usize, name: &str) -> Binding {
        let program = self.program;
        let model = &program.modules[module].model;
        let db: &dyn ty_python_core::Db = model.db();
        let index = semantic_index(db, model.program_file());
        let scope = FileScopeId::global();
        let Some(symbol) = index.place_table(scope).symbol_id(name) else {
            return Binding::Runtime;
        };
        index
            .use_def_map(db, scope)
            .end_of_scope_symbol_bindings(symbol)
            .fold(Binding::Runtime, |binding, reaching| {
                binding.and(
                    reaching
                        .binding
                        .definition()
                        .map_or(Binding::Runtime, |definition| self.definition(definition)),
                )
            })
    }

    fn definition(&mut self, definition: Definition<'db>) -> Binding {
        let program = self.program;
        let db = program.modules[0].model.db();
        let Some(module) = program.module_index(definition.file(db)) else {
            return Binding::Runtime;
        };
        if !self.pending.insert(definition) {
            return Binding::Runtime;
        }
        let parsed = &program.modules[module].parsed;
        let kind = definition.kind(db);
        let binding = if program.modules[module]
            .dead
            .contains(kind.target_range(parsed))
        {
            Binding::Absent
        } else {
            match kind {
                DefinitionKind::ImportFrom(import) => program
                    .source_index(module, import.import(parsed))
                    .map_or(Binding::Runtime, |source| {
                        self.member(source, import.alias(parsed).name.as_str())
                    }),
                DefinitionKind::StarImport(import) => {
                    let index = semantic_index(db, program.modules[module].model.program_file());
                    let name = index
                        .place_table(definition.file_scope(db))
                        .symbol(import.symbol_id())
                        .name();
                    program
                        .source_index(module, import.import(parsed))
                        .map_or(Binding::Runtime, |source| {
                            self.member(source, name.as_str())
                        })
                }
                DefinitionKind::Assignment(assign) => self.value(module, assign.value(parsed)),
                DefinitionKind::AnnotatedAssignment(assign) => assign
                    .value(parsed)
                    .map_or(Binding::Runtime, |value| self.value(module, value)),
                _ => Binding::Runtime,
            }
        };
        self.pending.remove(&definition);
        binding
    }
}
