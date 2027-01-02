//! Check class inheritance: overrides, sibling conflicts, value types and
//! generic type arguments.

use std::{collections::HashSet, slice};

use ruff_python_ast::{
    Expr, StmtClassDef, TypeParam,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::types::{BoundTypeVarInstance, KnownInstanceType, Type, list_members};

use super::Kind;
use crate::{
    analysis::{
        self,
        aliases::{self, InferredType, Model},
        classes::{Action, Base, Classes, Lookup, MemberKind, Role, generic_base},
    },
    hir::dunder::SpecialAttr,
    syntax::{self, Unsupported},
    validation::Validator,
};

impl<'db> Validator<'_, 'db> {
    // Code that uses an object of a base class also gets objects of its
    // subclasses, so each name must mean the same kind of attribute on both.
    pub(super) fn check_overrides(&mut self, index: usize) {
        let classes = self.classes;
        let line = classes.line(index);
        let slots = classes.slots(index).unwrap_or_default();
        let own = classes.entries[index]
            .members
            .iter()
            .find(|member| member.name == SpecialAttr::Slots.as_str());
        for &base in &line[1..] {
            let inherited = &classes.entries[base];
            let of = &inherited.statement.name;
            for (position, member) in classes.entries[index].members.iter().enumerate() {
                let name = &member.name;
                let earlier = &classes.entries[index].members[..position];
                if syntax::special_name(name)
                    || matches!(member.kind, MemberKind::Declaration)
                    || earlier.iter().any(|earlier| earlier.name == *name)
                {
                    continue;
                }
                let kind = Kind::of(classes, index, name);
                let other = Kind::of(classes, base, name);
                let assigned = inherited.assignments.iter().any(|assignment| {
                    assignment.name == *name
                        && !assignment.on_class
                        && assignment.action != Action::Declare
                }) && !matches!(classes.lookup(base, name), Lookup::Property { .. });
                let changed = match &other {
                    Some(other) => kind.as_ref() != Some(other),
                    None => assigned && kind != Some(Kind::Value),
                };
                let construct = if classes
                    .slots(base)
                    .is_some_and(|slots| slots.contains(name))
                {
                    format!("binding `{name}`, which `__slots__` of `{of}` lists,")
                } else if changed {
                    format!("overriding `{name}` of `{of}` with another kind of attribute")
                } else if let Some(missing) = self.missing_accessor(index, base, name) {
                    format!("overriding property `{name}` of `{of}` without its {missing}")
                } else if matches!(member.kind, MemberKind::Function(_, Role::Decorated))
                    && self.retyped(index, base, name)
                {
                    format!(
                        "overriding method `{name}` of `{of}` with one that can have another type"
                    )
                } else {
                    continue;
                };
                self.unsupported(member.range, &Unsupported::new(construct, false));
            }
            for name in &slots {
                if let Some(own) = own
                    && Kind::of(classes, base, name).is_some()
                {
                    let construct =
                        format!("`__slots__` with `{name}`, which the body of `{of}` binds,");
                    self.unsupported(own.range, &Unsupported::new(construct, false));
                }
            }
        }
    }

    // A method of a base class reads the value that the class gives an
    // attribute with the type from the base class, and ty compares only declared
    // types.
    pub(super) fn check_values(&mut self, index: usize) {
        let classes = self.classes;
        let entry = &classes.entries[index];
        // A value can suit a base class that an inherited annotation does not,
        // and ty can give a value another type than the annotation it follows.
        let bound = entry.members.iter().map(|member| {
            let value = match member.kind {
                MemberKind::Value(value) => value.inferred_type(self.model),
                _ => None,
            };
            (&member.name, member.range, value)
        });
        let assigned = entry
            .assignments
            .iter()
            .filter(|set| !set.on_class && set.module == entry.module)
            .map(|set| {
                let value = match set.action {
                    Action::Bind => set.target.inferred_type(self.model),
                    _ => None,
                };
                (&set.name, set.target.range(), value)
            });
        let mut reported = HashSet::new();
        for (name, range, value) in bound.chain(assigned) {
            if syntax::special_name(name) || reported.contains(name) {
                continue;
            }
            let own = [value, self.stored_type(index, name)];
            if own == [None, None] {
                continue;
            }
            let differs = |base: &&usize| {
                self.inherited_type(index, **base, name).is_some_and(|ty| {
                    let mut own = own.into_iter().flatten();
                    !own.any(|own| self.assignable(own, ty))
                })
            };
            if let Some(&base) = classes.line(index)[1..].iter().find(differs) {
                reported.insert(name);
                let of = &classes.entries[base].statement.name;
                let construct = if self.variables(base).is_empty() {
                    format!("overriding `{name}` of `{of}` with a value of another type")
                } else {
                    format!(
                        "overriding `{name}` of the generic class `{of}` with a value that can have another type"
                    )
                };
                self.unsupported(range, &Unsupported::new(construct, false));
            }
        }
    }

    // A class that inherits from two unrelated classes makes the first one's
    // attributes override the second one's.
    pub(super) fn check_siblings(&mut self, index: usize, class: &StmtClassDef) {
        let classes = self.classes;
        let line = classes.line(index);
        // Each of them inherits from everything that its own base classes do.
        let bases = classes.entries[index].bases.iter();
        let bases: Vec<HashSet<usize>> = bases
            .filter_map(|base| match base {
                Base::Class(base) => Some(classes.line(*base).into_iter().collect()),
                _ => None,
            })
            .collect();
        let mut reported = HashSet::new();
        for (position, &first) in line.iter().enumerate().skip(1) {
            for &second in &line[position + 1..] {
                // A base class that inherits from both has the same conflict.
                if bases
                    .iter()
                    .any(|line| line.contains(&first) && line.contains(&second))
                {
                    continue;
                }
                let entry = &classes.entries[second];
                let bound = entry.members.iter().map(|member| &member.name);
                let assigned = entry.assignments.iter().map(|assignment| &assignment.name);
                for name in bound.chain(assigned) {
                    if syntax::special_name(name)
                        || reported.contains(name)
                        || !self.conflict(index, first, second, name)
                    {
                        continue;
                    }
                    reported.insert(name);
                    let construct = format!(
                        "inheriting `{name}` from `{}` and `{}`, which define it differently,",
                        classes.entries[first].statement.name, entry.statement.name,
                    );
                    self.unsupported(class.name.range(), &Unsupported::new(construct, false));
                }
            }
        }
    }

    // Report whether code that expects the attribute `name` of `second`
    // cannot use that of `first`, which hides it in objects of `class`.
    fn conflict(&self, class: usize, first: usize, second: usize, name: &str) -> bool {
        let classes = self.classes;
        let (a, b) = (
            Bound::of(classes, first, name),
            Bound::of(classes, second, name),
        );
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        let of = |base| self.inherited_type(class, base, name);
        let covers = |from: usize, to: usize| matches!((of(from), of(to)), (Some(from), Some(to)) if self.assignable(from, to));
        // The other class gives a declared attribute its value.
        let stored = |bound: &Bound| {
            matches!(
                bound,
                Bound::Slot | Bound::Instance | Bound::Body(Kind::Value)
            )
        };
        match (&a, &b) {
            (Bound::Declared, b) => return stored(b) && !covers(second, first),
            (a, Bound::Declared) => return stored(a) && !covers(first, second),
            _ => {}
        }
        let same = match (&a, &b) {
            (Bound::Body(a), Bound::Body(b)) => a == b,
            (Bound::Slot, Bound::Body(_)) | (Bound::Body(_), Bound::Slot) => false,
            (a, b) => stored(a) && stored(b),
        };
        if !same || self.missing_accessor(first, second, name).is_some() {
            return true;
        }
        if Bound::of(classes, class, name).is_none() && self.retyped(first, second, name) {
            return true;
        }
        // ty compares functions and properties, and `check_values` compares an
        // attribute of the class itself with both.
        if matches!(a, Bound::Body(Kind::Function(_) | Kind::Property))
            || Bound::of(classes, class, name).is_some()
        {
            return false;
        }
        !(covers(first, second) && covers(second, first))
    }

    fn assignable(&self, from: Type<'db>, to: Type<'db>) -> bool {
        from.is_assignable_to(self.model.db(), &self.environment, to)
    }

    // The type that `base` gives the attribute `name` in an object of `class`.
    // ty does not expose the type arguments of an inherited class, so only a type
    // that is a type variable itself has them applied.
    fn inherited_type(&self, class: usize, base: usize, name: &str) -> Option<Type<'db>> {
        let ty = self.stored_type(base, name)?;
        Some(self.argument(class, base, ty).unwrap_or(ty))
    }

    // The type that `class` gives `ty`, a type variable of its base class `base`.
    fn argument(&self, class: usize, base: usize, ty: Type<'db>) -> Option<Type<'db>> {
        self.argument_through(class, base, ty, &mut HashSet::new())
    }

    // Several classes can share a base class, so `failed` has those that gave no type.
    fn argument_through(
        &self,
        class: usize,
        base: usize,
        ty: Type<'db>,
        failed: &mut HashSet<usize>,
    ) -> Option<Type<'db>> {
        if failed.contains(&class) {
            return None;
        }
        let entry = &self.classes.entries[class];
        let model = &self.program.modules[entry.module].model;
        let named = entry.statement.bases().iter();
        let named = named.filter(|expr| !generic_base(model, expr));
        let found = entry.bases.iter().zip(named).find_map(|(parent, expr)| {
            let &Base::Class(parent) = parent else {
                return None;
            };
            let ty = if parent == base {
                ty
            } else {
                self.argument_through(parent, base, ty, failed)?
            };
            let Type::TypeVar(variable) = ty else {
                return Some(ty);
            };
            let variable = declaration(model, variable);
            let mut variables = self.variables(parent).into_iter();
            let position = variables.position(|other| other == variable)?;
            let arguments = &expr.as_subscript_expr()?.slice;
            let argument = match arguments.as_ref() {
                Expr::Tuple(tuple) => tuple.elts.get(position)?,
                argument if position == 0 => argument,
                _ => return None,
            };
            argument.inferred_type(model)
        });
        if found.is_none() {
            failed.insert(class);
        }
        found
    }

    // The type variables of `class`, in the order of its type arguments.
    fn variables(&self, class: usize) -> Vec<Type<'db>> {
        let entry = &self.classes.entries[class];
        let model = &self.program.modules[entry.module].model;
        if let Some(parameters) = &entry.statement.type_params {
            return parameters
                .iter()
                .filter_map(|variable| match variable {
                    TypeParam::TypeVar(variable) => variable.inferred_type(model),
                    TypeParam::ParamSpec(variable) => variable.inferred_type(model),
                    TypeParam::TypeVarTuple(_) => None,
                })
                .collect();
        }
        let bases = entry.statement.bases();
        let declared = bases.iter().find(|base| generic_base(model, base));
        // Without `Generic`, the order in which the bases name the variables.
        let named = declared.map_or(bases, slice::from_ref);
        let mut variables = Variables(model, Vec::new());
        for base in named {
            if let Expr::Subscript(subscript) = base {
                variables.visit_expr(&subscript.slice);
            }
        }
        variables.1
    }

    // The type of a value that the code of `class` declares or stores as
    // `name`.
    pub(super) fn stored_type(&self, class: usize, name: &str) -> Option<Type<'db>> {
        // Storing to a property runs its setter.
        if matches!(self.classes.lookup(class, name), Lookup::Property { .. })
            || !matches!(
                Kind::of(self.classes, class, name),
                None | Some(Kind::Value)
            )
        {
            return None;
        }
        let entry = &self.classes.entries[class];
        let set = entry
            .assignments
            .iter()
            .find(|set| set.name == name && !set.on_class);
        if let Some(set) = set {
            let model = &self.program.modules[set.module].model;
            return analysis::attribute_type(model, set.target);
        }
        if !entry.members.iter().any(|member| member.name == name) {
            return None;
        }
        let model = &self.program.modules[entry.module].model;
        // For a field in a slot, ty gives the type of the class's own attribute.
        if let Some(field) = self.classes.slot_field(class, name)
            && field.owner == class
        {
            return field.annotation.inferred_type(model);
        }
        let members = entry.statement.inferred_type(model)?;
        list_members::all_members(self.model.db(), &self.environment, members)
            .into_iter()
            .find(|member| self.classes.mangled(Some(class), &member.name) == name)
            .map(|member| aliases::expand(self.model.db(), member.ty))
    }

    // Report whether the method `name` of `class` can have another type than the
    // one of `base`. ty compares neither a decorated method that is a `Callable`
    // with the one it overrides nor a `Callable` that one of two base classes
    // has, and exposes what one takes and returns only as text.
    fn retyped(&self, class: usize, base: usize, name: &str) -> bool {
        let (Some(own), Some(inherited)) =
            (self.method_type(class, name), self.method_type(base, name))
        else {
            return false;
        };
        let (own, inherited) = match (own, inherited) {
            (MethodType::Function(_), MethodType::Function(_)) => return false,
            (MethodType::Function(own), MethodType::Callable(inherited)) => (own, inherited),
            (MethodType::Callable(own), MethodType::Function(inherited)) => match &inherited[..] {
                [inherited] => (vec![own], inherited.clone()),
                _ => return true,
            },
            (MethodType::Callable(own), MethodType::Callable(inherited)) => (vec![own], inherited),
        };
        !own.contains(&inherited) || self.ambiguous(&inherited)
    }

    // Report whether types that differ can have the text `ty`. ty shortens long
    // unions, and names a class without its module.
    fn ambiguous(&self, ty: &str) -> bool {
        ty.contains("... omitted")
            || ty
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|name| {
                    let entries = self.classes.entries.iter();
                    entries
                        .filter(|entry| entry.statement.name == *name)
                        .nth(1)
                        .is_some()
                })
    }

    fn method_type(&self, class: usize, name: &str) -> Option<MethodType> {
        let entry = &self.classes.entries[class];
        let model = &self.program.modules[entry.module].model;
        let def = entry.members.iter().find_map(|member| match member.kind {
            MemberKind::Function(def, Role::Method | Role::Decorated) if member.name == name => {
                Some(def)
            }
            _ => None,
        })?;
        let text = |ty: Type<'db>| ty.display(model.db(), &self.environment).to_string();
        if matches!(def.inferred_type(model), Some(Type::FunctionLiteral(_))) {
            let annotated = |annotation: Option<&Expr>| annotation?.inferred_type(model).map(text);
            let returns = annotated(def.returns.as_deref()).unwrap_or_default();
            let positional = def
                .parameters
                .posonlyargs
                .iter()
                .chain(&def.parameters.args);
            let mut taken = Vec::new();
            let mut accepted = Vec::new();
            for (position, parameter) in positional.enumerate() {
                if position > 0 {
                    if parameter.default.is_some() {
                        accepted.push(callable_text(&taken, &returns));
                    }
                    taken.push(annotated(parameter.annotation()).unwrap_or_default());
                }
            }
            accepted.push(callable_text(&taken, &returns));
            if def.parameters.vararg.is_some() {
                taken.push("*".to_owned());
                accepted.push(callable_text(&taken, &returns));
            }
            let mut keywords = def.parameters.kwonlyargs.iter();
            if keywords.any(|parameter| parameter.default.is_none()) {
                accepted.clear();
            }
            return Some(MethodType::Function(accepted));
        }
        let object = def.parameters.iter_non_variadic_params().next()?;
        let object = object.inferred_type(model)?;
        list_members::all_members(model.db(), &self.environment, object)
            .into_iter()
            .find(|member| self.classes.mangled(Some(class), &member.name) == name)
            .map(|member| MethodType::Callable(text(member.ty)))
    }

    // An accessor that a property of `base` has and its override in `class`
    // lacks.
    fn missing_accessor(&self, class: usize, base: usize, name: &str) -> Option<&'static str> {
        let has = |class: usize, role: Role| {
            self.classes.entries[class].members.iter().any(|member| {
                member.name == name
                    && matches!(member.kind, MemberKind::Function(_, found) if found == role)
            })
        };
        [(Role::Setter, "setter"), (Role::Deleter, "deleter")]
            .into_iter()
            .find_map(|(role, label)| (has(base, role) && !has(class, role)).then_some(label))
    }
}

// The type of a method without the object that it takes first, as ty displays
// a `Callable`.
enum MethodType {
    // One for each number of positional arguments that the function accepts.
    Function(Vec<String>),
    Callable(String),
}

fn callable_text(parameters: &[String], returns: &str) -> String {
    let end = if parameters.is_empty() { "" } else { ", /" };
    format!("({}{end}) -> {returns}", parameters.join(", "))
}

// How a class gives its instances an attribute.
enum Bound {
    Body(Kind),
    Slot,
    Instance,
    Declared,
}

impl Bound {
    fn of(classes: &Classes, class: usize, name: &str) -> Option<Self> {
        if let Some(kind) = Kind::of(classes, class, name) {
            return Some(Self::Body(kind));
        }
        if classes
            .slots(class)
            .is_some_and(|slots| slots.iter().any(|slot| slot == name))
        {
            return Some(Self::Slot);
        }
        let mut assignments = classes.entries[class].assignments.iter();
        // Assigning a property of a base class runs its setter.
        let instance = matches!(
            classes.lookup(class, name),
            Lookup::Instance | Lookup::Value { .. }
        );
        if instance && assignments.any(|set| set.name == name && !set.on_class) {
            return Some(Self::Instance);
        }
        let mut members = classes.entries[class].members.iter();
        members
            .any(|member| member.name == name)
            .then_some(Self::Declared)
    }
}

// The type of the object that declares a type variable, which is the same in
// every class that uses it.
fn declaration<'db>(model: &Model<'db>, variable: BoundTypeVarInstance<'db>) -> Type<'db> {
    Type::KnownInstance(KnownInstanceType::TypeVar(variable.typevar(model.db())))
}

// The declarations of the type variables that an expression names.
struct Variables<'m, 'db>(&'m Model<'db>, Vec<Type<'db>>);

impl Visitor<'_> for Variables<'_, '_> {
    fn visit_expr(&mut self, expr: &Expr) {
        let variable = match expr.inferred_type(self.0) {
            Some(Type::TypeVar(variable)) => Some(declaration(self.0, variable)),
            ty => ty.filter(|&ty| aliases::is_type_variable(self.0, ty)),
        };
        if let Some(variable) = variable
            && !self.1.contains(&variable)
        {
            self.1.push(variable);
        }
        visitor::walk_expr(self, expr);
    }
}
