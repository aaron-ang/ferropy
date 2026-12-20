use std::collections::HashSet;

use ruff_python_ast::{
    Expr, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged as _, TextRange};
use ty_python_core::{
    FileScopeId,
    definition::{Definition, DefinitionKind},
    semantic_index,
};
use ty_python_semantic::{HasType as _, types::Type};

use crate::program::{self, Program};

pub(super) fn available(program: &Program, module: usize, expr: &Expr) -> bool {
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
    fn value(&mut self, module: usize, expr: &Expr) -> bool {
        let program = self.program;
        let model = &program.modules[module].model;
        match expr {
            Expr::Name(name) => model.reaching_definitions(name).is_none_or(|reaching| {
                reaching
                    .definitions()
                    .iter()
                    .all(|&definition| self.definition(definition))
            }),
            Expr::Attribute(attr) => {
                if !self.value(module, &attr.value) {
                    return false;
                }
                let Some(Type::ModuleLiteral(literal)) = attr.value.inferred_type(model) else {
                    return true;
                };
                literal
                    .module(model.db())
                    .file(model.db())
                    .and_then(|file| program.module_index(file))
                    .is_none_or(|source| self.member(source, attr.attr.as_str()))
            }
            _ => false,
        }
    }

    fn member(&mut self, module: usize, name: &str) -> bool {
        let program = self.program;
        let model = &program.modules[module].model;
        let db: &dyn ty_python_core::Db = model.db();
        let index = semantic_index(db, model.program_file());
        let scope = FileScopeId::global();
        let Some(symbol) = index.place_table(scope).symbol_id(name) else {
            return true;
        };
        index
            .use_def_map(db, scope)
            .end_of_scope_symbol_bindings(symbol)
            .all(|binding| {
                binding
                    .binding
                    .definition()
                    .is_none_or(|definition| self.definition(definition))
            })
    }

    fn definition(&mut self, definition: Definition<'db>) -> bool {
        let program = self.program;
        let db = program.modules[0].model.db();
        let Some(module) = program.module_index(definition.file(db)) else {
            return true;
        };
        if !self.pending.insert(definition) {
            return true;
        }
        let parsed = &program.modules[module].parsed;
        let kind = definition.kind(db);
        let available = !type_only(parsed.suite(), kind.target_range(parsed))
            && match kind {
                DefinitionKind::ImportFrom(import) => program
                    .source_index(module, import.import(parsed))
                    .is_none_or(|source| self.member(source, import.alias(parsed).name.as_str())),
                DefinitionKind::StarImport(import) => {
                    let index = semantic_index(db, program.modules[module].model.program_file());
                    let name = index
                        .place_table(definition.file_scope(db))
                        .symbol(import.symbol_id())
                        .name();
                    program
                        .source_index(module, import.import(parsed))
                        .is_none_or(|source| self.member(source, name.as_str()))
                }
                DefinitionKind::Assignment(assign) => self.value(module, assign.value(parsed)),
                DefinitionKind::AnnotatedAssignment(assign) => assign
                    .value(parsed)
                    .is_none_or(|value| self.value(module, value)),
                _ => true,
            };
        self.pending.remove(&definition);
        available
    }
}

fn type_only(body: &[Stmt], range: TextRange) -> bool {
    struct Find {
        range: TextRange,
        found: bool,
    }
    impl<'a> Visitor<'a> for Find {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if !stmt.range().contains_range(self.range) {
                return;
            }
            if let Stmt::If(block) = stmt
                && program::is_type_checking(&block.test)
                && block
                    .body
                    .iter()
                    .any(|stmt| stmt.range().contains_range(self.range))
            {
                self.found = true;
            } else {
                visitor::walk_stmt(self, stmt);
            }
        }
    }
    let mut find = Find {
        range,
        found: false,
    };
    find.visit_body(body);
    find.found
}
