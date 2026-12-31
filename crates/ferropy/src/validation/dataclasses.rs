//! Check classes that `dataclasses.dataclass` decorates.

use std::slice;

use ruff_python_ast::{Expr, Stmt, StmtClassDef, visitor::Visitor};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::{KnownClass, Type};

use super::Validator;
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Lookup, MemberKind, Role},
        dataclasses::{self, Dataclass, Default, Field},
        dunder::Dunder,
    },
    rust_type::{self, RustType},
    syntax::Unsupported,
};

impl<'a, 'db> Validator<'a, 'db> {
    pub(super) fn check_decorators(&mut self, class: &'a StmtClassDef) {
        let mut decorated = false;
        for decorator in &class.decorator_list {
            // `typing.final` only marks the class for ty, so it runs nothing.
            if analysis::typing_function(self.model, &decorator.expression, &["final"]) {
                continue;
            }
            // Python runs the decorator once for each time it is there.
            if !dataclasses::is_dataclass(self.model, decorator) || decorated {
                let construct = Unsupported::new("class decorator", true);
                self.unsupported(decorator.range(), &construct);
                return;
            }
            decorated = true;
        }
    }

    pub(super) fn check_dataclass(&mut self, index: usize, class: &StmtClassDef) {
        let classes = self.classes;
        let entry = &classes.entries[index];
        let inherits = classes.line(index)[1..]
            .iter()
            .any(|&base| classes.entries[base].dataclass.is_some());
        if inherits {
            let construct = "class that inherits from a dataclass";
            self.unsupported(class.name.range(), &Unsupported::new(construct, true));
        }
        self.check_post_init(index);
        let Some(dataclass) = &entry.dataclass else {
            return;
        };
        for (range, construct) in &dataclass.problems {
            self.unsupported(*range, construct);
        }
        if !entry.bases.is_empty() && !inherits {
            let construct = "dataclass with a base class";
            self.unsupported(class.name.range(), &Unsupported::new(construct, true));
        }
        for call in dataclass.fields.iter().filter_map(|field| field.call) {
            let construct = if classes.slots(index).is_some() {
                // The class attribute that `field` gives conflicts with the slot.
                "`field` in a class with `__slots__`"
            } else if classes.names_values() {
                "`field` in a program with a `__set_name__`"
            } else {
                continue;
            };
            self.unsupported(call.range(), &Unsupported::new(construct, false));
        }
        for field in &dataclass.fields {
            if !classes.has_slot(index, &field.name) {
                let construct = format!(
                    "dataclass field `{}`, which `__slots__` leaves out,",
                    field.name
                );
                self.unsupported(field.target.range(), &Unsupported::new(construct, false));
            }
        }
        self.check_defaults(dataclass);
        self.check_docstring(index, class, dataclass);
        if classes.generates(index, Dunder::Init.into()) {
            self.check_factories(index, dataclass);
        }
    }

    fn check_post_init(&mut self, index: usize) {
        let entry = &self.classes.entries[index];
        for member in &entry.members {
            if entry.dataclass.is_none()
                && member.dunder == Some(Dunder::PostInit)
                && matches!(member.kind, MemberKind::Function(_, Role::Method))
            {
                let construct = "method `__post_init__` outside a dataclass";
                self.unsupported(member.range, &Unsupported::new(construct, true));
            }
        }
    }

    // `dataclass` raises for a default whose class is not hashable.
    fn check_defaults(&mut self, dataclass: &Dataclass) {
        for field in &dataclass.fields {
            let Default::Value(value) = field.default else {
                continue;
            };
            let Some(ty) = self.default_type(field, value) else {
                continue;
            };
            let hashable = |ty: Type<'db>| {
                let scope = self.class_scope();
                rust_type::hashable(self.model.db(), &self.environment, scope, ty)
                    && !self
                        .classes
                        .of_type(self.model, ty, self.class)
                        .into_iter()
                        .flat_map(|(class, _)| self.program.classes.family(class))
                        .any(|class| self.classes.unhashable(class))
            };
            let accepted = rust_type::elements(self.model.db(), ty)
                .into_iter()
                .all(|ty| matches!(self.rust_type(ty), Ok(RustType::Tuple)) || hashable(ty));
            if !accepted {
                let construct = "dataclass default whose type is not known to be hashable";
                self.unsupported(value.range(), &Unsupported::new(construct, false));
            }
        }
    }

    // The type of the value that `field` has in the class when the decorator
    // runs. `__set_name__` can replace the one that the body gives it.
    fn default_type(&self, field: &Field, value: &Expr) -> Option<Type<'db>> {
        let declared = self.classes.names_values();
        if declared { field.annotation } else { value }.inferred_type(self.model)
    }

    // `dataclass` makes a docstring from the signature of a class that has none,
    // which formats the defaults.
    fn check_docstring(&mut self, index: usize, class: &StmtClassDef, dataclass: &Dataclass) {
        let docstring = class.body.first().is_some_and(|stmt| {
            let text = stmt.as_expr_stmt().map(|stmt| stmt.value.as_ref());
            matches!(text, Some(Expr::StringLiteral(text)) if !text.value.is_empty())
        });
        if docstring {
            return;
        }
        let mut defaults: Vec<(TextRange, Option<Type>)> = Vec::new();
        if self.classes.generates(index, Dunder::Init.into()) {
            for field in &dataclass.fields {
                if let Default::Value(value) = field.default {
                    defaults.push((value.range(), self.default_type(field, value)));
                }
            }
        }
        for member in &self.classes.entries[index].members {
            if member.dunder == Some(Dunder::Init)
                && let MemberKind::Function(def, _) = member.kind
            {
                let parameters = def.parameters.iter_non_variadic_params();
                let values = parameters.filter_map(|parameter| parameter.default.as_deref());
                defaults
                    .extend(values.map(|value| (value.range(), value.inferred_type(self.model))));
            }
        }
        for (range, ty) in defaults {
            if ty.is_some_and(|ty| !self.formats_without_code(ty)) {
                let construct =
                    "default whose `__repr__` can run code in a dataclass without a docstring";
                self.unsupported(range, &Unsupported::new(construct, false));
            }
        }
    }

    // Report whether `repr` of any value of `ty` runs no code of the program.
    fn formats_without_code(&self, ty: Type<'db>) -> bool {
        let db = self.model.db();
        let containers = [
            KnownClass::Tuple,
            KnownClass::FrozenSet,
            KnownClass::List,
            KnownClass::Dict,
            KnownClass::Set,
        ];
        rust_type::every(rust_type::elements(db, ty), |ty| {
            let items = containers
                .into_iter()
                .find_map(|class| ty.known_specialization(db, &self.environment, class));
            if let Some(items) = items {
                let items = items.types(db).iter();
                return Some(
                    items
                        .flat_map(|&item| rust_type::elements(db, item))
                        .collect(),
                );
            }
            self.leaf_formats_without_code(ty).then(Vec::new)
        })
    }

    fn leaf_formats_without_code(&self, ty: Type<'db>) -> bool {
        match self.rust_type(ty) {
            Ok(RustType::Object(class)) => !self.program.classes.family(class.index).any(|class| {
                let repr = self.classes.lookup(class, Dunder::Repr.into());
                !matches!(repr, Lookup::Instance)
            }),
            Ok(ty) => {
                ty.is_numeric()
                    || matches!(
                        ty,
                        RustType::None
                            | RustType::Bool
                            | RustType::String
                            | RustType::Bytes
                            | RustType::Class
                            | RustType::Function
                            | RustType::Callable(_)
                    )
            }
            // The gate reports the type.
            Err(_) => true,
        }
    }

    // The emitter calls each factory where a call passes the argument, before
    // the object exists.
    fn check_factories(&mut self, index: usize, dataclass: &Dataclass) {
        let runs = |field: &&Field| {
            matches!(field.default, Default::Factory(factory)
                if dataclasses::container(self.model, factory).is_none())
        };
        let called: Vec<_> = dataclass.fields.iter().filter(runs).collect();
        let mut constructs = Vec::new();
        if self.classes.finalizer(index).is_some() {
            constructs.extend(called.first().map(|field| {
                let construct = "`default_factory` that runs code in a class with a `__del__`";
                (field.target.range(), construct)
            }));
        }
        let unordered = called
            .windows(2)
            .find(|pair| pair[0].keyword_only && !pair[1].keyword_only);
        constructs.extend(unordered.map(|pair| {
            let construct = "`default_factory` that runs code for a keyword-only field before \
                             one for a positional field";
            (pair[0].target.range(), construct)
        }));
        for (range, construct) in constructs {
            self.unsupported(range, &Unsupported::new(construct, true));
        }
    }

    // Report whether `class` has a generated `__init__`, which only creating
    // an object calls.
    pub(super) fn initializes_fields(&self, class: usize, name: &str) -> bool {
        name.parse() == Ok(Dunder::Init)
            && matches!(
                self.classes.lookup(class, name),
                Lookup::Function { def: None, .. }
            )
    }

    // Report whether `stmt` in the body of the class at `index` is `KW_ONLY` or
    // declares a field with a call of `field`, whose arguments this visits.
    pub(super) fn field_statement(&mut self, index: usize, stmt: &'a Stmt) -> bool {
        let Some(dataclass) = &self.classes.entries[index].dataclass else {
            return false;
        };
        if let Stmt::AnnAssign(assign) = stmt
            && dataclass.marker == Some(assign.annotation.range())
        {
            return true;
        }
        let Some(assign) = stmt.as_ann_assign_stmt() else {
            return false;
        };
        let mut fields = dataclass.fields.iter().filter(|field| field.call.is_some());
        let Some(field) = fields.find(|field| field.target.range() == assign.target.range()) else {
            return false;
        };
        match field.default {
            Default::Required => {}
            Default::Value(value) => {
                self.visit_assigned(slice::from_ref(&assign.target), value);
            }
            Default::Factory(factory) => {
                if dataclasses::container(self.model, factory).is_none() {
                    self.visit_function_value(factory);
                }
            }
        }
        if !analysis::is_final(self.model, field.target) {
            self.visit_annotation(&assign.annotation);
        }
        true
    }
}
