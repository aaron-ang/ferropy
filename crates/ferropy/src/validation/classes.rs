//! Check class statements and the attributes of the program's classes.

use std::{collections::HashSet, mem, slice};

use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprContext, ExprName, Parameters, Stmt, StmtClassDef,
    StmtFunctionDef, TypeParam,
    visitor::{self, Visitor},
};
use ruff_python_stdlib::identifiers;
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{
    SemanticModel,
    types::{BoundTypeVarInstance, KnownInstanceType, Type, TypeVarKind, list_members},
};

use super::{Validator, exits, imports::imported};
use crate::{
    analysis::{
        self,
        aliases::{self, InferredType},
        classes::{
            Action, Base, Classes, Lookup, Member, MemberKind, Role, Scope, generic_base, origin,
            specializes,
        },
        decorators,
        dunder::Dunder,
        exceptions::{self, Attribute},
        managers,
    },
    marker,
    rust_type::{self, RustType, Union},
    syntax::{self, Unsupported},
};

impl<'a, 'db> Validator<'a, 'db> {
    // Check a class statement and the code in its body.
    pub(super) fn class_definition(&mut self, class: &'a StmtClassDef) {
        let index = self.classes.defined_by(self.model, class);
        self.check_class(index, class);
        let outer = (
            self.class.replace(index),
            mem::replace(&mut self.class_body, true),
            mem::take(&mut self.in_method),
        );
        for stmt in &class.body {
            if !analysis::unreachable(self.model, stmt.range()) {
                self.class_statement(index, stmt);
            }
        }
        (self.class, self.class_body, self.in_method) = outer;
    }

    // Check how the program defines a class: where, from what and under
    // which name.
    fn check_class(&mut self, index: usize, class: &'a StmtClassDef) {
        let name = class.name.range();
        let classes = self.classes;
        let found = &classes.entries[index];
        let place = match found.scope {
            Scope::Module | Scope::Function => None,
            Scope::Block => Some("class defined in a block"),
            Scope::Class => Some("class defined in a class"),
        };
        if let Some(place) = place {
            self.unsupported(name, &Unsupported::new(place, true));
        } else if matches!(found.scope, Scope::Function) {
            if self.in_method {
                self.unsupported(name, &Unsupported::new("class defined in a method", true));
            } else if let Some((outer, names)) = self.enclosing.last_mut() {
                if !names.insert(class.name.as_str()) {
                    let construct = format!("redefinition of `{}`", class.name);
                    self.unsupported(name, &Unsupported::new(construct, false));
                } else if imported(self.model, &outer.body).contains(class.name.as_str()) {
                    let construct = format!("class `{}` with the name of an import", class.name);
                    self.unsupported(name, &Unsupported::new(construct, false));
                }
            }
        } else if !self.functions.insert(class.name.as_str()) {
            let construct = format!("redefinition of `{}`", class.name);
            self.unsupported(name, &Unsupported::new(construct, false));
        } else if self.imported.contains(class.name.as_str()) {
            let construct = format!("class `{}` with the name of an import", class.name);
            self.unsupported(name, &Unsupported::new(construct, false));
        }
        self.check_decorators(index, class);
        if let Some(unsupported) = syntax::type_parameters(class.type_params.as_deref()) {
            self.unsupported(name, &unsupported);
        }
        self.check_keywords(index, class);
        self.check_bases(index, class);
        self.check_exception(index, class);
        self.check_dataclass(index, class);
        self.check_enumeration(index, class);
        self.check_members(index);
        self.check_overrides(index);
        self.check_siblings(index, class);
        self.check_values(index);
        self.check_slots(index);
        let mut private = PrivateNames {
            validator: self,
            class: index,
        };
        private.visit_body(&class.body);
        self.check_private_names(index, class);
        // The emitter would bind a variable of the module instead.
        for target in analysis::named_in_body(self.model, self.parsed, class) {
            let construct = "assignment expression in a class body";
            self.unsupported(target, &Unsupported::new(construct, false));
        }
    }

    // Python adds the class's name to a private name, so it can mean the same
    // variable as another name, while ty and the emitter compare the names as
    // written.
    fn check_private_names(&mut self, index: usize, class: &StmtClassDef) {
        let names = analysis::function_names(self.model, class);
        let mut same: Vec<_> = names
            .iter()
            .map(|name| (name, self.classes.mangled(Some(index), name)))
            .filter(|(name, mangled)| *name != mangled && names.contains(mangled))
            .collect();
        same.sort();
        for (name, mangled) in same {
            let construct = format!("using both `{name}` and `{mangled}` in a class");
            self.unsupported(class.name.range(), &Unsupported::new(construct, false));
        }
    }

    // The `__init_subclass__` that the class inherits (or its metaclass's
    // `__new__`/`__init__`) takes the keyword arguments.
    fn check_keywords(&mut self, index: usize, class: &'a StmtClassDef) {
        let hook = self
            .classes
            .lookup_after(index, index, Dunder::InitSubclass.into());
        let meta_takes_kw = self.classes.metaclass(index).is_some_and(|meta| {
            self.classes.defined(meta, Dunder::New).is_some()
                || self.classes.defined(meta, Dunder::Init).is_some()
        });
        for keyword in class.keywords() {
            let construct = match keyword.arg.as_deref() {
                None => "unpacking keyword arguments in a class statement",
                Some("metaclass") => {
                    if analysis::builtin(self.model, &keyword.value, "type") {
                        continue;
                    }
                    let valid_meta =
                        keyword.value.inferred_type(self.model).is_some_and(|ty| {
                            self.classes.exact(self.model, ty, None).is_some_and(
                                |(meta, on_class)| on_class && self.classes.is_metaclass(meta),
                            )
                        });
                    if valid_meta {
                        continue;
                    }
                    "metaclass other than `type` or a class that inherits from `type`"
                }
                Some(_) if !matches!(hook, Lookup::Function { .. }) && !meta_takes_kw => {
                    "keyword argument of a class without an `__init_subclass__` to take it"
                }
                Some(_) => {
                    self.visit_expr(&keyword.value);
                    continue;
                }
            };
            self.unsupported(keyword.range(), &Unsupported::new(construct, true));
        }
        if self.classes.metaclass_conflict(index) {
            self.unsupported(
                class.name.range(),
                &Unsupported::new("metaclass conflict between bases", false),
            );
        }
    }

    fn check_bases(&mut self, index: usize, class: &'a StmtClassDef) {
        let (generic, bases): (Vec<_>, Vec<_>) = class
            .bases()
            .iter()
            .partition(|base| generic_base(self.model, base));
        for base in generic {
            if !declares_variables(self.model, base) {
                let construct = "`TypeVarTuple` type parameter";
                self.unsupported(base.range(), &Unsupported::new(construct, false));
            }
        }
        for (base, expr) in self.classes.entries[index].bases.iter().zip(bases) {
            let construct = match base {
                Base::Exception(_) | Base::External(_) if self.reads_alias(expr) => continue,
                Base::Class(_) if self.generic_class(expr).is_none() => {
                    "base class other than the name of a class"
                }
                Base::Class(_) => continue,
                Base::Exception(name) => match exceptions::uncreatable(name) {
                    Some(planned) => {
                        let construct = format!("class that inherits from `{name}`");
                        self.unsupported(expr.range(), &Unsupported::new(construct, planned));
                        continue;
                    }
                    None if expr.is_name_expr() => continue,
                    None if exceptions::is_group(name)
                        && expr
                            .as_subscript_expr()
                            .is_some_and(|sub| sub.value.is_name_expr()) =>
                    {
                        continue;
                    }
                    None => "base class other than the name of a class",
                },
                Base::External(_) if analysis::builtin(self.model, expr, "object") => continue,
                Base::External(_) if analysis::builtin(self.model, expr, "type") => continue,
                Base::External(_) => "base class from outside the program",
                Base::Unknown => "base class that ty cannot determine",
            };
            self.unsupported(expr.range(), &Unsupported::new(construct, true));
        }
    }

    // The runtime holds what built-in exceptions define, so the program's
    // classes cannot give those names another meaning. An exception also keeps
    // the arguments of its `__init__`.
    fn check_exception(&mut self, index: usize, class: &StmtClassDef) {
        let classes = self.classes;
        if classes.exceptions(index).is_empty() {
            return;
        }
        for member in &classes.entries[index].members {
            let name = &member.name;
            if name == "__init__"
                && let MemberKind::Function(def, _) = member.kind
            {
                let positional = def
                    .parameters
                    .posonlyargs
                    .iter()
                    .chain(&def.parameters.args);
                for parameter in positional {
                    let ty = parameter.inferred_type(self.model);
                    let ty = ty.and_then(|ty| self.rust_type(ty).ok());
                    if ty == Some(RustType::Iterable) {
                        let construct = "exception argument that is an `Iterable`";
                        let range = parameter.parameter.range();
                        self.unsupported(range, &Unsupported::new(construct, true));
                    }
                }
            } else if name == "derive" && classes.is_group(index) {
                if let MemberKind::Function(def, Role::Method) = member.kind {
                    let parameters = &def.parameters;
                    let positional = parameters.posonlyargs.len() + parameters.args.len();
                    if positional != 2 || parameters.len() != 2 {
                        let construct =
                            "`derive` with parameters other than `self` and the exceptions";
                        self.unsupported(member.range, &Unsupported::new(construct, false));
                    }
                } else {
                    let construct = "binding `derive`, which a built-in exception defines, \
                                     to something other than a method";
                    self.unsupported(member.range, &Unsupported::new(construct, false));
                }
            } else if !syntax::special_name(name) && classes.inherits_builtin(index, name) {
                let construct = format!(
                    "binding `{name}`, which a built-in exception defines, in a class body"
                );
                self.unsupported(member.range, &Unsupported::new(construct, true));
            }
        }
        // The methods of a class that is no such exception use a field.
        for &base in &classes.line(index)[1..] {
            let entry = &classes.entries[base];
            let bound = entry.members.iter().map(|member| &member.name);
            let assigned = entry.assignments.iter().map(|assignment| &assignment.name);
            let hidden = bound.chain(assigned).find(|name| {
                !syntax::special_name(name)
                    && classes.inherits_builtin(index, name)
                    && !classes.inherits_builtin(base, name)
            });
            if let Some(name) = hidden {
                let construct = format!(
                    "inheriting `{name}` from `{}` and a built-in exception, which define it differently,",
                    entry.statement.name
                );
                self.unsupported(class.name.range(), &Unsupported::new(construct, false));
                return;
            }
        }
    }

    // Report whether every value of `ty` is an instance of `BaseExceptionGroup`
    // or a subclass of it defined in the program.
    fn is_group_type(&self, ty: Type<'db>) -> bool {
        exceptions::instance_of(self.model, ty, "BaseExceptionGroup")
            || match self.rust_type(ty) {
                Ok(RustType::Object(class)) => self.classes.is_group(class.index),
                Ok(RustType::Union(union)) => union
                    .members
                    .iter()
                    .all(|class| self.classes.is_group(class.index)),
                _ => false,
            }
    }

    // Check a method of an exception group that `call` calls, and report
    // whether the argument is a class or classes, which the caller must not
    // visit as a value.
    pub(super) fn check_group_call(&mut self, call: &'a ExprCall) -> bool {
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return false;
        };
        if !exceptions::is_group_method(&attr.attr)
            || exceptions::builtin_line(self.model, &attr.value).is_some()
        {
            return false;
        }
        let Some(ty) = attr.value.inferred_type(self.model) else {
            return false;
        };
        if !self.is_group_type(ty) {
            return false;
        }
        let [argument] = call.arguments.args.as_ref() else {
            return false;
        };
        if attr.attr.as_str() == "derive" {
            // A subclass that overrides `derive` accepts whatever parameter
            // type its method declares.
            let overrides = match self.rust_type(ty) {
                Ok(RustType::Object(class)) => matches!(
                    self.classes.lookup(class.index, "derive"),
                    Lookup::Function { .. }
                ),
                Ok(RustType::Union(union)) => union.members.iter().all(|class| {
                    matches!(
                        self.classes.lookup(class.index, "derive"),
                        Lookup::Function { .. }
                    )
                }),
                _ => false,
            };
            if overrides {
                return false;
            }
            // ty already rejects a call that no overload accepts.
            let sequence = argument
                .inferred_type(self.model)
                .and_then(|ty| self.rust_type(ty).ok());
            if !self.ty_errors.contains(&call.range())
                && !matches!(sequence, Some(RustType::List | RustType::Tuple))
            {
                let construct = "`derive` with a value other than a list or a tuple";
                self.unsupported(argument.range(), &Unsupported::new(construct, true));
            }
            return false;
        }
        // A group class matches the whole group, whose members ty then takes
        // for groups too.
        self.check_no_groups(argument, &format!("`{}` with", attr.attr));
        self.visit_caught_classes(argument, Some(&attr.attr));
        true
    }

    // Check the arguments of a call that makes an exception or runs its
    // `__init__`, and report whether `call` is one.
    pub(super) fn check_exception_call(&mut self, call: &ExprCall) -> bool {
        let alias = self
            .program
            .aliased_builtin(self.module, &call.func)
            .is_some();
        if alias || self.held_class(&call.func) {
            self.check_held_exception(call);
            return false;
        }
        let classes = self.classes;
        let mut args = &call.arguments.args[..];
        // The built-in classes whose `__init__` can run, if any, with those that
        // they derive from.
        let (name, line, raisable) =
            if let Some(line) = exceptions::builtin_line(self.model, &call.func) {
                if let Some(planned) = exceptions::uncreatable(line[0]) {
                    let construct = format!("creating `{}`", line[0]);
                    self.unsupported(call.func.range(), &Unsupported::new(construct, planned));
                    return true;
                }
                (line[0].to_owned(), line, true)
            } else {
                let builtin = |lookup| matches!(lookup, Lookup::Exception(_));
                let (class, line) = if let Some(class) = self.generic_class(&call.func) {
                    let builtin = builtin(classes.lookup(class, "__init__"));
                    let line = builtin.then(|| classes.exceptions(class));
                    (class, line.unwrap_or_default())
                } else if let Expr::Attribute(attr) = call.func.as_ref()
                    && &attr.attr == "__init__"
                {
                    if analysis::is_super(self.model, &attr.value)
                        && let Some(class) = self.class
                    {
                        // The `super()` of a base class can find another class
                        // for an object of a subclass.
                        let family = self.program.classes.family(class);
                        let line = family
                            .filter(|&of| builtin(classes.lookup_after(of, class, "__init__")))
                            .flat_map(|of| classes.exceptions(of));
                        (class, line.collect())
                    } else if let Some(class) = self.initialized(attr, args) {
                        args = &args[1..];
                        (class, classes.exceptions(class))
                    } else {
                        if exceptions::builtin_line(self.model, &attr.value).is_some() {
                            let construct =
                                "`__init__` of a built-in exception called on another object";
                            self.unsupported(call.range(), &Unsupported::new(construct, false));
                        }
                        return false;
                    }
                } else {
                    return false;
                };
                let name = classes.entries[class].statement.name.to_string();
                (name, line, !classes.exceptions(class).is_empty())
            };
        if !line.is_empty()
            && let Some((range, unsupported)) =
                exceptions::untranslated(self.model, &name, &line, args, &call.arguments.keywords)
        {
            self.unsupported(range, &unsupported);
        }
        raisable
    }

    // Check the arguments of `call`, whose callee holds a class, where its type
    // is a class that takes those of a built-in exception.
    fn check_held_exception(&mut self, call: &ExprCall) {
        let Some(made) = call.inferred_type(self.model) else {
            return;
        };
        let (name, line) = if let Some(line) = exceptions::line(self.model, made) {
            if let Some(planned) = exceptions::uncreatable(line[0]) {
                let construct = format!("creating `{}`", line[0]);
                self.unsupported(call.func.range(), &Unsupported::new(construct, planned));
                return;
            }
            (line[0].to_owned(), line)
        } else if let Some((class, _)) = self.classes.exact(self.model, made, self.class)
            && matches!(self.classes.lookup(class, "__init__"), Lookup::Exception(_))
        {
            let name = &self.classes.entries[class].statement.name;
            (name.to_string(), self.classes.exceptions(class))
        } else {
            return;
        };
        let arguments = &call.arguments;
        if let Some((range, unsupported)) = exceptions::untranslated(
            self.model,
            &name,
            &line,
            &arguments.args,
            &arguments.keywords,
        ) {
            self.unsupported(range, &unsupported);
        }
    }

    // The program's class whose object `class.__init__(object, ...)` changes,
    // where `attr` is `class.__init__` and nothing but built-in classes define
    // that method for `class`.
    fn initialized(&self, attr: &ExprAttribute, args: &[Expr]) -> Option<usize> {
        let object = args.first()?.inferred_type(self.model)?;
        let (object, false) = self.classes.exact(self.model, object, self.class)? else {
            return None;
        };
        let inherits = if let Some(line) = exceptions::builtin_line(self.model, &attr.value) {
            self.classes.exceptions(object).contains(&line[0])
        } else {
            let class = self.generic_class(&attr.value)?;
            matches!(self.classes.lookup(class, "__init__"), Lookup::Exception(_))
                && self.classes.line(object).contains(&class)
        };
        inherits.then_some(object)
    }

    // Code that uses an object of a base class also gets objects of its
    // subclasses, so each name must mean the same kind of attribute on both.
    fn check_overrides(&mut self, index: usize) {
        let classes = self.classes;
        let line = classes.line(index);
        let slots = classes.slots(index).unwrap_or_default();
        let own = classes.entries[index]
            .members
            .iter()
            .find(|member| member.name == "__slots__");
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
    fn check_values(&mut self, index: usize) {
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
    fn check_siblings(&mut self, index: usize, class: &StmtClassDef) {
        let classes = self.classes;
        let line = classes.line(index);
        let related = |a: usize, b: usize| classes.line(a).contains(&b);
        let mut reported = HashSet::new();
        for (position, &first) in line.iter().enumerate().skip(1) {
            for &second in &line[position + 1..] {
                // A base class that inherits from both has the same conflict.
                if line[1..]
                    .iter()
                    .any(|&base| related(base, first) && related(base, second))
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
        let entry = &self.classes.entries[class];
        let model = &self.program.modules[entry.module].model;
        let named = entry.statement.bases().iter();
        let named = named.filter(|expr| !generic_base(model, expr));
        entry.bases.iter().zip(named).find_map(|(parent, expr)| {
            let &Base::Class(parent) = parent else {
                return None;
            };
            let ty = if parent == base {
                ty
            } else {
                self.argument(parent, base, ty)?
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
        })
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
    fn stored_type(&self, class: usize, name: &str) -> Option<Type<'db>> {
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

    // Report whether the code being checked is directly in a method that can
    // return `NotImplemented`.
    pub(super) fn defers(&self) -> bool {
        self.class.is_some_and(|class| {
            matches!(self.enclosing.as_slice(), [(def, _)]
                if def.name.as_str().parse::<Dunder>().is_ok_and(Dunder::can_defer)
                    && self.classes.role_of(class, def).1 == Role::Method)
        })
    }

    // Report whether `def`, a method in the body of `class`, can return
    // `NotImplemented` and has a result of the type `returns` that does not
    // leave a `None` to stand for it.
    fn confuses_deferral(
        &self,
        class: usize,
        def: &StmtFunctionDef,
        dunder: Option<Dunder>,
        returns: &Expr,
    ) -> bool {
        if !dunder.is_some_and(Dunder::can_defer) {
            return false;
        }
        let distinct = returns
            .inferred_type(self.model)
            .and_then(|ty| self.rust_type(ty).ok())
            .is_none_or(|ty| matches!(ty.optional(), RustType::Optional(inner) if *inner == ty));
        !distinct
            && self.program.classes.family(class).any(|concrete| {
                analysis::classes::defers(self.program, self.classes, concrete, class, def)
            })
    }

    // The parameter of `__eq__` and `__ne__` is any value, since any value can
    // be compared with an object. The result of a comparison is a `bool`.
    fn check_comparison_method(&mut self, def: &StmtFunctionDef, dunder: Dunder) {
        let name: &str = dunder.into();
        let mut parameters = def.parameters.iter_non_variadic_params().skip(1);
        let mut found = Vec::new();
        if matches!(dunder, Dunder::Eq | Dunder::Ne)
            && let Some(other) = parameters.next().and_then(|other| other.annotation())
            && let Some(ty) = other.inferred_type(self.model)
            && self.rust_type(ty).is_ok()
            && !rust_type::anything(self.model.db(), &self.environment, ty)
        {
            let construct = format!("`{name}` with a parameter of a type other than `object`");
            found.push((other.range(), construct));
        }
        if let Some(returns) = def.returns.as_deref()
            && let Some(ty) = returns.inferred_type(self.model)
            && self.rust_type(ty).is_ok_and(|ty| ty != RustType::Bool)
        {
            let construct = format!("`{name}` that returns a type other than `bool`");
            found.push((returns.range(), construct));
        }
        for (range, construct) in found {
            self.unsupported(range, &Unsupported::new(construct, false));
        }
    }

    // The methods that the truth, `len`, `in`, an index and the conversions use
    // return the type that the runtime tests or converts: a `bool` for `__bool__`
    // and `__contains__`, an `int` or a `bool` for `__len__`, `__index__` and
    // `__int__`, a float for `__float__`, and a string for `__format__`.
    fn check_result_method(&mut self, def: &StmtFunctionDef, dunder: Dunder) {
        let name: &str = dunder.into();
        let (accepted, expected): (&[RustType], &str) = match dunder {
            Dunder::Len | Dunder::Index | Dunder::Int => (&[RustType::Int, RustType::Bool], "int"),
            Dunder::Float => (&[RustType::Number, RustType::F64], "float"),
            Dunder::Format => (&[RustType::String], "str"),
            _ => (&[RustType::Bool], "bool"),
        };
        if let Some(returns) = def.returns.as_deref()
            && let Some(ty) = returns.inferred_type(self.model)
            && !self.rust_type(ty).is_ok_and(|ty| accepted.contains(&ty))
        {
            let construct = format!("`{name}` that returns a type other than `{expected}`");
            self.unsupported(returns.range(), &Unsupported::new(construct, false));
        }
    }

    // `__iter__` and `__reversed__` return the iterator that the loops,
    // conversions and `reversed` take items from: a generator, or an object of
    // a class with a `__next__`. `__aiter__` returns one with an `__anext__`.
    fn check_iterator_method(&mut self, def: &StmtFunctionDef, dunder: Dunder) {
        let (_, next) = Dunder::iterators(dunder == Dunder::AIter);
        let Some(returns) = def.returns.as_deref() else {
            return;
        };
        let Some(ty) = returns.inferred_type(self.model) else {
            return;
        };
        let iterator = match self.rust_type(ty) {
            Ok(RustType::Generator) if dunder != Dunder::AIter => true,
            Ok(_)
                if dunder == Dunder::AIter
                    && rust_type::async_iterable(self.model.db(), &self.environment, ty)
                        .is_some() =>
            {
                true
            }
            Ok(ty) => {
                let classes = Self::object_classes(Some(ty));
                let mut methods = classes
                    .iter()
                    .map(|&class| self.classes.defined(class, next));
                !classes.is_empty() && methods.all(|method| method.is_some())
            }
            Err(_) => false,
        };
        if !iterator {
            let construct = format!("`{dunder}` that returns a type other than an iterator");
            self.unsupported(returns.range(), &Unsupported::new(construct, false));
        }
    }

    // `__await__` returns the generator that an `await` delegates to.
    fn check_await_method(&mut self, def: &StmtFunctionDef) {
        let Some(returns) = def.returns.as_deref() else {
            return;
        };
        let ty = returns.inferred_type(self.model);
        if !ty.is_some_and(|ty| self.rust_type(ty) == Ok(RustType::Generator)) {
            let construct = "`__await__` that returns a type other than a generator";
            self.unsupported(returns.range(), &Unsupported::new(construct, false));
        }
    }

    // `__exit__` and `__aexit__` return `bool` or `None`, which decides whether
    // the statement suppresses an exception. Its parameters can have the types
    // of the exception that a `with` statement passes, which a parameter with
    // no type of its own holds, and which it can only test or pass on.
    fn check_exit_method(&mut self, def: &StmtFunctionDef) {
        let name = &def.name;
        let returns = def.returns.as_deref();
        let result = returns
            .and_then(|returns| returns.inferred_type(self.model))
            .map(|ty| self.rust_type(ty));
        if !matches!(result, Some(Ok(RustType::Bool | RustType::None))) {
            let range = returns.map_or(def.name.range(), Ranged::range);
            let construct = format!("`{name}` that does not return `bool` or `None`");
            self.unsupported(range, &Unsupported::new(construct, false));
        }
        let mut exit_only = Vec::new();
        for param in def
            .parameters
            .posonlyargs
            .iter()
            .chain(&def.parameters.args)
            .skip(1)
        {
            let Some(annotation) = param.parameter.annotation.as_deref() else {
                continue;
            };
            if managers::opaque_annotation(self.model, annotation)
                || managers::object_annotation(self.model, annotation)
            {
                exit_only.push(param.parameter.name.as_str());
                continue;
            }
            let optional = annotation
                .inferred_type(self.model)
                .and_then(|ty| self.rust_type(ty).ok())
                == Some(RustType::Exception.optional());
            if !optional {
                let construct = format!(
                    "`{name}` parameter whose annotation is not `type[BaseException] | None`, `TracebackType | None`, `BaseException | None`, `Exception | None` or `object`"
                );
                self.unsupported(annotation.range(), &Unsupported::new(construct, false));
            }
        }
        if let Some(vararg) = &def.parameters.vararg {
            match vararg.annotation.as_deref() {
                Some(annotation) if managers::object_annotation(self.model, annotation) => {
                    exit_only.push(vararg.name.as_str());
                }
                annotation => {
                    let range = annotation.map_or(vararg.range(), Ranged::range);
                    let construct = format!("`{name}` with `*args` annotated other than `object`");
                    self.unsupported(range, &Unsupported::new(construct, false));
                }
            }
        }
        for (range, parameter) in exits::disallowed_reads(def, &exit_only) {
            let construct = format!(
                "reading `{parameter}`, a parameter of `{name}` that has no type of its own, other than to test it or pass it to `super().{name}`"
            );
            self.unsupported(range, &Unsupported::new(construct, false));
        }
    }

    // `__round__` takes the instance, and one number of digits when `round` is
    // given digits. The digits can have a default, which `round` without digits
    // passes. ty rejects a `round` call that leaves out a required digits argument.
    fn check_round_parameters(&mut self, def: &StmtFunctionDef, range: TextRange) {
        let parameters = &def.parameters;
        let positional = parameters.posonlyargs.len() + parameters.args.len();
        if !(1..=2).contains(&positional) || parameters.len() != positional {
            let construct =
                "`__round__` with parameters other than the instance and one number of digits";
            self.unsupported(range, &Unsupported::new(construct, false));
        }
    }

    fn check_members(&mut self, index: usize) {
        let classes = self.classes;
        let members = &classes.entries[index].members;
        for (position, member) in members.iter().enumerate() {
            let accessor = |kind: &MemberKind| match kind {
                MemberKind::Function(_, role @ (Role::Getter | Role::Setter | Role::Deleter)) => {
                    Some(*role)
                }
                _ => None,
            };
            // Annotations and the different accessors of one property share
            // a name.
            let rebound = members[..position].iter().any(|earlier| {
                earlier.name == member.name
                    && !matches!(earlier.kind, MemberKind::Declaration)
                    && !matches!(member.kind, MemberKind::Declaration)
                    && accessor(&earlier.kind)
                        .zip(accessor(&member.kind))
                        .is_none_or(|(earlier, role)| earlier == role)
            });
            if rebound {
                let construct = format!("binding `{}` twice in a class body", member.name);
                self.unsupported(member.range, &Unsupported::new(construct, false));
            }
            let special = syntax::special_name(&member.name);
            let expected = if member.dunder == Some(Dunder::InitSubclass) {
                Role::Class
            } else {
                Role::Method
            };
            match member.kind {
                MemberKind::Function(def, role) => {
                    let allowed_role = role == expected
                        || member.dunder == Some(Dunder::New) && role == Role::Static;
                    if special && member.dunder.is_none()
                        || member.dunder == Some(Dunder::New) && !self.classes.is_metaclass(index)
                    {
                        let construct = format!("method `{}`", member.name);
                        self.unsupported(member.range, &Unsupported::new(construct, true));
                    } else if special && !allowed_role {
                        let construct = format!("decorator on `{}`", member.name);
                        self.unsupported(member.range, &Unsupported::new(construct, false));
                    } else if def.is_async
                        && (special
                            && !member.dunder.is_some_and(|dunder| {
                                dunder == Dunder::Call
                                    || dunder.awaited()
                                    || dunder == Dunder::AIter && analysis::yields(def)
                            })
                            || matches!(role, Role::Getter | Role::Setter | Role::Deleter))
                    {
                        let construct = format!("`async` method `{}`", member.name);
                        self.unsupported(member.range, &Unsupported::new(construct, true));
                    } else if !def.is_async && member.dunder.is_some_and(Dunder::awaited) {
                        let construct = format!("`{}` that is not `async`", member.name);
                        self.unsupported(member.range, &Unsupported::new(construct, true));
                    } else if role == Role::Decorated {
                        self.check_decorated(index, def);
                    }
                    let first = def
                        .parameters
                        .posonlyargs
                        .iter()
                        .chain(&def.parameters.args);
                    if role != Role::Static && first.count() == 0 {
                        let construct =
                            "method without a positional parameter for its instance or class";
                        self.unsupported(member.range, &Unsupported::new(construct, false));
                    }
                    if member.dunder == Some(Dunder::Round) {
                        self.check_round_parameters(def, member.range);
                    }
                    let accessed = match role {
                        Role::Getter | Role::Deleter => 1,
                        Role::Setter => 2,
                        _ => match member.dunder.and_then(Dunder::positional_parameters) {
                            Some(count) => count,
                            None => continue,
                        },
                    };
                    let parameters = &def.parameters;
                    let positional = parameters.posonlyargs.len() + parameters.args.len();
                    // `__exit__` may take the instance and `*args` instead.
                    let varargs = member.dunder.is_some_and(Dunder::exits)
                        && role == Role::Method
                        && positional == 1
                        && parameters.vararg.is_some()
                        && parameters.len() == 2;
                    if !varargs && (positional != accessed || parameters.len() != accessed) {
                        let construct = format!(
                            "`{}` with parameters other than the {accessed} that Python passes by position",
                            member.name
                        );
                        self.unsupported(member.range, &Unsupported::new(construct, false));
                    }
                    self.check_method_result(index, member, def, role);
                }
                _ if special && !matches!(member.name.as_str(), "__slots__" | "__match_args__") => {
                    let construct = format!("binding `{}` in a class body", member.name);
                    self.unsupported(member.range, &Unsupported::new(construct, true));
                }
                _ => {}
            }
        }
    }

    // Check what `def`, a method in the body of `class`, returns.
    fn check_method_result(
        &mut self,
        class: usize,
        member: &Member,
        def: &StmtFunctionDef,
        role: Role,
    ) {
        if let Some(
            dunder @ (Dunder::Eq | Dunder::Ne | Dunder::Lt | Dunder::Le | Dunder::Gt | Dunder::Ge),
        ) = member.dunder
        {
            self.check_comparison_method(def, dunder);
        } else if let Some(dunder) = member.dunder
            && returns_result(dunder)
            && role == Role::Method
        {
            self.check_result_method(def, dunder);
        } else if let Some(dunder @ (Dunder::Iter | Dunder::Reversed | Dunder::AIter)) =
            member.dunder
            && role == Role::Method
        {
            self.check_iterator_method(def, dunder);
        } else if member.dunder.is_some_and(Dunder::exits) && role == Role::Method {
            self.check_exit_method(def);
        } else if member.dunder == Some(Dunder::Await) && role == Role::Method {
            self.check_await_method(def);
        } else if role == Role::Method
            && let Some(returns) = def.returns.as_deref()
            && self.confuses_deferral(class, def, member.dunder, returns)
        {
            let construct = format!(
                "`{}` that can return `NotImplemented` and whose other results can be `None` or have no single type",
                member.name
            );
            self.unsupported(returns.range(), &Unsupported::new(construct, false));
        } else if role == Role::Method
            && !matches!(
                member.dunder,
                Some(Dunder::Del | Dunder::Iter | Dunder::Reversed)
            )
            && let Some(returns) = def.returns.as_deref()
            && self.iterable(returns)
        {
            let construct = format!("`{}` that returns an `Iterable`", member.name);
            self.unsupported(returns.range(), &Unsupported::new(construct, false));
        }
    }

    // The value that the decorators of a method return replaces it in the
    // class, which calls it with the object as a function does.
    fn check_decorated(&mut self, index: usize, def: &'a StmtFunctionDef) {
        let running = decorators::running(self.program, self.module, def);
        let descriptor = decorators::descriptor(self.model, def);
        let returns = def.inferred_type(self.model);
        // The method runs for objects of its own class only.
        let object = self.program.classes.object(index);
        let first = def.parameters.iter_non_variadic_params().next();
        let wider = first
            .and_then(|first| first.annotation())
            .filter(|annotation| {
                let ty = annotation.inferred_type(self.model);
                ty.is_some_and(|ty| self.rust_type(ty).is_ok_and(|ty| ty != object))
            });
        let rejected = if let Some(decorator) = descriptor {
            let construct = "`staticmethod`, `classmethod` or a property with another decorator";
            Some((decorator.range(), construct))
        } else if let Some(annotation) = wider {
            let construct = "decorated method that takes objects of another class than its own";
            Some((annotation.range(), construct))
        } else if returns
            .is_some_and(|ty| self.rust_type(ty).is_ok_and(|ty| ty != RustType::Function))
        {
            let construct = "decorator that makes a method something other than a function";
            Some((running[0].range(), construct))
        } else {
            None
        };
        if let Some((range, construct)) = rejected {
            self.unsupported(range, &Unsupported::new(construct, false));
        }
        if descriptor.is_none() {
            for decorator in &running {
                if !marker::marker(self.program, self.model, &decorator.expression) {
                    self.visit_expr(&decorator.expression);
                }
            }
        }
    }

    // The attributes `__slots__` names must be known, and the class cannot
    // also give one of them a value.
    fn check_slots(&mut self, index: usize) {
        let classes = self.classes;
        let Some(slots) = classes.entries[index]
            .members
            .iter()
            .find(|member| member.name == "__slots__")
        else {
            return;
        };
        let Some(names) = classes.slots(index) else {
            let construct = "`__slots__` other than literal names";
            self.unsupported(slots.range, &Unsupported::new(construct, false));
            return;
        };
        for name in names {
            if !identifiers::is_identifier(&name) {
                let construct = format!("`__slots__` with `{name}`, which is not a name");
                self.unsupported(slots.range, &Unsupported::new(construct, false));
            } else if name.starts_with("__")
                && name.ends_with("__")
                && !matches!(name.as_str(), "__dict__" | "__weakref__")
            {
                // The slot hides the method of that name in the classes after it.
                let construct = format!("`__slots__` with the special name `{name}`");
                self.unsupported(slots.range, &Unsupported::new(construct, false));
            } else if classes.entries[index].members.iter().any(|member| {
                member.name == name && !matches!(member.kind, MemberKind::Declaration)
            }) {
                let construct = format!("`__slots__` with `{name}`, which the class body binds");
                self.unsupported(slots.range, &Unsupported::new(construct, false));
            }
        }
    }

    fn class_statement(&mut self, index: usize, stmt: &'a Stmt) {
        match stmt {
            Stmt::AnnAssign(_) if self.field_statement(index, stmt) => {}
            Stmt::FunctionDef(def) if decorators::overload(self.model, def) => {
                self.overload_signature(def);
            }
            Stmt::FunctionDef(def) => {
                let (_, role) = self.classes.role_of(index, def);
                self.method(def, role);
            }
            Stmt::Assign(assign) if let [Expr::Name(name)] = assign.targets.as_slice() => {
                let enumeration = self.classes.entries[index].enumeration.as_ref();
                let numbered = enumeration.is_some_and(|found| found.numbers(name));
                if &name.id != "__slots__" && !numbered {
                    self.visit_stmt(stmt);
                }
            }
            Stmt::AnnAssign(assign) if let Expr::Name(name) = assign.target.as_ref() => {
                if assign.value.is_none() {
                    self.visit_annotation(&assign.annotation);
                } else if &name.id != "__slots__" {
                    self.visit_stmt(stmt);
                }
            }
            Stmt::ClassDef(_) | Stmt::Pass(_) => self.visit_stmt(stmt),
            Stmt::Expr(s) if s.value.is_string_literal_expr() => {}
            _ => {
                let construct = "class body statement other than an assignment to a name";
                self.unsupported(self.head(stmt), &Unsupported::new(construct, false));
            }
        }
    }

    // The class that `expr` names, directly or through its module.
    pub(super) fn named_class(&self, expr: &Expr) -> Option<usize> {
        let ty = expr.inferred_type(self.model)?;
        match self.classes.exact(self.model, ty, self.class)? {
            (class, true)
                if let Expr::Name(name) = expr
                    && (self.program.names_class_statically(self.module, expr)
                        || self.names_class_parameter(name)) =>
            {
                Some(class)
            }
            (class, true)
                if let Expr::Attribute(attr) = expr
                    && self.program.module_of(self.module, &attr.value).is_some() =>
            {
                Some(class)
            }
            _ => None,
        }
    }

    // Report whether `name` is the `cls` of a class method around it, which
    // means the class that the method runs for.
    fn names_class_parameter(&self, name: &ExprName) -> bool {
        let Some(class) = self.class else {
            return false;
        };
        let names = |def: &StmtFunctionDef| {
            let first = def.parameters.iter().next();
            self.classes.role_of(class, def).1 == Role::Class
                && first.is_some_and(|parameter| {
                    let parameter = parameter.name().range();
                    analysis::names_parameter(self.model, self.parsed, name, parameter)
                })
        };
        self.enclosing.iter().any(|(def, _)| names(def))
    }

    // The class that `expr` names, which can have type arguments.
    pub(super) fn generic_class(&self, expr: &Expr) -> Option<usize> {
        self.named_class(origin(self.model, expr))
    }

    // Check code that reads, sets or deletes an attribute of an object or a
    // class, and report whether `expr` is such code. `called` tells whether
    // a call calls the attribute.
    pub(super) fn object_attribute(&mut self, attr: &'a ExprAttribute, called: bool) -> bool {
        let calls = called;
        // A call of a function that an attribute holds reads it first.
        let called = called && !self.holds_function(attr) && !self.is_object_instance(attr);
        if let Expr::Call(call) = attr.value.as_ref()
            && analysis::is_super(self.model, &attr.value)
        {
            let known = [attr.range(), call.range()];
            if known.iter().any(|range| self.ty_errors.contains(range)) {
                return true;
            }
            if let Some(construct) = self.super_error(attr, call, called) {
                self.unsupported(attr.range(), &construct);
            } else if !called {
                self.check_attribute(attr);
            }
            return true;
        }
        let Some(ty) = attr.value.inferred_type(self.model) else {
            return false;
        };
        if self.exception_attribute(attr, ty, called) {
            return true;
        }
        // The name of any class is a `str` that the runtime gives.
        if attr.attr.as_str() == "__name__"
            && attr.ctx.is_load()
            && !called
            && matches!(self.rust_type(ty), Ok(RustType::Class))
        {
            self.visit_expr(&attr.value);
            return true;
        }
        if attr.attr.as_str() == "__callback__"
            && attr.ctx.is_load()
            && !called
            && matches!(self.rust_type(ty), Ok(RustType::WeakRef))
        {
            self.visit_expr(&attr.value);
            return true;
        }
        let found = self.classes.of_type(self.model, ty, self.class);
        if found.is_empty() {
            let held = matches!(self.rust_type(ty), Ok(RustType::Class))
                && !specializes(self.model, &attr.value)
                && !self
                    .program
                    .names_class_statically(self.module, &attr.value)
                && !self.ty_errors.contains(&attr.range());
            if held {
                self.visit_expr(&attr.value);
                let construct = held_attribute(&attr.attr);
                self.unsupported(attr.range(), &construct);
            }
            return held;
        }
        let named = self.generic_class(&attr.value);
        if named.is_none() {
            self.visit_expr(&attr.value);
        }
        if named.is_none()
            && !self
                .program
                .names_class_statically(self.module, &attr.value)
            && let Some(classes) =
                self.classes
                    .held(&self.program.classes, self.model, ty, self.class)
        {
            self.held_attribute(attr, &classes, calls);
            return true;
        }
        let Some((class, on_class)) = self.classes.exact(self.model, ty, self.class) else {
            if let Ok(RustType::Union(union)) = self.rust_type(ty) {
                self.union_attribute(attr, union, called);
            } else {
                self.check_union(&attr.value);
            }
            return true;
        };
        if on_class && named.is_none() {
            // Visiting the value reported it.
            return true;
        }
        let name = self.classes.mangled(self.class, &attr.attr);
        // Python looks an attribute up on the object that `Box[int]` makes first.
        if attr.value.is_subscript_expr()
            && on_class
            && (!called || name.starts_with('_') || name == "copy_with")
        {
            let construct = format!("attribute `{name}` of a class with type arguments");
            self.unsupported(attr.range(), &Unsupported::new(construct, false));
        } else if let Some(construct) = self.attribute_error(attr, class, on_class, &name, called) {
            self.unsupported(attr.range(), &construct);
        } else if attr.ctx.is_load() && !called {
            self.check_attribute(attr);
        }
        true
    }

    // Check an attribute of a class that a value holds, one of `classes`, with
    // the check for each of them.
    fn held_attribute(&mut self, attr: &ExprAttribute, classes: &[usize], called: bool) {
        let name = self.classes.mangled(self.class, &attr.attr);
        let methods: HashSet<_> = classes
            .iter()
            .map(|&class| match self.classes.lookup(class, &name) {
                Lookup::Function {
                    owner,
                    role: Role::Method,
                    ..
                } => Some(owner),
                _ => None,
            })
            .collect();
        let error = if syntax::special_name(&name) {
            Some(held_attribute(&name))
        } else if called && methods.len() > 1 {
            // The object can be of a class that the held class does not have.
            Some(Unsupported::new(
                format!(
                    "calling `{}`, which subclasses override, through a class that a value holds",
                    attr.attr
                ),
                false,
            ))
        } else {
            classes.iter().find_map(|&class| {
                let lookup = self.classes.lookup(class, &name);
                let called = called && matches!(lookup, Lookup::Function { .. });
                self.attribute_error(attr, class, true, &name, called)
            })
        };
        if let Some(construct) = error {
            self.unsupported(attr.range(), &construct);
        } else if attr.ctx.is_load() && !called {
            self.check_attribute(attr);
        }
    }

    // In a class method, `cls` can be a class that inherits from the one that
    // defines the method, and `cls.method(object)` runs that class's method. ty
    // accepts an object of the defining class, which the method may not take.
    pub(super) fn check_receiver(&mut self, call: &ExprCall) {
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return;
        };
        let Some(ty @ Type::SubclassOf(_)) = attr.value.inferred_type(self.model) else {
            return;
        };
        if self.generic_class(&attr.value).is_none() {
            return;
        }
        let Some((class, _)) = self.classes.exact(self.model, ty, self.class) else {
            return;
        };
        let Some(Lookup::Function {
            owner,
            role: Role::Method | Role::Decorated,
            ..
        }) = self.found(attr)
        else {
            return;
        };
        let name = self.classes.mangled(self.class, &attr.attr);
        let overridden = self.program.classes.family(class).any(|class| {
            !matches!(self.classes.lookup(class, &name), Lookup::Function { owner: found, .. } if found == owner)
        });
        let db = self.model.db();
        let is_self = |ty: Type| {
            matches!(ty, Type::TypeVar(variable)
                if matches!(variable.typevar(db).kind(db), TypeVarKind::TypingSelf { .. }))
        };
        let first = call.arguments.args.first();
        let own = first
            .and_then(|object| object.inferred_type(self.model))
            .is_some_and(|ty| match ty {
                // A test can narrow `Self`, which stays an object of its class.
                Type::Intersection(narrowed) => narrowed.iter_positive(db).any(is_self),
                ty => is_self(ty),
            });
        if overridden && !own {
            let construct = format!(
                "calling `{}` of `cls` without an object of type `Self` as the first argument",
                attr.attr
            );
            self.unsupported(attr.range(), &Unsupported::new(construct, false));
        }
    }

    // Report whether `attr` reads a function that an attribute of an object or
    // a class holds, rather than one of the class's methods.
    pub(super) fn holds_function(&self, attr: &ExprAttribute) -> bool {
        !syntax::special_name(&attr.attr)
            && self.found(attr).is_some_and(|lookup| {
                !matches!(lookup, Lookup::Function { .. } | Lookup::Exception(_))
            })
            && attr.inferred_type(self.model).is_some_and(|ty| {
                rust_type::is_function(self.model.db(), ty)
                    || self.rust_type(ty) == Ok(RustType::Class)
            })
    }

    // Report whether `expr` is an object of the program's classes. A call
    // of an object calls its `__call__`.
    pub(super) fn is_object_instance(&self, expr: &impl InferredType) -> bool {
        expr.inferred_type(self.model).is_some_and(|ty| {
            matches!(
                self.classes.exact(self.model, ty, self.class),
                Some((_, false))
            )
        })
    }

    // Report whether `attr` reads a method that a decorator returned or that
    // the program replaces at runtime.
    pub(super) fn reads_decorated(&self, attr: &ExprAttribute) -> bool {
        let name = self.classes.mangled(self.class, &attr.attr);
        matches!(
            self.found(attr),
            Some(Lookup::Function { owner, role, .. })
                if self.classes.is_dynamic_method(owner, role, &name)
        )
    }

    // What an attribute of an object or a class of the program finds.
    fn found(&self, attr: &ExprAttribute) -> Option<Lookup<'a>> {
        if analysis::is_super(self.model, &attr.value) {
            self.class.map(|class| {
                let name = self.classes.mangled(self.class, &attr.attr);
                self.classes.lookup_after(class, class, &name)
            })
        } else {
            attr.value.inferred_type(self.model).and_then(|ty| {
                let (class, _) = self.classes.exact(self.model, ty, self.class)?;
                let name = self.classes.mangled(self.class, &attr.attr);
                Some(self.classes.lookup(class, &name))
            })
        }
    }

    // Check code that uses an attribute of a built-in exception class, or of
    // an exception that no single class of the program describes, and report
    // whether `attr` is such code.
    fn exception_attribute(
        &mut self,
        attr: &'a ExprAttribute,
        ty: Type<'db>,
        called: bool,
    ) -> bool {
        let named = exceptions::builtin_line(self.model, &attr.value).is_some();
        let attribute = Attribute::named(&attr.attr);
        let group = self.is_group_type(ty);
        let several = match self.rust_type(ty) {
            Ok(RustType::Exception) => true,
            Ok(RustType::Object(class)) => {
                class.exception
                    && attribute.is_some_and(|attribute| {
                        !matches!(attribute, Attribute::Code | Attribute::Value)
                    })
                    && self.classes.exact(self.model, ty, self.class).is_none()
            }
            // Only a name that every member gets from the built-in class.
            Ok(RustType::Union(union)) => {
                let name = self.classes.mangled(self.class, &attr.attr);
                union.members.iter().all(|class| {
                    class.exception
                        && matches!(
                            self.classes.lookup(class.index, &name),
                            Lookup::Exception(_)
                        )
                })
            }
            _ => false,
        };
        if !named && !several {
            return false;
        }
        if !named {
            self.visit_expr(&attr.value);
        }
        // `check_exception_call` checks what the method receives.
        if self.ty_errors.contains(&attr.range()) || named && called && &attr.attr == "__init__" {
            return true;
        }
        // `check_group_call` checks the argument of a method of a group.
        if !named && called && group && exceptions::is_group_method(&attr.attr) {
            return true;
        }
        let stops = attribute == Some(Attribute::Value)
            && exceptions::instance_of(self.model, ty, "StopIteration");
        if !named && stops && attr.ctx.is_load() {
            self.unsupported(attr.range(), &unread_value());
            return true;
        }
        let available = match attribute {
            Some(Attribute::Args | Attribute::Cause) => true,
            Some(Attribute::Code) => exceptions::instance_of(self.model, ty, "SystemExit"),
            Some(Attribute::Message | Attribute::Exceptions) => group,
            Some(Attribute::Value) => stops,
            None => false,
        };
        if named || called || !available || attr.ctx.is_del() {
            self.unsupported(attr.range(), &builtin_attribute(&attr.attr));
        } else if attr.ctx.is_load() {
            self.check_attribute(attr);
        }
        true
    }

    // Check an expression that is an attribute of an object or a class of the
    // program, and report whether it is one.
    pub(super) fn own_attribute(&mut self, expr: &'a Expr) -> bool {
        matches!(expr, Expr::Attribute(attr) if self.object_attribute(attr, false))
    }

    // Check the type of the value an attribute holds. Native code that works
    // on the interpreter's objects checks it as it runs, so an unknown type
    // stops only the emitter.
    fn check_attribute(&mut self, attr: &ExprAttribute) {
        if self.typed
            && let Some((_, reason)) = self.type_error_of(attr.inferred_type(self.model))
            && !self.ty_errors.contains(&attr.range())
        {
            self.add(attr, "unsupported-type", &reason);
        }
    }

    // Check an attribute of a union of classes with the check for each member.
    fn union_attribute(&mut self, attr: &ExprAttribute, union: &Union, called: bool) {
        let name = self.classes.mangled(self.class, &attr.attr);
        // A function held in an attribute is called as a value, which the
        // emitter does for each member that holds one.
        let error = union.members.iter().find_map(|class| {
            let held = matches!(
                self.classes.lookup(class.index, &name),
                Lookup::Instance | Lookup::Value { .. }
            );
            self.attribute_error(attr, class.index, false, &name, called && !held)
        });
        if let Some(construct) = error {
            self.unsupported(attr.range(), &construct);
        } else if attr.ctx.is_load() && !called {
            self.check_attribute(attr);
        }
    }

    // The construct that keeps the emitter from accessing an attribute.
    fn attribute_error(
        &self,
        attr: &ExprAttribute,
        class: usize,
        on_class: bool,
        name: &str,
        called: bool,
    ) -> Option<Unsupported> {
        if let Some(construct) = self.enum_attribute_error(class, on_class, name) {
            return Some(construct);
        }
        let lookup = self.classes.lookup(class, name);
        let dunder = name.parse::<Dunder>().ok();
        let text = dunder.is_some_and(Dunder::converts_to_text);
        if let Lookup::Exception(_) = lookup {
            let runs = called
                && (on_class && dunder == Some(Dunder::Init)
                    || text
                    || !on_class && exceptions::is_group_method(name));
            let available = !called && !on_class && !attr.ctx.is_del();
            if available && attr.ctx.is_load() && Attribute::named(name) == Some(Attribute::Value) {
                return Some(unread_value());
            }
            let known = runs || available && Attribute::named(name).is_some();
            return (!known).then(|| builtin_attribute(name));
        }
        // A base class's own version of a method that Python calls.
        let base = called && on_class && matches!(dunder, Some(Dunder::Init | Dunder::Del))
            || called && text;
        if syntax::special_name(name) && !base {
            return Some(Unsupported::new(format!("attribute `{name}`"), true));
        }
        if on_class && self.classes.slot_field(class, name).is_some() {
            let construct = format!("attribute `{name}` of a dataclass with `slots`");
            return Some(Unsupported::new(construct, true));
        }
        let (construct, planned) = match (&lookup, attr.ctx) {
            _ if called && self.initializes_fields(class, name) => {
                ("calling the `__init__` of a dataclass".to_owned(), true)
            }
            (Lookup::Function { .. }, ExprContext::Load) if called => return None,
            (Lookup::Function { owner, role, .. }, ExprContext::Load)
                if self.reads_method(*owner, *role, name) =>
            {
                return None;
            }
            (Lookup::Function { .. }, ExprContext::Load) => {
                (format!("method `{name}` as a value"), true)
            }
            (
                Lookup::Function {
                    owner,
                    role: role @ (Role::Method | Role::Decorated),
                    ..
                },
                ExprContext::Store,
            ) if on_class && self.can_replace_method(attr, class, *owner, *role, name) => {
                return None;
            }
            (Lookup::Function { .. }, ExprContext::Del) if on_class => {
                (format!("deleting the method `{name}`"), true)
            }
            (Lookup::Function { .. }, _) => (format!("replacing the method `{name}`"), true),
            // `object` defines these.
            (Lookup::Instance, _) if base => return None,
            _ if called => (format!("calling the value of attribute `{name}`"), true),
            (Lookup::Exception(_) | Lookup::Other, _) => (format!("attribute `{name}`"), false),
            (Lookup::Property { .. }, _) if on_class => {
                (format!("property `{name}` as a value"), true)
            }
            (Lookup::Descriptor(desc), ctx) => {
                return self.descriptor_attribute_error(class, name, *desc, on_class, ctx);
            }
            (Lookup::Instance, ExprContext::Load)
                if on_class && self.allows_metaclass_attribute(class, name, called) =>
            {
                return None;
            }
            (Lookup::Instance, _) if on_class => (
                format!("attribute `{name}` of a class whose body does not assign it"),
                true,
            ),
            (Lookup::Value { .. }, ExprContext::Del) if on_class => {
                (format!("deleting the class attribute `{name}`"), false)
            }
            (Lookup::Value { owner, .. }, ExprContext::Store)
                if on_class && (*owner != class || self.inherited(&attr.value, class, name)) =>
            {
                (
                    format!("assigning attribute `{name}` of a class that can inherit it"),
                    true,
                )
            }
            (Lookup::Instance | Lookup::Value { .. }, ExprContext::Store)
                if !on_class && !self.classes.has_slot(class, name) =>
            {
                (
                    format!("assigning attribute `{name}`, which `__slots__` leaves out"),
                    false,
                )
            }
            (_, ExprContext::Load) if !on_class && self.binds_function(class, name) => {
                (bound_function(name), true)
            }
            _ => return None,
        };
        Some(Unsupported::new(construct, planned))
    }

    fn descriptor_attribute_error(
        &self,
        class: usize,
        name: &str,
        desc: analysis::classes::Descriptor,
        on_class: bool,
        ctx: ExprContext,
    ) -> Option<Unsupported> {
        if on_class && matches!(ctx, ExprContext::Store | ExprContext::Del) {
            return Some(Unsupported::new(
                format!("replacing or deleting descriptor `{name}` on a class"),
                true,
            ));
        }
        if !on_class
            && ctx == ExprContext::Store
            && !desc.is_data()
            && !self.classes.has_slot(class, name)
        {
            return Some(Unsupported::new(
                format!("assigning attribute `{name}`, which `__slots__` leaves out"),
                false,
            ));
        }
        None
    }

    fn can_replace_method(
        &self,
        attr: &ExprAttribute,
        class: usize,
        owner: usize,
        role: Role,
        name: &str,
    ) -> bool {
        owner == class
            && !matches!(
                attr.value.inferred_type(self.model),
                Some(Type::SubclassOf(_))
            )
            && self.reads_method(owner, role, name)
    }

    fn allows_metaclass_attribute(&self, class: usize, name: &str, called: bool) -> bool {
        let Some((_, meta_lookup)) = self.classes.lookup_metaclass(class, name) else {
            return false;
        };
        match meta_lookup {
            Lookup::Function { .. } if called => true,
            Lookup::Function { owner, role, .. } => self.reads_method(owner, role, name),
            Lookup::Value { .. } | Lookup::Descriptor(_) => true,
            _ => false,
        }
    }

    // Report whether code can read the method of `owner` that `attr` names as a
    // value: a method, a static method or a class method without overloads.
    fn reads_method(&self, owner: usize, role: Role, name: &str) -> bool {
        let entry = &self.classes.entries[owner];
        let model = &self.program.modules[entry.module].model;
        let readable = matches!(
            role,
            Role::Method | Role::Static | Role::Class | Role::Decorated
        );
        readable && !decorators::overloaded_method(model, entry.statement, name)
    }

    // Report whether a class can hold a function as the attribute `name` of
    // its instances. Reading that through an instance gives a bound method,
    // as reading a function that a `def` in the class body binds does.
    pub(super) fn binds_function(&self, class: usize, name: &str) -> bool {
        let classes = self.classes;
        let holds = |ty| rust_type::holds_function(self.model.db(), &self.environment, ty);
        // ty does not tell the bound of a type variable, but only stores its
        // values where the type of the attribute accepts them.
        let mut declared = classes
            .sharing(class, name)
            .filter_map(|owner| self.stored_type(owner, name))
            .peekable();
        if declared.peek().is_some() && !declared.any(holds) {
            return false;
        }
        classes.sharing(class, name).any(|owner| {
            let entry = &classes.entries[owner];
            let model = |module: usize| &self.program.modules[module].model;
            let bound = entry.members.iter().filter(|member| member.name == name);
            let bound = bound.filter_map(|member| match member.kind {
                MemberKind::Value(value) => value.inferred_type(model(entry.module)),
                _ => None,
            });
            let assigned = entry.assignments.iter().filter(|set| {
                set.on_class && set.name == name && matches!(set.action, Action::Bind)
            });
            let assigned = assigned.filter_map(|set| set.target.inferred_type(model(set.module)));
            bound.chain(assigned).any(holds)
        })
    }
}

fn bound_function(name: &str) -> String {
    format!("reading `{name}`, which a class can set to a function, through an object")
}

impl Validator<'_, '_> {
    // Report whether `expr` can hold a subclass of `class` that inherits the
    // attribute `name`.
    fn inherited(&self, expr: &Expr, class: usize, name: &str) -> bool {
        matches!(expr.inferred_type(self.model), Some(Type::SubclassOf(_)))
            && self.program.classes.family(class).any(|class| {
                !matches!(self.classes.lookup(class, name), Lookup::Value { owner, .. } if owner == class)
            })
    }

    // The construct that keeps the emitter from using what `super()` finds.
    fn super_error(
        &self,
        attr: &ExprAttribute,
        call: &ExprCall,
        called: bool,
    ) -> Option<Unsupported> {
        let unsupported = |construct: String, planned| Some(Unsupported::new(construct, planned));
        if !call.arguments.is_empty() {
            return unsupported("`super` with arguments".to_owned(), false);
        }
        let method = self.enclosing.first().map(|(def, _)| *def);
        let (Some(class), Some(method), true) =
            (self.class, method, self.supers.contains(&call.range()))
        else {
            let construct = "`super()` outside the statements of a method".to_owned();
            return unsupported(construct, false);
        };
        if !attr.ctx.is_load() {
            return unsupported("assigning through `super()`".to_owned(), false);
        }
        let name = self.classes.mangled(self.class, &attr.attr);
        let on_class = self.classes.role_of(class, method).1 == Role::Class;
        let found = self.classes.lookup_after(class, class, &name);
        let dunder = name.parse::<Dunder>().ok();
        let default = dunder == Some(Dunder::Init) || dunder.is_some_and(Dunder::converts_to_text);
        // `object` defines this one too.
        let ends = dunder == Some(Dunder::InitSubclass);
        let meta_type_hook = self.classes.is_metaclass(class)
            && matches!(dunder, Some(Dunder::New | Dunder::Init | Dunder::Call));
        if let Lookup::Exception(_) = found {
            let known =
                called && (!on_class && (default || exceptions::is_group_method(&name)) || ends);
            return (!known).then(|| builtin_attribute(&name));
        }
        if syntax::special_name(&name) && !(called && dunder.is_some()) {
            return unsupported(format!("attribute `{name}`"), true);
        }
        // The method that `super()` finds depends on the class of the object.
        if dunder.is_some_and(Dunder::can_defer)
            && !self.deferred.contains(&attr.range())
            && self.program.classes.family(class).any(|concrete| {
                match self.classes.lookup_after(concrete, class, &name) {
                    Lookup::Function {
                        owner,
                        def: Some(def),
                        ..
                    } => {
                        analysis::classes::defers(self.program, self.classes, concrete, owner, def)
                    }
                    _ => false,
                }
            })
        {
            let construct =
                format!("using the result of an `{name}` that can return `NotImplemented`");
            return unsupported(construct, false);
        }
        match found {
            Lookup::Function { role, .. }
                if called && !(on_class && matches!(role, Role::Method | Role::Decorated)) =>
            {
                None
            }
            Lookup::Function { .. } => unsupported(format!("method `{name}` as a value"), true),
            Lookup::Instance if called && (!on_class && default || ends || meta_type_hook) => None,
            _ if called => unsupported(format!("calling the value of attribute `{name}`"), true),
            Lookup::Property { .. } if on_class => {
                unsupported(format!("property `{name}` as a value"), true)
            }
            Lookup::Value { .. } if !on_class && self.binds_function(class, &name) => {
                unsupported(bound_function(&name), true)
            }
            Lookup::Value { .. } | Lookup::Property { .. } | Lookup::Descriptor(_) => None,
            Lookup::Instance => unsupported(
                format!("reading `{name}`, which no base class body binds, through `super()`"),
                false,
            ),
            Lookup::Exception(_) | Lookup::Other => {
                unsupported(format!("attribute `{name}`"), false)
            }
        }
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

// What the body of one class makes of a name.
#[derive(PartialEq)]
enum Kind {
    Value,
    Property,
    Function(Role),
    Other,
}

impl Kind {
    fn of(classes: &Classes, class: usize, name: &str) -> Option<Self> {
        let mut bindings = classes.entries[class].members.iter().filter(|member| {
            member.name == name && !matches!(member.kind, MemberKind::Declaration)
        });
        bindings.next().map(|member| match member.kind {
            MemberKind::Function(_, Role::Getter | Role::Setter | Role::Deleter) => Self::Property,
            // Both bind the object that a call goes through.
            MemberKind::Function(_, Role::Decorated) => Self::Function(Role::Method),
            MemberKind::Function(_, role) => Self::Function(role),
            MemberKind::Value(_) => Self::Value,
            MemberKind::Declaration | MemberKind::Other => Self::Other,
        })
    }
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

// Finds the calls of `super` in the statements of a method, where it reads
// the method's first parameter. A comprehension has a scope of its own on
// some releases.
pub(super) struct Supers<'m, 'db> {
    model: &'m SemanticModel<'db>,
    pub(super) found: Vec<TextRange>,
    // The names that the statements delete.
    pub(super) deleted: HashSet<String>,
}

impl<'m, 'db> Supers<'m, 'db> {
    pub(super) fn new(model: &'m SemanticModel<'db>) -> Self {
        Self {
            model,
            found: Vec::new(),
            deleted: HashSet::new(),
        }
    }
}

impl<'a> Visitor<'a> for Supers<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if !matches!(stmt, Stmt::FunctionDef(_) | Stmt::ClassDef(_)) {
            visitor::walk_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if analysis::is_super(self.model, expr) {
            self.found.push(expr.range());
        }
        if let Expr::Name(name) = expr
            && name.ctx.is_del()
        {
            self.deleted.insert(name.id.to_string());
        }
        if !matches!(
            expr,
            Expr::Lambda(_)
                | Expr::ListComp(_)
                | Expr::SetComp(_)
                | Expr::DictComp(_)
                | Expr::Generator(_)
        ) {
            visitor::walk_expr(self, expr);
        }
    }
}

// Reports the names in a class that Python changes to private ones, so that
// they do not mean what the module binds.
struct PrivateNames<'v, 'a, 't> {
    validator: &'v mut Validator<'a, 't>,
    class: usize,
}

impl<'a> Visitor<'a> for PrivateNames<'_, 'a, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr
            && self.validator.classes.mangled(Some(self.class), &name.id) != name.id.as_str()
            && analysis::module_level(self.validator.model, name)
        {
            let construct = format!("private name `{}` of the module in a class", name.id);
            self.validator
                .unsupported(name.range(), &Unsupported::new(construct, false));
        }
        visitor::walk_expr(self, expr);
    }

    // Python adds the class's name to such a parameter, so a keyword argument
    // has to name it that way, while ty compares the names as written.
    fn visit_parameters(&mut self, parameters: &'a Parameters) {
        for parameter in parameters.args.iter().chain(&parameters.kwonlyargs) {
            let name = parameter.name();
            if self.validator.classes.mangled(Some(self.class), name) != name.as_str() {
                let construct = format!("private parameter `{name}` that is not positional-only");
                self.validator
                    .unsupported(name.range(), &Unsupported::new(construct, false));
            }
        }
        visitor::walk_parameters(self, parameters);
    }
}

// Name an attribute that a built-in exception class defines and the emitter
// does not translate.
pub(super) fn builtin_attribute(name: &str) -> Unsupported {
    Unsupported::new(format!("attribute `{name}` of a built-in exception"), true)
}

// ty knows no type for the `value` of a `StopIteration`.
pub(super) fn unread_value() -> Unsupported {
    let construct = "`value` of a `StopIteration` outside an assignment to a variable with an annotation other than `Final`";
    Unsupported::new(construct, false)
}

// Report whether a method returns a value that the runtime tests or converts.
fn returns_result(dunder: Dunder) -> bool {
    matches!(
        dunder,
        Dunder::Bool
            | Dunder::Len
            | Dunder::Contains
            | Dunder::Index
            | Dunder::Int
            | Dunder::Float
            | Dunder::Format
    )
}

// Report whether every argument of `Generic[...]` is a `TypeVar` or a
// `ParamSpec`.
fn declares_variables(model: &SemanticModel, base: &Expr) -> bool {
    let Expr::Subscript(subscript) = base else {
        return false;
    };
    let variable = |expr: &Expr| {
        InferredType::inferred_type(expr, model)
            .is_some_and(|ty| aliases::is_type_variable(model, ty))
    };
    match subscript.slice.as_ref() {
        Expr::Tuple(tuple) => tuple.iter().all(variable),
        argument => variable(argument),
    }
}

// The type of the object that declares a type variable, which is the same in
// every class that uses it.
fn declaration<'db>(model: &SemanticModel<'db>, variable: BoundTypeVarInstance<'db>) -> Type<'db> {
    Type::KnownInstance(KnownInstanceType::TypeVar(variable.typevar(model.db())))
}

// The declarations of the type variables that an expression names.
struct Variables<'m, 'db>(&'m SemanticModel<'db>, Vec<Type<'db>>);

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

fn held_attribute(name: &str) -> Unsupported {
    let construct = format!("attribute `{name}` of a class that a value holds");
    Unsupported::new(construct, true)
}

#[cfg(test)]
mod tests;
