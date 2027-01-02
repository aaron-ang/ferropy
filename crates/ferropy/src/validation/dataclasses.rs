//! Check classes that `dataclasses.dataclass` decorates.

use std::slice;

use ruff_python_ast::{
    Expr, Stmt, StmtClassDef, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::{KnownClass, Type};

use super::Validator;
use crate::analysis::Model;
use crate::hir::dunder::Dunder;
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Action, Base, Lookup, MemberKind, Role, Scope},
        dataclasses::{self, Dataclass, Default, Field},
        enums,
    },
    rust_type::{self, RustType},
    syntax::Unsupported,
};

impl<'a, 'db> Validator<'a, 'db> {
    pub(super) fn check_decorators(&mut self, index: usize, class: &'a StmtClassDef) {
        let mut decorated = false;
        for decorator in &class.decorator_list {
            // `typing.final` only marks the class for ty, so it runs nothing.
            if analysis::typing_function(self.model, &decorator.expression, &["final"]) {
                continue;
            }
            if enums::is_unique(self.model, decorator)
                && self.classes.entries[index].enumeration.is_some()
            {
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
        self.check_post_init(index);
        if let Some(dataclass) = &entry.dataclass {
            for (range, construct) in &dataclass.problems {
                self.unsupported(*range, construct);
            }
            // The decorator looks up a postponed annotation among the module's names,
            // not those of the function. Every run of the class statement has its own
            // factories and class attributes, which the emitter does not keep apart.
            if entry.scope == Scope::Function
                && let Some(range) = dataclass.special
            {
                let construct = "`field`, `InitVar`, `ClassVar` or `KW_ONLY` for a dataclass \
                                 in a function";
                self.unsupported(range, &Unsupported::new(construct, true));
            }
        }
        if let Some(construct) = self.dataclass_bases(index) {
            self.unsupported(class.name.range(), &construct);
            return;
        }
        self.check_inherited_fields(index);
        if let Lookup::Function { def: None, .. } = classes.lookup(index, Dunder::Init.into()) {
            self.check_factories(index);
        }
        let Some(dataclass) = &entry.dataclass else {
            return;
        };
        for call in dataclass.own.iter().filter_map(|field| field.call) {
            let construct = if classes.slots(index).is_some() && !dataclass.slots {
                // The class attribute that `field` gives conflicts with the slot.
                "`field` in a class with `__slots__`"
            } else if classes.names_values() {
                "`field` in a program with a `__set_name__`"
            } else {
                continue;
            };
            self.unsupported(call.range(), &Unsupported::new(construct, false));
        }
        for field in classes.fields(index) {
            if dataclass.slots && !field.init && matches!(field.default, Default::Value(_)) {
                let construct =
                    "`field` with `init=False` and a `default` in a dataclass with `slots`";
                let range = self.field_range(index, field);
                self.unsupported(range, &Unsupported::new(construct, true));
            }
            if !classes.has_slot(index, &field.name) {
                let construct = format!(
                    "dataclass field `{}`, which `__slots__` leaves out,",
                    field.name
                );
                let range = self.field_range(index, field);
                self.unsupported(range, &Unsupported::new(construct, false));
            }
        }
        self.check_frozen(index);
        self.check_added_slots(index);
        self.check_defaults(dataclass);
        self.check_docstring(index, class);
    }

    // Find what the emitter cannot do with the bases of the class at `index`, if
    // it or one of them is a dataclass.
    fn dataclass_bases(&self, index: usize) -> Option<Unsupported> {
        let classes = self.classes;
        let line = classes.line(index);
        let dataclass = |class: usize| classes.entries[class].dataclass.as_ref();
        if line.iter().all(|&class| dataclass(class).is_none()) {
            return None;
        }
        if dataclass(index).is_some() && classes.metaclass(index).is_some() {
            // Its methods run before the decorator, which also finds its attributes.
            let construct = "dataclass with a metaclass";
            return Some(Unsupported::new(construct, true));
        }
        let external = line.iter().any(|&class| {
            let mut bases = classes.entries[class].bases.iter();
            bases.any(|base| !matches!(base, Base::Class(_)))
        });
        if external {
            let construct = "dataclass with a base class from outside the program";
            return Some(Unsupported::new(construct, true));
        }
        // An object of such a class can lack a field that a base class or the default
        // gives a value, and native code would find that value.
        let partial = |&class: &usize| {
            dataclass(class).is_some_and(|dataclass| dataclass.slots || dataclass.no_init)
        };
        if line.len() > 1 && line.iter().any(partial) {
            let construct = "inheritance with a dataclass that has `slots=True` or `init=False`";
            return Some(Unsupported::new(construct, true));
        }
        // Each run of the function makes new classes, with their own defaults, whose
        // objects are not equal to those of an earlier run.
        let local = |&class: &usize| classes.entries[class].scope == Scope::Function;
        if line.len() > 1 && line.iter().any(local) {
            let construct = "inheritance with a dataclass in a function";
            return Some(Unsupported::new(construct, true));
        }
        let mut bases = line[1..].iter().filter_map(|&class| dataclass(class));
        let Some(own) = dataclass(index) else {
            let construct = "class that inherits from a dataclass with `frozen` and is not one";
            return bases
                .any(|base| base.frozen)
                .then(|| Unsupported::new(construct, true));
        };
        if bases.any(|base| base.frozen != own.frozen) {
            let construct = "dataclass whose `frozen` differs from that of a base class";
            return Some(Unsupported::new(construct, false));
        }
        // ty checks such code against the base class, whose objects can change.
        let changed = |&base: &usize| {
            dataclass(base).is_none() && !classes.entries[base].assignments.is_empty()
        };
        if own.frozen && line[1..].iter().any(changed) {
            let construct = "frozen dataclass with a base class whose attributes code assigns";
            return Some(Unsupported::new(construct, true));
        }
        let handwritten = |&class: &usize| {
            dataclass(class).is_some() && !classes.generates(class, Dunder::Init.into())
        };
        if line[1..].iter().any(handwritten) {
            let construct =
                "dataclass with a base class that is one without a generated `__init__`";
            return Some(Unsupported::new(construct, true));
        }
        if !matches!(
            classes.lookup_after(index, index, "__init_subclass__"),
            Lookup::Instance
        ) {
            // It runs before the decorator, and sees and changes what that reads.
            let construct = "dataclass that inherits an `__init_subclass__`";
            return Some(Unsupported::new(construct, true));
        }
        None
    }

    // The place to report `field` of the class at `index`, which a base class in
    // another module can declare.
    fn field_range(&self, index: usize, field: &Field) -> TextRange {
        if field.owner == index {
            field.target.range()
        } else {
            self.classes.entries[index].statement.name.range()
        }
    }

    // The module of the class that declares `field`.
    fn field_model(&self, field: &Field) -> &'a Model<'db> {
        &self.program.modules[self.classes.entries[field.owner].module].model
    }

    // Check how the fields of the class at `index` meet those and the other
    // attributes of its base classes.
    fn check_inherited_fields(&mut self, index: usize) {
        let classes = self.classes;
        let line = classes.line(index);
        let entry = &classes.entries[index];
        let fields = classes.described_fields(index);
        let declares = |class: usize, name: &str| {
            let dataclass = classes.entries[class].dataclass.as_ref();
            dataclass.is_some_and(|dataclass| dataclass.own.iter().any(|own| own.name == name))
        };
        // Python also gives a `ClassVar` a place among the fields, which it takes
        // from a base class or keeps for a derived one.
        let hides = |class: usize, name: &str| {
            let entry = &classes.entries[class];
            entry.dataclass.is_some()
                && !declares(class, name)
                && entry.statement.body.iter().any(|stmt| {
                    matches!(stmt, Stmt::AnnAssign(assign)
                        if matches!(assign.target.as_ref(), Expr::Name(target)
                            if target.id.as_str() == name))
                })
        };
        for field in &fields {
            let lookup = classes.lookup(index, &field.name);
            let construct = if !matches!(lookup, Lookup::Instance | Lookup::Value { .. }) {
                "a dataclass field and another kind of attribute"
            } else if entry.dataclass.is_some()
                && line.iter().find(|&&class| declares(class, &field.name)) != Some(&field.owner)
            {
                // Python takes the field that the first base class inherits, which
                // another base class declares again. ty takes the new one.
                "a dataclass field that several base classes declare"
            } else if line.iter().any(|&class| hides(class, &field.name)) {
                "a dataclass field and an annotated name that is none"
            } else if field.owner != index {
                continue;
            } else if line[1..].iter().any(|&base| {
                let mut known = classes.described_fields(base).into_iter();
                known.any(|known| known.name == field.name && known.init_only != field.init_only)
            }) {
                "both a dataclass field and an `InitVar`"
            } else if matches!(field.default, Default::Required)
                && line[1..].iter().any(|&base| {
                    let mut members = classes.entries[base].members.iter();
                    members.any(|member| {
                        member.name == field.name && !matches!(member.kind, MemberKind::Declaration)
                    })
                })
            {
                // The decorator takes the attribute of the base for the default.
                "a dataclass field without a default and a value in a base class"
            } else {
                continue;
            };
            let construct = format!("`{}` as {construct}", field.name);
            let range = self.field_range(index, field);
            self.unsupported(range, &Unsupported::new(construct, false));
        }
        if !classes.generates(index, Dunder::Init.into()) {
            return;
        }
        let mut defaults = false;
        for field in classes.field_parameters(index) {
            if field.keyword_only {
                break;
            }
            let required = matches!(field.default, Default::Required);
            if required && defaults {
                let construct = "dataclass field without a default after one with a default";
                let range = self.field_range(index, field);
                self.unsupported(range, &Unsupported::new(construct, false));
            }
            defaults |= !required;
        }
    }

    // Changing an object of a frozen dataclass raises `FrozenInstanceError`. ty
    // reports each way to do that except `setattr` and `delattr`.
    fn check_frozen(&mut self, index: usize) {
        let entry = &self.classes.entries[index];
        let frozen = entry.dataclass.as_ref().is_some_and(|found| found.frozen);
        if frozen
            && entry
                .reflections
                .iter()
                .any(|reflection| !reflection.direct)
        {
            let construct = "`setattr` or `delattr` of a frozen dataclass";
            let range = entry.statement.name.range();
            self.unsupported(range, &Unsupported::new(construct, true));
        }
    }

    // With `slots`, the decorator makes a second class, whose attribute for a
    // field is its slot. The emitter keeps one class, whose attribute is the
    // default, so no code may see the difference.
    fn check_added_slots(&mut self, index: usize) {
        let classes = self.classes;
        let entry = &classes.entries[index];
        let Some(dataclass) = entry.dataclass.as_ref().filter(|found| found.slots) else {
            return;
        };
        let name = entry.statement.name.range();
        if classes.names_values() {
            let construct = "`dataclass` with `slots` in a program with a `__set_name__`";
            self.unsupported(name, &Unsupported::new(construct, false));
        }
        let mut cells = ClassCells {
            model: self.model,
            found: None,
        };
        cells.visit_body(&entry.statement.body);
        if let Some(range) = cells.found {
            let construct = "`super` or `__class__` in a dataclass with `slots`";
            self.unsupported(range, &Unsupported::new(construct, false));
        }
        for field in &dataclass.own {
            let Default::Value(value) = field.default else {
                continue;
            };
            let construct =
                if !classes.generates(index, Dunder::Init.into()) {
                    "default in a dataclass with `slots` but no generated `__init__`"
                } else if entry.assignments.iter().any(|set| {
                    set.name == field.name && (set.on_class || set.action == Action::Delete)
                }) || classes.reflects(index, &field.name, true)
                {
                    "default in a dataclass with `slots` for a field that code deletes or sets \
                 on the class"
                } else {
                    continue;
                };
            self.unsupported(value.range(), &Unsupported::new(construct, false));
        }
    }

    fn check_post_init(&mut self, index: usize) {
        let classes = self.classes;
        let entry = &classes.entries[index];
        if (entry.dataclass.is_some() || classes.dataclass_base(index).is_some())
            && let Some((owner, def)) = classes.defined(index, Dunder::PostInit)
        {
            // The decorator decides whether the `__init__` that it makes calls one.
            if !classes.generates(index, Dunder::Init.into())
                && let Some(base) = classes.dataclass_base(index)
                && classes
                    .defined(base, Dunder::PostInit)
                    .map(|(owner, _)| owner)
                    != Some(owner)
            {
                let construct = "`__post_init__` in a class that inherits the generated \
                                 `__init__` of a class without it";
                let range = entry.statement.name.range();
                self.unsupported(range, &Unsupported::new(construct, false));
                return;
            }
            let given = classes.described_fields(index).into_iter();
            let given = given.filter(|field| field.init_only).count();
            let parameters = &def.parameters;
            let positional = parameters
                .posonlyargs
                .iter()
                .chain(&parameters.args)
                .skip(1);
            let (required, optional): (Vec<_>, Vec<_>) =
                positional.partition(|parameter| parameter.default.is_none());
            let accepted = required.len() <= given
                && (parameters.vararg.is_some() || given <= required.len() + optional.len())
                && parameters
                    .kwonlyargs
                    .iter()
                    .all(|parameter| parameter.default.is_some());
            if !accepted {
                let range = if owner == index {
                    def.name.range()
                } else {
                    entry.statement.name.range()
                };
                let construct =
                    "`__post_init__` whose parameters do not match the `InitVar` fields";
                self.unsupported(range, &Unsupported::new(construct, false));
            }
        }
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

    // `dataclass` raises for a default whose class is not hashable, except that
    // of an `InitVar`.
    fn check_defaults(&mut self, dataclass: &Dataclass) {
        for field in dataclass.own.iter().filter(|field| !field.init_only) {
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
        let expr = if declared { field.annotation } else { value };
        expr.inferred_type(self.field_model(field))
    }

    // `dataclass` makes a docstring from the signature of a class that has none,
    // which formats the defaults.
    fn check_docstring(&mut self, index: usize, class: &StmtClassDef) {
        let docstring = class.body.first().is_some_and(|stmt| {
            let text = stmt.as_expr_stmt().map(|stmt| stmt.value.as_ref());
            matches!(text, Some(Expr::StringLiteral(text)) if !text.value.is_empty())
        });
        if docstring {
            return;
        }
        let Lookup::Function { def, .. } = self.classes.lookup(index, Dunder::Init.into()) else {
            return;
        };
        let defaults: Vec<(TextRange, Option<Type>)> = if let Some(def) = def {
            let parameters = def.parameters.iter_non_variadic_params();
            parameters
                .filter_map(|parameter| parameter.default.as_deref())
                .map(|value| (value.range(), value.inferred_type(self.model)))
                .collect()
        } else {
            let fields = self.classes.field_parameters(index).into_iter();
            fields
                .filter_map(|field| match field.default {
                    Default::Value(value) if field.owner == index => {
                        Some((value.range(), self.default_type(field, value)))
                    }
                    Default::Value(value) => {
                        Some((class.name.range(), self.default_type(field, value)))
                    }
                    _ => None,
                })
                .collect()
        };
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
            KnownClass::Slice,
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
                let repr = Dunder::Repr.into();
                // The values of the members are literals.
                let member = self.classes.entries[class].enumeration.is_some()
                    && self.classes.generates(class, repr);
                !member && !matches!(self.classes.lookup(class, repr), Lookup::Instance)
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

    // The fields of the class at `index` whose `default_factory` can run code.
    fn running_factories(&self, index: usize) -> Vec<&Field<'a>> {
        let mut fields = self.classes.fields(index);
        fields.retain(|field| {
            matches!(field.default, Default::Factory(factory)
                if dataclasses::container(self.field_model(field), factory).is_none())
        });
        fields
    }

    // Check a call of `super().__init__` in `method` of `class`, which can find an
    // `__init__` that `dataclass` generates.
    pub(super) fn super_init_error(
        &self,
        class: usize,
        method: &StmtFunctionDef,
    ) -> Option<Unsupported> {
        let init = Dunder::Init.into();
        let family = self.program.classes.family(class);
        let generated: Vec<_> = family
            .filter_map(
                |concrete| match self.classes.lookup_after(concrete, class, init) {
                    Lookup::Function {
                        owner, def: None, ..
                    } => Some(owner),
                    _ => None,
                },
            )
            .collect();
        // The generated method would call the `__post_init__` of the object's class,
        // also where Python does not.
        if !generated.is_empty() && method.name.as_str() != init {
            let construct = "`super` call of a generated `__init__` outside an `__init__`";
            return Some(Unsupported::new(construct, true));
        }
        // A factory that raises would leave an object that holds some of its fields.
        let runs = |&owner: &usize| !self.running_factories(owner).is_empty();
        generated.iter().any(runs).then(|| {
            let construct = "`super` call of a generated `__init__` with a `default_factory` \
                             that runs code";
            Unsupported::new(construct, true)
        })
    }

    // The emitter calls each factory where a call passes the argument, before
    // the object exists.
    fn check_factories(&mut self, index: usize) {
        let called = self.running_factories(index);
        // `__init__` itself calls a factory whose field is no parameter.
        let order = |field: &Field| (!field.init, field.init && field.keyword_only);
        let mut constructs = Vec::new();
        if self.classes.finalizer(index).is_some() {
            constructs.extend(called.first().map(|field| {
                let construct = "`default_factory` that runs code in a class with a `__del__`";
                (self.field_range(index, field), construct)
            }));
        }
        let unordered = called
            .windows(2)
            .find(|pair| order(pair[0]) > order(pair[1]));
        constructs.extend(unordered.map(|pair| {
            let construct = "`default_factory` that runs code for a keyword-only field or one \
                             with `init=False` before one for another field";
            (self.field_range(index, pair[0]), construct)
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
        let mut fields = dataclass.own.iter().filter(|field| field.call.is_some());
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

// Finds the first place in the body of a class where a method reads the class
// that the body makes, rather than the one that its name holds.
pub(super) struct ClassCells<'m, 'db> {
    pub(super) model: &'m Model<'db>,
    pub(super) found: Option<TextRange>,
}

impl<'a> Visitor<'a> for ClassCells<'_, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        let cell = matches!(expr, Expr::Name(name) if &name.id == "__class__")
            || analysis::builtin(self.model, expr, "super");
        if cell {
            self.found.get_or_insert(expr.range());
        }
        visitor::walk_expr(self, expr);
    }
}
