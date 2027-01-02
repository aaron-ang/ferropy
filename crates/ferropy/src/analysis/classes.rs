//! The classes a program defines: their bases and method resolution order,
//! what their bodies bind, and every place that sets an attribute.

use std::{
    collections::{BTreeSet, HashMap, HashSet, hash_map::Entry},
    iter, mem, ptr, slice,
};

use ruff_db::files::File;
use ruff_python_ast::{
    Alias, Decorator, ExceptHandler, Expr, ExprAttribute, ExprContext, Identifier, Pattern, Stmt,
    StmtClassDef, StmtFunctionDef,
    helpers::{self, ReturnStatementVisitor},
    statement_visitor::{self, StatementVisitor},
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use strum::IntoEnumIterator;
use ty_python_semantic::types::{KnownClass, KnownInstanceType, Type, TypeVarKind};

use crate::analysis::Model;
use crate::hir::dunder::{Dunder, SpecialAttr};
use crate::{
    analysis::{
        self,
        aliases::{self, InferredType},
        dataclasses::{Dataclass, Default, Field},
        enums::{self, Enumeration},
        exceptions::{self, Builtin},
    },
    program::Program,
    rust_type::{self, ClassTable, Declared},
    syntax,
};

/// Report whether `def`, a method in the body of `owner` that can defer, can
/// return `NotImplemented` for an object of the class `concrete`, itself or
/// from the method that `super()` finds.
pub(crate) fn defers(
    program: &Program,
    classes: &Classes,
    concrete: usize,
    owner: usize,
    def: &StmtFunctionDef,
) -> bool {
    let model = &program.modules[classes.entries[owner].module].model;
    let mut returns = ReturnStatementVisitor::default();
    returns.visit_body(&def.body);
    let mut values = returns
        .returns
        .iter()
        .filter_map(|ret| ret.value.as_deref());
    values.any(|value| {
        if analysis::builtin(model, value, "NotImplemented") {
            return true;
        }
        let Some(function) = overridden(model, value) else {
            return false;
        };
        match classes.lookup_after(concrete, owner, &function.attr) {
            Lookup::Function {
                owner,
                def: Some(def),
                ..
            } => defers(program, classes, concrete, owner, def),
            // The methods of `object` and the `__eq__` of a dataclass return
            // `NotImplemented`.
            _ => true,
        }
    })
}

/// The class that `expr` names before any type arguments: `Box` in `Box[int]`.
pub(crate) fn origin<'e>(model: &Model, expr: &'e Expr) -> &'e Expr {
    match expr {
        Expr::Subscript(subscript) if specializes(model, expr) => &subscript.value,
        _ => expr,
    }
}

/// Report whether `expr` gives a class type arguments, as `Box[int]` does. That
/// makes an alias object, while a subscript of a container reads a class.
/// `type[Color]` of a class that nothing inherits from means the class itself.
pub(crate) fn specializes(model: &Model, expr: &Expr) -> bool {
    let is_class = |expr: &Expr| {
        matches!(
            expr.inferred_type(model),
            Some(Type::ClassLiteral(_) | Type::GenericAlias(_))
        )
    };
    matches!(expr, Expr::Subscript(subscript) if is_class(expr) && is_class(&subscript.value)
            && !analysis::builtin(model, &subscript.value, "type"))
}

/// Report whether `expr` is `Generic[...]`, which only declares the type
/// variables of a class that inherits from it.
pub(crate) fn generic_base(model: &Model, expr: &Expr) -> bool {
    expr.is_subscript_expr()
        && matches!(
            InferredType::inferred_type(expr, model),
            Some(Type::KnownInstance(KnownInstanceType::SubscriptedGeneric(
                _
            )))
        )
}

/// The function of a call `super().__eq__(other)` or another method that can
/// defer, such as `super().__add__(other)`.
pub(crate) fn overridden<'a>(model: &Model, expr: &'a Expr) -> Option<&'a ExprAttribute> {
    let function = expr.as_call_expr()?.func.as_attribute_expr()?;
    let defers = function
        .attr
        .as_str()
        .parse::<Dunder>()
        .is_ok_and(Dunder::can_defer);
    (defers && analysis::is_super(model, &function.value)).then_some(function)
}

/// Every class statement in the program that can run.
pub(crate) struct Classes<'a, 'db> {
    pub(crate) entries: Vec<Class<'a, 'db>>,
    // The position of a class by its file and where its name starts.
    index: HashMap<(File, TextSize), usize>,
    // The method resolution order of each class.
    orders: Vec<Option<Vec<Base<'db>>>>,
    // The dataclass fields of each class, as the class that declares each and its
    // position there.
    fields: Vec<Vec<(usize, usize)>>,
    // The built-in exceptions that bases name, and those they inherit from.
    exceptions: HashMap<&'static str, Builtin>,
    // For each attribute name, the classes that bind it or whose instances
    // do, each with the class whose storage they share.
    homes: HashMap<String, HashMap<usize, usize>>,
    // For each `(owner, name)` whose class body binds a descriptor instance,
    // the descriptor's own class.
    descriptors: HashMap<(usize, String), usize>,
    // Methods replaced at runtime via class attribute assignment.
    replaced_methods: HashSet<(usize, String)>,
    // Whether each class inherits from `type` (is a metaclass).
    is_metaclass: Vec<bool>,
    // Each class's resolved program metaclass, if other than `type`.
    metaclasses: Vec<Option<usize>>,
    // Classes whose explicit metaclass conflicts with a base's metaclass.
    metaclass_conflicts: HashSet<usize>,
    // Whether dropping a generator or a coroutine can run code of the program.
    drops_suspended: bool,
}

// The resolution orders found so far, by class.
type Orders<'db> = HashMap<usize, Option<Vec<Base<'db>>>>;

/// One class statement.
pub(crate) struct Class<'a, 'db> {
    pub(crate) module: usize,
    pub(crate) statement: &'a StmtClassDef,
    /// Unique key within the module: the class's name at module level, or
    /// `<enclosing>.<locals>.<name>` for a class defined in a function.
    pub(crate) key: String,
    pub(crate) scope: Scope,
    /// The bases the statement names, in order.
    pub(crate) bases: Vec<Base<'db>>,
    /// The names that the body binds or declares, in source order.
    pub(crate) members: Vec<Member<'a>>,
    /// What the `dataclass` decorator does to the class, if it has one.
    pub(crate) dataclass: Option<Dataclass<'a>>,
    /// The members of the class, if it inherits from `enum.Enum`.
    pub(crate) enumeration: Option<Enumeration<'a, 'db>>,
    /// The code anywhere in the program that sets, declares or deletes an
    /// attribute through a value whose type is this class.
    pub(crate) assignments: Vec<Assignment<'a>>,
    /// The calls of `setattr`, `delattr` and `object.__setattr__` anywhere in
    /// the program that can receive an object whose own class is this one.
    pub(crate) reflections: Vec<Reflection>,
}

/// What a call of `setattr` or `delattr` does to an attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reflection {
    /// The literal name that the call gives, or `None` when it computes one.
    pub(crate) name: Option<String>,
    /// Whether the call deletes the attribute rather than sets it.
    pub(crate) deletes: bool,
    /// Whether the call is one of `object.__setattr__`, which also sets the
    /// attributes of a frozen dataclass.
    pub(crate) direct: bool,
}

pub(crate) use ferropy_hir::query::ClassScope as Scope;

/// A class in another class's bases or resolution order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Base<'db> {
    /// The class at this position in [`Classes::classes`].
    Class(usize),
    /// The built-in exception with this name.
    Exception(&'static str),
    /// Any other class or special form from outside the program.
    External(Type<'db>),
    /// A base ty cannot prove to be one class.
    Unknown,
}

/// A name that a class body binds or declares.
#[derive(Debug)]
pub(crate) struct Member<'a> {
    /// The attribute's name, after private name mangling.
    pub(crate) name: String,
    /// The special method that `name` is, if any.
    pub(crate) dunder: Option<Dunder>,
    pub(crate) range: TextRange,
    pub(crate) kind: MemberKind<'a>,
}

#[derive(Debug)]
pub(crate) enum MemberKind<'a> {
    Function(&'a StmtFunctionDef, Role),
    /// An assignment of the value to one name.
    Value(&'a Expr),
    /// An annotation without a value, which declares an attribute.
    Declaration,
    /// Any other statement that binds or deletes the name, such as an import,
    /// a class or a loop.
    Other,
}

/// A user-defined descriptor bound as a class attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct Descriptor {
    /// The class whose body binds the descriptor.
    pub(crate) owner: usize,
    /// The descriptor's own class.
    pub(crate) class: usize,
    /// Whether the descriptor class defines `__get__`.
    pub(crate) has_get: bool,
    /// Whether the descriptor class defines `__set__`.
    pub(crate) has_set: bool,
    /// Whether the descriptor class defines `__delete__`.
    pub(crate) has_delete: bool,
    /// Whether an instance can store its own value that shadows a non-data
    /// descriptor or a data descriptor without `__get__`.
    pub(crate) instance: bool,
}

impl Descriptor {
    /// Report whether this is a data descriptor (`__set__` or `__delete__`).
    pub(crate) fn is_data(self) -> bool {
        self.has_set || self.has_delete
    }
}

/// What an attribute of a class or its instances names.
pub(crate) enum Lookup<'a> {
    /// A value that only instances hold.
    Instance,
    /// A value that the body of the class at `owner` assigns, and that an
    /// instance can hide with its own when `instance` is set.
    Value { owner: usize, instance: bool },
    /// A user-defined descriptor bound in the body of `owner`.
    Descriptor(Descriptor),
    /// A function in the body of the class at `owner`, or one without a `def`
    /// that `dataclass` adds to the class.
    Function {
        owner: usize,
        def: Option<&'a StmtFunctionDef>,
        role: Role,
    },
    /// A property that the body of the class at `owner` defines.
    Property { owner: usize },
    /// What a built-in exception defines.
    Exception,
    /// Any other binding.
    Other,
}

pub(crate) use ferropy_hir::query::Role;

/// Code that sets, declares or deletes an attribute.
#[derive(Clone, Debug)]
pub(crate) struct Assignment<'a> {
    /// The attribute's name, after private name mangling.
    pub(crate) name: String,
    pub(crate) module: usize,
    pub(crate) target: &'a ExprAttribute,
    /// Whether the code sets it on the class rather than on an instance.
    pub(crate) on_class: bool,
    pub(crate) action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Bind,
    Augment,
    Declare,
    Delete,
}

impl<'a, 'db> Classes<'a, 'db> {
    /// Number the program's classes as [`Classes::classes`] does.
    pub(crate) fn table(program: &Program<'db>) -> ClassTable {
        let found = Classes::collect(program);
        let declared: Vec<_> = found
            .entries
            .iter()
            .enumerate()
            .map(|(index, class)| Declared {
                file: program.modules[class.module].model.file(),
                position: class.statement.name.start(),
                members: enums::member_names(&program.modules[class.module].model, class.statement),
                name: class.statement.name.to_string(),
                bases: found.line(index)[1..].to_vec(),
                exception: !found.exceptions(index).is_empty(),
                metaclass: found.is_metaclass(index),
            })
            .collect();
        ClassTable::new(&declared)
    }

    fn find(program: &'a Program<'db>) -> Self {
        let mut found = Self {
            entries: Vec::new(),
            index: HashMap::new(),
            orders: Vec::new(),
            fields: Vec::new(),
            exceptions: HashMap::new(),
            homes: HashMap::new(),
            descriptors: HashMap::new(),
            replaced_methods: HashSet::new(),
            is_metaclass: Vec::new(),
            metaclasses: Vec::new(),
            metaclass_conflicts: HashSet::new(),
            drops_suspended: analysis::drops_suspended(
                program
                    .modules
                    .iter()
                    .map(|module| &**module.parsed.suite()),
            ) || uses_weakref(program),
        };
        for (module, loaded) in program.modules.iter().enumerate() {
            let mut finder = Finder {
                model: &loaded.model,
                module,
                scope: Scope::Module,
                prefix: Vec::new(),
                found: &mut found,
            };
            finder.visit_body(loaded.parsed.suite());
        }
        found
    }

    pub(crate) fn collect(program: &'a Program<'db>) -> Self {
        let mut found = Self::find(program);
        let mut assigned = Vec::new();
        let mut reflected = Vec::new();
        for (module, loaded) in program.modules.iter().enumerate() {
            let mut resolver = Resolver {
                program,
                model: &loaded.model,
                module,
                enclosing: None,
                action: None,
                found: &mut found,
                assigned: &mut assigned,
                reflected: &mut reflected,
            };
            resolver.visit_body(loaded.parsed.suite());
        }
        let mut known = HashMap::new();
        found.orders = (0..found.entries.len())
            .map(|class| found.linearized(class, &mut known))
            .collect();
        found.resolve_metaclasses(program);
        found.resolve_descriptors(program);
        found.collect_fields();
        for assigned in assigned {
            let model = &program.modules[assigned.assignment.module].model;
            for (class, on_class) in found.assigned(model, assigned.object, assigned.enclosing) {
                found.entries[class].assignments.push(Assignment {
                    on_class,
                    ..assigned.assignment.clone()
                });
            }
        }
        found.resolve_replaced_methods();
        for (module, object, enclosing, reflection) in reflected {
            let model = &program.modules[module].model;
            for (general, _) in found.assigned(model, object, enclosing) {
                for class in 0..found.entries.len() {
                    if found.line(class).contains(&general)
                        && !found.entries[class].reflections.contains(&reflection)
                    {
                        found.entries[class].reflections.push(reflection.clone());
                    }
                }
            }
        }
        found.share_storage();
        found
    }

    fn resolve_metaclasses(&mut self, program: &'a Program<'db>) {
        let direct_type: HashSet<usize> = (0..self.entries.len())
            .filter(|&class| {
                let entry = &self.entries[class];
                let model = &program.modules[entry.module].model;
                entry
                    .statement
                    .bases()
                    .iter()
                    .any(|base| analysis::builtin(model, base, "type"))
            })
            .collect();
        self.is_metaclass = (0..self.entries.len())
            .map(|class| {
                self.line(class)
                    .iter()
                    .any(|base| direct_type.contains(base))
            })
            .collect();
        self.metaclasses = vec![None; self.entries.len()];
        let mut by_depth: Vec<usize> = (0..self.entries.len()).collect();
        by_depth.sort_by_key(|&class| self.line(class).len());
        for class in by_depth {
            let entry = &self.entries[class];
            let model = &program.modules[entry.module].model;
            let mut winner: Option<usize> = None;
            if let Some(keyword) = entry
                .statement
                .keywords()
                .iter()
                .find(|kw| kw.arg.as_deref() == Some("metaclass"))
                && !analysis::builtin(model, &keyword.value, "type")
                && let Some(ty) = keyword.value.inferred_type(model)
                && let Some((meta, true)) = self.exact(model, ty, None)
                && self.is_metaclass(meta)
            {
                winner = Some(meta);
            }
            for &base in self.line(class).iter().skip(1) {
                let Some(base_meta) = self.metaclasses[base] else {
                    continue;
                };
                match winner {
                    None => winner = Some(base_meta),
                    Some(current) if self.line(current).contains(&base_meta) => {}
                    Some(current) if self.line(base_meta).contains(&current) => {
                        winner = Some(base_meta);
                    }
                    Some(_) => {
                        self.metaclass_conflicts.insert(class);
                    }
                }
            }
            self.metaclasses[class] = winner;
        }
    }

    fn resolve_descriptors(&mut self, program: &'a Program<'db>) {
        for owner in 0..self.entries.len() {
            let module = self.entries[owner].module;
            let model = &program.modules[module].model;
            let values: Vec<_> = self.entries[owner]
                .members
                .iter()
                .filter_map(|member| match member.kind {
                    MemberKind::Value(expr) => Some((member.name.clone(), expr)),
                    _ => None,
                })
                .collect();
            for (name, expr) in values {
                if let Some(ty) = expr.inferred_type(model)
                    && let Some((desc_class, false)) = self.exact(model, ty, Some(owner))
                    && self.is_descriptor(desc_class)
                {
                    self.descriptors.insert((owner, name), desc_class);
                }
            }
        }
    }

    fn resolve_replaced_methods(&mut self) {
        for class in 0..self.entries.len() {
            let class_writes: Vec<String> = self.entries[class]
                .assignments
                .iter()
                .filter(|assignment| assignment.on_class)
                .map(|assignment| assignment.name.clone())
                .collect();
            for name in class_writes {
                if !syntax::special_name(&name)
                    && let Lookup::Function {
                        owner,
                        role: Role::Method | Role::Decorated,
                        ..
                    } = self.lookup(class, &name)
                    && owner == class
                {
                    self.replaced_methods.insert((owner, name));
                }
            }
        }
    }

    // A class stores an attribute as its bases do, so that code reads it the
    // same way from an object of any subclass.
    fn share_storage(&mut self) {
        let names: Vec<HashSet<String>> = self
            .entries
            .iter()
            .map(|class| {
                let bound = class.members.iter().map(|member| &member.name);
                let assigned = class.assignments.iter().map(|assignment| &assignment.name);
                bound.chain(assigned).cloned().collect()
            })
            .collect();
        for class in 0..self.entries.len() {
            let line = self.line(class);
            for &owner in &line {
                for name in &names[owner] {
                    let homes = self.homes.entry(name.clone()).or_default();
                    let known: Vec<_> = line
                        .iter()
                        .filter_map(|other| homes.get(other).copied())
                        .collect();
                    let home = known.iter().copied().min().unwrap_or(owner);
                    homes.insert(owner, home);
                    for other in homes.values_mut().filter(|other| known.contains(other)) {
                        *other = home;
                    }
                }
            }
        }
    }

    /// The class at `class` and the classes of the program that it inherits
    /// from, in method resolution order when that is known.
    pub(crate) fn line(&self, class: usize) -> Vec<usize> {
        let Some(order) = self.resolution_order(class) else {
            return vec![class];
        };
        order
            .iter()
            .filter_map(|base| match base {
                Base::Class(class) => Some(*class),
                _ => None,
            })
            .collect()
    }

    /// The built-in exceptions that `class` inherits from, in method
    /// resolution order.
    pub(crate) fn exceptions(&self, class: usize) -> Vec<&'static str> {
        let order = self.resolution_order(class).unwrap_or_default().iter();
        order
            .filter_map(|base| match *base {
                Base::Exception(name) => Some(name),
                _ => None,
            })
            .collect()
    }

    /// Report whether `class` inherits from `BaseExceptionGroup` or
    /// `ExceptionGroup`.
    pub(crate) fn is_group(&self, class: usize) -> bool {
        self.exceptions(class)
            .iter()
            .any(|&name| exceptions::is_group(name))
    }

    /// Report whether `class` inherits from `ExceptionGroup`.
    pub(crate) fn is_exception_group(&self, class: usize) -> bool {
        self.exceptions(class).contains(&"ExceptionGroup")
    }

    /// Report whether a built-in exception that `class` inherits from defines
    /// `name`.
    pub(crate) fn inherits_builtin(&self, class: usize, name: &str) -> bool {
        let mut builtins = self.exceptions(class).into_iter();
        builtins.any(|builtin| self.exceptions[builtin].defines(name))
    }

    /// The class whose storage holds the attribute `name` of the instances
    /// of `class`.
    pub(crate) fn home(&self, class: usize, name: &str) -> usize {
        let line = self.line(class);
        let homes = self.homes.get(name);
        line.iter()
            .find_map(|owner| homes?.get(owner).copied())
            .unwrap_or(line[line.len() - 1])
    }

    /// The classes that share the storage of the attribute `name` of `class`.
    pub(crate) fn sharing(&self, class: usize, name: &str) -> impl Iterator<Item = usize> + '_ {
        let home = self.home(class, name);
        let homes = self.homes.get(name).into_iter().flatten();
        homes.filter_map(move |(&owner, &other)| (other == home).then_some(owner))
    }

    /// The order in which attribute lookup visits `class` and its bases,
    /// without the `object` that ends every order or the `Generic` that a
    /// type parameter list adds.
    ///
    /// Returns `None` when a base is unknown or no order is consistent, which
    /// ty reports, and when more than one base comes from outside the
    /// program: how those relate at run time is not known, because typeshed
    /// gives builtin classes bases that they lack.
    pub(crate) fn resolution_order(&self, class: usize) -> Option<&[Base<'db>]> {
        self.orders[class].as_deref()
    }

    fn linearized(&self, class: usize, known: &mut Orders<'db>) -> Option<Vec<Base<'db>>> {
        let order = self.linearize(class, known)?;
        let external = order
            .iter()
            .filter(|base| matches!(base, Base::External(_)))
            .count();
        (external <= 1).then_some(order)
    }

    // The C3 linearization that `type` computes, which `known` keeps.
    fn linearize(&self, class: usize, known: &mut Orders<'db>) -> Option<Vec<Base<'db>>> {
        if let Some(order) = known.get(&class) {
            return order.clone();
        }
        // Modules that import each other can name each other's classes. A class that
        // inherits from itself has no order.
        known.insert(class, None);
        let order = self.merged(class, known);
        known.insert(class, order.clone());
        order
    }

    fn merged(&self, class: usize, known: &mut Orders<'db>) -> Option<Vec<Base<'db>>> {
        let bases = &self.entries[class].bases;
        let mut orders = Vec::new();
        for &base in bases {
            orders.push(match base {
                Base::Class(base) => self.linearize(base, known)?,
                Base::Exception(name) => {
                    iter::successors(Some(name), |name| self.exceptions[name].base)
                        .map(Base::Exception)
                        .collect()
                }
                Base::External(_) => vec![base],
                Base::Unknown => return None,
            });
        }
        orders.push(bases.clone());
        let mut merged = vec![Base::Class(class)];
        loop {
            orders.retain(|order| !order.is_empty());
            if orders.is_empty() {
                return Some(merged);
            }
            let next = orders
                .iter()
                .map(|order| order[0])
                .find(|head| !orders.iter().any(|order| order[1..].contains(head)))?;
            for order in &mut orders {
                if order[0] == next {
                    order.remove(0);
                }
            }
            merged.push(next);
        }
    }

    /// The first class in the resolution order of `class` whose body binds
    /// `name`, with those bindings and any deletions in source order. A
    /// declaration binds nothing.
    ///
    /// A method that `dataclass` adds has no bindings. Returns `None` when no
    /// such class exists, and when the order is unknown or a base from outside
    /// the program that may bind the name comes before it.
    pub(crate) fn member(&self, class: usize, name: &str) -> Option<(usize, Vec<&Member<'a>>)> {
        self.member_of(self.resolution_order(class)?, name)
    }

    fn member_of(&self, order: &[Base<'db>], name: &str) -> Option<(usize, Vec<&Member<'a>>)> {
        for &base in order {
            let owner = match base {
                Base::Class(owner) => owner,
                Base::Exception(builtin) if !self.exceptions[builtin].defines(name) => continue,
                _ => return None,
            };
            let bindings: Vec<_> = self.entries[owner]
                .members
                .iter()
                .filter(|member| {
                    member.name == name && !matches!(member.kind, MemberKind::Declaration)
                })
                .collect();
            if !bindings.is_empty() || self.generates(owner, name) {
                return Some((owner, bindings));
            }
        }
        None
    }

    /// Report whether `dataclass` or `Enum` adds the method `name` to `class`.
    pub(crate) fn generates(&self, class: usize, name: &str) -> bool {
        let class = &self.entries[class];
        let dataclass = class.dataclass.as_ref();
        let enumeration = class.enumeration.as_ref();
        dataclass.is_some_and(|dataclass| dataclass.generates(name))
            || enumeration.is_some_and(|enumeration| enumeration.generates(name))
    }

    /// Find what `name` names on `class` and its instances.
    pub(crate) fn lookup(&self, class: usize, name: &str) -> Lookup<'a> {
        self.resolve(class, name, self.resolution_order(class))
    }

    /// Find what `super().name` names in the body of `defining` for an
    /// instance of `class`.
    pub(crate) fn lookup_after(&self, class: usize, defining: usize, name: &str) -> Lookup<'a> {
        let order = self.resolution_order(class).and_then(|order| {
            let mut order = order.iter();
            order.find(|&&base| base == Base::Class(defining))?;
            Some(order.as_slice())
        });
        self.resolve(class, name, order)
    }

    fn resolve(&self, class: usize, name: &str, order: Option<&[Base<'db>]>) -> Lookup<'a> {
        let order = order.unwrap_or_default();
        let Some((owner, members)) = self.member_of(order, name) else {
            let builtin = order.iter().find_map(|base| match *base {
                Base::Exception(builtin) if self.exceptions[builtin].defines(name) => Some(builtin),
                _ => None,
            });
            return if builtin.is_some() {
                Lookup::Exception
            } else {
                Lookup::Instance
            };
        };
        let accessor = |member: &&Member| {
            matches!(
                member.kind,
                MemberKind::Function(_, Role::Getter | Role::Setter | Role::Deleter)
            )
        };
        match members.as_slice() {
            [] => Lookup::Function {
                owner,
                def: None,
                role: Role::Method,
            },
            members if members.iter().all(accessor) => Lookup::Property { owner },
            [
                Member {
                    kind: MemberKind::Function(def, role),
                    ..
                },
            ] => Lookup::Function {
                owner,
                def: Some(def),
                role: *role,
            },
            [
                Member {
                    kind: MemberKind::Value(_),
                    ..
                },
            ] => {
                if let Some(&desc_class) = self.descriptors.get(&(owner, name.to_owned())) {
                    let has_get = self.defined(desc_class, Dunder::Get).is_some();
                    let has_set = self.defined(desc_class, Dunder::Set).is_some();
                    let has_delete = self.defined(desc_class, Dunder::Delete).is_some();
                    let is_data = has_set || has_delete;
                    let instance = (!is_data || !has_get) && self.stored_on_instances(class, name);
                    Lookup::Descriptor(Descriptor {
                        owner,
                        class: desc_class,
                        has_get,
                        has_set,
                        has_delete,
                        instance,
                    })
                } else {
                    Lookup::Value {
                        owner,
                        instance: self.stored_on_instances(class, name),
                    }
                }
            }
            _ => Lookup::Other,
        }
    }

    /// Report whether a call of `setattr`, or of `delattr` when `deletes` is
    /// set, can receive the name `name` and an object of any class that shares
    /// the storage of that attribute of `class`, also one that only inherits it.
    pub(crate) fn reflects(&self, class: usize, name: &str, deletes: bool) -> bool {
        let home = self.home(class, name);
        self.entries.iter().enumerate().any(|(other, entry)| {
            entry.reflections.iter().any(|reflection| {
                reflection.deletes == deletes
                    && reflection.name.as_deref().is_none_or(|given| given == name)
            }) && self.home(other, name) == home
        })
    }

    /// The names of the attributes that the program gives the instances of
    /// `class`, in order.
    pub(crate) fn names(&self, class: usize) -> BTreeSet<String> {
        let line = self.line(class);
        let entries = line.into_iter().map(|class| &self.entries[class]);
        let names = entries.flat_map(Self::declared);
        names.map(str::to_owned).collect()
    }

    /// Report whether the program declares or assigns the attribute `name` of
    /// the instances of `class`, other than with `setattr`.
    pub(crate) fn declares(&self, class: usize, name: &str) -> bool {
        let mut line = self.line(class).into_iter();
        line.any(|class| Self::declared(&self.entries[class]).any(|declared| declared == name))
    }

    fn declared<'c>(class: &'c Class<'a, 'db>) -> impl Iterator<Item = &'c str> {
        let bound = class.members.iter().map(|member| member.name.as_str());
        let assigned = class.assignments.iter();
        let given = class.enumeration.iter().flat_map(|_| enums::ATTRIBUTES);
        bound
            .chain(assigned.map(|assignment| assignment.name.as_str()))
            .chain(given)
    }

    /// The names in the `__slots__` of `class` and its bases that the program
    /// does not declare elsewhere.
    pub(crate) fn undeclared_slots(&self, class: usize) -> BTreeSet<String> {
        let line = self.line(class).into_iter();
        line.filter_map(|class| self.slots(class))
            .flatten()
            .filter(|name| !self.declares(class, name))
            .collect()
    }

    /// Report whether objects of `class` itself need room for attributes that
    /// the program does not declare, which only `setattr` gives them.
    pub(crate) fn holds_undeclared(&self, class: usize) -> bool {
        self.entries[class].reflections.iter().any(|reflection| {
            !reflection.deletes
                && reflection.name.as_ref().map_or_else(
                    || {
                        self.has_slot(class, SpecialAttr::Dict.as_str())
                            || !self.undeclared_slots(class).is_empty()
                    },
                    |name| !self.declares(class, name) && self.has_slot(class, name),
                )
        })
    }

    /// Report whether attribute lookup on `class` visits `first` no later than
    /// `second`.
    pub(crate) fn precedes(&self, class: usize, first: usize, second: usize) -> bool {
        let line = self.line(class);
        let position = |class| line.iter().position(|&other| other == class);
        position(first) <= position(second)
    }

    /// The fields that the objects of the dataclass `class` hold, in order.
    pub(crate) fn fields(&self, class: usize) -> Vec<&Field<'a>> {
        let mut fields = self.described_fields(class);
        fields.retain(|field| !field.init_only);
        fields
    }

    /// The fields of `class`, also those that only `__init__` takes: those that its
    /// base classes give it and then its own. A field that a body declares again
    /// keeps its first position. A class without a decorator has the fields of the
    /// first dataclass it inherits from.
    pub(crate) fn described_fields(&self, class: usize) -> Vec<&Field<'a>> {
        let fields = self.fields[class].iter();
        fields
            .filter_map(|&(owner, position)| {
                let dataclass = self.entries[owner].dataclass.as_ref()?;
                Some(&dataclass.own[position])
            })
            .collect()
    }

    // Find the fields of every class, from the resolution orders.
    fn collect_fields(&mut self) {
        self.fields = vec![Vec::new(); self.entries.len()];
        // The order of a class is longer than those of its bases.
        let mut classes: Vec<_> = (0..self.entries.len()).collect();
        classes.sort_by_cached_key(|&class| self.line(class).len());
        for class in classes {
            self.fields[class] = if let Some(dataclass) = &self.entries[class].dataclass {
                let name = |(owner, position): (usize, usize)| {
                    let owner = self.entries[owner].dataclass.as_ref();
                    owner.map(|owner| &owner.own[position].name)
                };
                let line = self.line(class);
                let inherited = line[1..].iter().rev().flat_map(|&base| &self.fields[base]);
                let own = (0..dataclass.own.len()).map(|position| (class, position));
                let mut fields: Vec<(usize, usize)> = Vec::new();
                let mut places = HashMap::new();
                for field in inherited.copied().chain(own) {
                    match places.entry(name(field)) {
                        Entry::Occupied(place) => fields[*place.get()] = field,
                        Entry::Vacant(place) => {
                            place.insert(fields.len());
                            fields.push(field);
                        }
                    }
                }
                fields
            } else {
                let base = self.dataclass_base(class);
                base.map_or_else(Vec::new, |base| self.fields[base].clone())
            };
        }
    }

    /// The first dataclass that `class` inherits from.
    pub(crate) fn dataclass_base(&self, class: usize) -> Option<usize> {
        let mut bases = self.line(class).into_iter().skip(1);
        bases.find(|&base| self.entries[base].dataclass.is_some())
    }

    /// The fields of `class` that its `__init__` takes, in the order of the
    /// parameters.
    pub(crate) fn field_parameters(&self, class: usize) -> Vec<&Field<'a>> {
        let mut fields = self.described_fields(class);
        fields.retain(|field| field.init);
        fields.sort_by_key(|field| field.keyword_only);
        fields
    }

    /// The field `name` of the dataclass `class`, if its generated `__init__`
    /// sets it.
    pub(crate) fn initialized_field(&self, class: usize, name: &str) -> Option<&Field<'a>> {
        if !self.generates(class, "__init__") {
            return None;
        }
        let mut fields = self.fields(class).into_iter();
        let field = fields.find(|field| field.name == name)?;
        (field.init || matches!(field.default, Default::Factory(_))).then_some(field)
    }

    // Report whether code assigns the attribute `name` of an instance of `class`.
    fn stored_on_instances(&self, class: usize, name: &str) -> bool {
        self.reflects(class, name, false)
            || self.sharing(class, name).any(|other| {
                self.initialized_field(other, name).is_some()
                    || self.entries[other].assignments.iter().any(|assignment| {
                        assignment.name == name
                            && !assignment.on_class
                            && matches!(assignment.action, Action::Bind | Action::Augment)
                    })
            })
    }

    /// Report whether `dict` reads an object of `class` as a mapping, which it
    /// does for one with a `keys` method, rather than as an iterable of pairs.
    /// `None` answers for a `keys` that is anything but a method.
    pub(crate) fn mapping(&self, class: usize) -> Option<bool> {
        match self.lookup(class, "keys") {
            Lookup::Function {
                role: Role::Method, ..
            } => Some(true),
            Lookup::Instance if !self.stored_on_instances(class, "keys") => Some(false),
            _ => None,
        }
    }

    /// The names of the slots of `class`: those that its literal `__slots__`
    /// lists, or its fields when `dataclass` adds them. `None` when it has no
    /// slots or not literal ones.
    pub(crate) fn slots(&self, class: usize) -> Option<Vec<String>> {
        if let Some(dataclass) = &self.entries[class].dataclass
            && dataclass.slots
        {
            let fields = dataclass.own.iter().filter(|field| !field.init_only);
            return Some(fields.map(|field| field.name.clone()).collect());
        }
        let value = self.entries[class]
            .members
            .iter()
            .find_map(|member| match member.kind {
                MemberKind::Value(value) if member.name == SpecialAttr::Slots.as_str() => {
                    Some(value)
                }
                _ => None,
            })?;
        let names = match value {
            Expr::Tuple(tuple) => tuple.elts.as_slice(),
            Expr::List(list) => list.elts.as_slice(),
            _ => slice::from_ref(value),
        };
        names
            .iter()
            .map(|name| match name {
                Expr::StringLiteral(name) => Some(self.mangled(Some(class), name.value.to_str())),
                _ => None,
            })
            .collect()
    }

    /// The field `name` of `class`, if `dataclass` makes a slot for it.
    pub(crate) fn slot_field(&self, class: usize, name: &str) -> Option<&Field<'a>> {
        let mut fields = self.fields(class).into_iter();
        let field = fields.find(|field| field.name == name)?;
        let dataclass = self.entries[field.owner].dataclass.as_ref()?;
        dataclass.slots.then_some(field)
    }

    /// Report whether instances of `class` can hold an attribute `name`.
    pub(crate) fn has_slot(&self, class: usize, name: &str) -> bool {
        self.line(class).into_iter().any(|class| {
            self.slots(class).is_none_or(|slots| {
                slots
                    .iter()
                    .any(|slot| slot == name || slot == SpecialAttr::Dict.as_str())
            })
        })
    }

    /// Report whether instances of `class` support weak references. A class
    /// without `__slots__` (or inheriting from one) or with `"__weakref__"` in
    /// its `__slots__` is weakrefable.
    pub(crate) fn weakrefable(&self, class: usize) -> bool {
        self.line(class).into_iter().any(|class| {
            self.slots(class).is_none_or(|slots| {
                slots
                    .iter()
                    .any(|slot| slot == SpecialAttr::WeakRef.as_str())
            })
        })
    }

    /// Report whether dropping a value can run the program's code: a `__del__`
    /// or what a generator or a coroutine still has to run.
    pub(crate) fn finalizes(&self) -> bool {
        self.drops_suspended || (0..self.entries.len()).any(|class| self.finalizer(class).is_some())
    }

    /// Report whether any class defines how its objects convert to text, so
    /// that formatting a value can run the program's code.
    pub(crate) fn formats(&self) -> bool {
        (0..self.entries.len()).any(|class| {
            Dunder::iter()
                .any(|name| name.converts_to_text() && self.method_owner(class, name).is_some())
        })
    }

    /// Report whether any class defines `__eq__` or `__hash__`, so that
    /// comparing or hashing a value can run the program's code.
    pub(crate) fn compares(&self) -> bool {
        (0..self.entries.len()).any(|class| {
            [Dunder::Eq, Dunder::Hash]
                .into_iter()
                .any(|name| self.method_owner(class, name).is_some())
        })
    }

    /// Report whether any class defines `__set_name__`, so that binding a value
    /// in a class body can run the program's code.
    pub(crate) fn names_values(&self) -> bool {
        (0..self.entries.len()).any(|class| self.defined(class, Dunder::SetName).is_some())
    }

    pub(crate) fn exception_members(&self) -> HashMap<&'static str, HashSet<String>> {
        self.exceptions
            .iter()
            .map(|(&name, builtin)| (name, builtin.members().clone()))
            .collect()
    }

    /// Report whether `class` is a descriptor class (defines `__get__`,
    /// `__set__`, or `__delete__`).
    pub(crate) fn is_descriptor(&self, class: usize) -> bool {
        self.defined(class, Dunder::Get).is_some()
            || self.defined(class, Dunder::Set).is_some()
            || self.defined(class, Dunder::Delete).is_some()
    }

    /// Report whether the method `name` of `owner` is replaced at runtime via
    /// class attribute assignment.
    pub(crate) fn is_replaced_method(&self, owner: usize, name: &str) -> bool {
        self.replaced_methods.contains(&(owner, name.to_owned()))
    }

    /// Report whether the method `name` of `owner` is stored in a class-level
    /// `Global<rt::Function>` slot (either decorated or replaced at runtime).
    pub(crate) fn is_dynamic_method(&self, owner: usize, role: Role, name: &str) -> bool {
        role == Role::Decorated || self.is_replaced_method(owner, name)
    }

    /// Report whether `class` inherits from `type` (is a metaclass).
    pub(crate) fn is_metaclass(&self, class: usize) -> bool {
        self.is_metaclass.get(class).copied().unwrap_or(false)
    }

    pub(crate) fn homes_table(&self) -> &HashMap<String, HashMap<usize, usize>> {
        &self.homes
    }

    pub(crate) fn replaced_methods_set(&self) -> &HashSet<(usize, String)> {
        &self.replaced_methods
    }

    pub(crate) fn descriptors_table(&self) -> &HashMap<(usize, String), usize> {
        &self.descriptors
    }

    pub(crate) fn drops_suspended_flag(&self) -> bool {
        self.drops_suspended
    }

    /// The resolved program metaclass of `class`, or `None` when its metaclass
    /// is `type`.
    pub(crate) fn metaclass(&self, class: usize) -> Option<usize> {
        self.metaclasses.get(class).copied().flatten()
    }

    /// Report whether `class` has a metaclass conflict with its bases.
    pub(crate) fn metaclass_conflict(&self, class: usize) -> bool {
        self.metaclass_conflicts.contains(&class)
    }

    /// Look up `name` on `class`'s metaclass (when `class` itself does not
    /// define it). Returns `Some((meta, lookup))` if found on the metaclass.
    pub(crate) fn lookup_metaclass(&self, class: usize, name: &str) -> Option<(usize, Lookup<'a>)> {
        let meta = self.metaclass(class)?;
        let lookup = self.lookup(meta, name);
        (!matches!(lookup, Lookup::Instance)).then_some((meta, lookup))
    }

    /// Report whether objects of the class at `class` have no hash, since the
    /// first class with an `__eq__` in its method resolution order comes
    /// before any `__hash__`.
    pub(crate) fn unhashable(&self, class: usize) -> bool {
        let binds = |class: usize, name: Dunder| {
            let mut members = self.entries[class].members.iter();
            members.any(|member| member.dunder == Some(name)) || self.generates(class, name.into())
        };
        self.line(class)
            .into_iter()
            .find(|&class| binds(class, Dunder::Eq) || binds(class, Dunder::Hash))
            .is_some_and(|class| !binds(class, Dunder::Hash))
    }

    /// The `__del__` method of the class at `class`, with the class whose
    /// body defines it.
    pub(crate) fn finalizer(&self, class: usize) -> Option<(usize, &'a StmtFunctionDef)> {
        self.defined(class, Dunder::Del)
    }

    /// The class that supplies the method `name` of the class at `class`: one
    /// whose body defines it, or a dataclass that generates it.
    pub(crate) fn method_owner(&self, class: usize, name: Dunder) -> Option<usize> {
        self.method(class, name).map(|(owner, _)| owner)
    }

    /// The method `name` of the class at `class`, with the class that supplies
    /// it. It has no `def` when `dataclass` adds it.
    pub(crate) fn method(
        &self,
        class: usize,
        name: Dunder,
    ) -> Option<(usize, Option<&'a StmtFunctionDef>)> {
        match self.lookup(class, name.into()) {
            Lookup::Function {
                owner,
                def,
                role: Role::Method,
            } => Some((owner, def)),
            _ => None,
        }
    }

    /// The method `name` of the class at `class`, with the class whose body
    /// defines it.
    pub(crate) fn defined(
        &self,
        class: usize,
        name: Dunder,
    ) -> Option<(usize, &'a StmtFunctionDef)> {
        let (owner, def) = self.method(class, name)?;
        Some((owner, def?))
    }

    /// The type that the `__getitem__` of an object of type `ty` declares, with
    /// whether the declaration names a type variable, which `ty` replaces.
    pub(crate) fn item_type(
        &self,
        program: &Program<'db>,
        model: &Model<'db>,
        ty: Type<'db>,
        enclosing: Option<usize>,
    ) -> Option<(Type<'db>, bool)> {
        let (class, _) = self.exact(model, ty, enclosing)?;
        let (owner, def) = self.defined(class, Dunder::GetItem)?;
        let model = &program.modules[self.entries[owner].module].model;
        let annotation = def.returns.as_deref()?;
        let declared = annotation.inferred_type(model)?;
        Some((declared, names_type_variable(model, annotation)))
    }

    /// The classes among the parts of `ty` that the program defines, each
    /// with whether the value is the class itself rather than an instance.
    /// `Self` is the class `enclosing` whose body holds the code.
    pub(crate) fn of_type(
        &self,
        model: &Model<'db>,
        ty: Type<'db>,
        enclosing: Option<usize>,
    ) -> Vec<(usize, bool)> {
        let db = model.db();
        let ty = aliases::expand(db, ty);
        match ty {
            Type::Union(union) => union
                .elements(db)
                .iter()
                .flat_map(|&item| self.of_type(model, item, enclosing))
                .collect(),
            Type::Intersection(intersection) => intersection
                .iter_positive(db)
                .flat_map(|item| self.of_type(model, item, enclosing))
                .collect(),
            // `Self`, which ty gives an unannotated `self`.
            Type::TypeVar(variable)
                if matches!(
                    variable.typevar(db).kind(db),
                    TypeVarKind::TypingSelf { .. }
                ) =>
            {
                enclosing.map(|class| (class, false)).into_iter().collect()
            }
            Type::EnumComplement(complement) => complement
                .remaining_literal_types(db, &model.program_environment())
                .first()
                .map_or_else(Vec::new, |&member| self.of_type(model, member, enclosing)),
            // `type[Self]`, which ty gives an unannotated `cls` and exposes
            // only as text.
            Type::SubclassOf(_)
                if ty
                    .display(db, &model.program_environment())
                    .to_string()
                    .starts_with("type[Self@") =>
            {
                enclosing.map(|class| (class, true)).into_iter().collect()
            }
            _ => {
                let on_class = matches!(
                    ty,
                    Type::ClassLiteral(_) | Type::GenericAlias(_) | Type::SubclassOf(_)
                );
                let class = ty
                    .definition(db, &model.program_environment())
                    .and_then(|definition| definition.focus_range(db))
                    .and_then(|name| self.index.get(&(name.file(), name.range().start())));
                class.map(|&class| (class, on_class)).into_iter().collect()
            }
        }
    }

    /// The most derived class of the program that `ty` is an instance of, or
    /// that is `ty` itself when the returned flag is set.
    pub(crate) fn exact(
        &self,
        model: &Model<'db>,
        ty: Type<'db>,
        enclosing: Option<usize>,
    ) -> Option<(usize, bool)> {
        let ty = aliases::expand(model.db(), ty);
        if let Type::Union(union) = ty {
            let found = union.elements(model.db()).iter();
            let found = found.map(|&item| self.exact(model, item, enclosing));
            let found: Vec<_> = found.collect::<Option<_>>()?;
            // ty keeps `Self` next to a subclass, whose objects are instances of
            // the class too.
            return found.iter().copied().find(|&general| {
                found.iter().all(|&(class, on_class)| {
                    (class, on_class) == general
                        || (on_class, general.1) == (false, false)
                            && self.line(class).contains(&general.0)
                })
            });
        }
        let most = |found: &[(usize, bool)]| {
            found.iter().copied().find(|&(class, _)| {
                let line = self.line(class);
                found.iter().all(|(other, _)| line.contains(other))
            })
        };
        // A test for a class that `Self` does not inherit from fails.
        most(&self.of_type(model, ty, enclosing)).or_else(|| most(&self.of_type(model, ty, None)))
    }

    /// The classes of the program that a value of type `ty`, which is a class,
    /// can be, starting with one that ty checks its uses against. `None` when
    /// it can be anything else.
    pub(crate) fn held(
        &self,
        table: &ClassTable,
        model: &Model<'db>,
        ty: Type<'db>,
        enclosing: Option<usize>,
    ) -> Option<Vec<usize>> {
        let ty = aliases::expand(model.db(), ty);
        if let Type::Union(union) = ty {
            let mut found = Vec::new();
            for &item in union.elements(model.db()) {
                for class in self.held(table, model, item, enclosing)? {
                    if !found.contains(&class) {
                        found.push(class);
                    }
                }
            }
            return Some(found);
        }
        let (class, true) = self.exact(model, ty, enclosing)? else {
            return None;
        };
        if matches!(ty, Type::ClassLiteral(_) | Type::GenericAlias(_)) {
            return Some(vec![class]);
        }
        let subclasses = table.family(class).filter(|&other| other != class);
        Some(iter::once(class).chain(subclasses).collect())
    }

    // The classes whose attribute an assignment to an attribute of `ty` binds,
    // each with whether it binds it on the class itself.
    fn assigned(
        &self,
        model: &Model<'db>,
        ty: Type<'db>,
        enclosing: Option<usize>,
    ) -> Vec<(usize, bool)> {
        if let Type::Union(union) = ty {
            return union
                .elements(model.db())
                .iter()
                .flat_map(|&item| self.assigned(model, item, enclosing))
                .collect();
        }
        match self.exact(model, ty, enclosing) {
            Some(class) => vec![class],
            None => self.of_type(model, ty, enclosing),
        }
    }

    /// The class that the statement `class` in the module `model` defines.
    pub(crate) fn defined_by(&self, model: &Model, class: &StmtClassDef) -> usize {
        self.position(model.file(), class)
    }

    /// The attribute name and role of a function in the body of `class`.
    pub(crate) fn role_of(&self, class: usize, def: &StmtFunctionDef) -> (String, Role) {
        self.entries[class]
            .members
            .iter()
            .find_map(|member| match member.kind {
                MemberKind::Function(found, role) if ptr::eq(found, def) => {
                    Some((member.name.clone(), role))
                }
                _ => None,
            })
            .unwrap_or_else(|| (def.name.to_string(), Role::Decorated))
    }

    /// The attribute that code in the body of the class `enclosing` means by
    /// `name`.
    pub(crate) fn mangled(&self, enclosing: Option<usize>, name: &str) -> String {
        match enclosing {
            Some(class) => mangle(&self.entries[class].statement.name, name),
            None => name.to_owned(),
        }
    }

    fn position(&self, file: File, class: &StmtClassDef) -> usize {
        self.index[&(file, class.name.start())]
    }
}

// Report whether `annotation` names a type variable, also inside quotes.
pub(crate) fn names_type_variable(model: &Model, annotation: &Expr) -> bool {
    helpers::any_over_expr(annotation, |part| {
        if let Expr::StringLiteral(string) = part {
            return model
                .enter_string_annotation(string)
                .is_some_and(|(quoted, model)| names_type_variable(&model, quoted.expr()));
        }
        InferredType::inferred_type(part, model).is_some_and(|ty| {
            matches!(
                ty,
                Type::TypeVar(_) | Type::KnownInstance(KnownInstanceType::TypeVar(_))
            )
        })
    })
}

// Collect the class statements, before any name resolves to one.
struct Finder<'f, 'a, 'db> {
    model: &'f Model<'db>,
    module: usize,
    scope: Scope,
    prefix: Vec<&'a str>,
    found: &'f mut Classes<'a, 'db>,
}

impl<'a> Visitor<'a> for Finder<'_, 'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if analysis::unreachable(self.model, stmt.range()) {
            return;
        }
        let scope = self.scope;
        let mut pushed = false;
        match stmt {
            Stmt::ClassDef(class) => {
                let position = self.found.entries.len();
                let key = if self.prefix.is_empty() {
                    class.name.to_string()
                } else {
                    format!("{}.<locals>.{}", self.prefix.join(".<locals>."), class.name)
                };
                self.found
                    .index
                    .insert((self.model.file(), class.name.start()), position);
                self.found.entries.push(Class {
                    module: self.module,
                    statement: class,
                    key,
                    scope,
                    bases: Vec::new(),
                    members: Vec::new(),
                    dataclass: None,
                    enumeration: None,
                    assignments: Vec::new(),
                    reflections: Vec::new(),
                });
                self.scope = Scope::Class;
            }
            Stmt::FunctionDef(def) => {
                self.prefix.push(def.name.as_str());
                pushed = true;
                self.scope = Scope::Function;
            }
            _ if matches!(scope, Scope::Module | Scope::Function) => self.scope = Scope::Block,
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        if pushed {
            self.prefix.pop();
        }
        self.scope = scope;
    }

    // An expression holds no statements.
    fn visit_expr(&mut self, _: &'a Expr) {}
}

// An assignment to an attribute of `object`, in the body of `enclosing`. The
// class it belongs to depends on how the classes of the program inherit.
struct Assigned<'a, 'db> {
    object: Type<'db>,
    enclosing: Option<usize>,
    assignment: Assignment<'a>,
}

struct Resolver<'f, 'a, 'db> {
    program: &'f Program<'db>,
    model: &'f Model<'db>,
    module: usize,
    // The innermost class around the code, whose name mangles private names.
    enclosing: Option<usize>,
    // How the statement being visited uses its target, when its context alone
    // does not tell.
    action: Option<Action>,
    found: &'f mut Classes<'a, 'db>,
    assigned: &'f mut Vec<Assigned<'a, 'db>>,
    // The calls of `setattr` and `delattr`: the module, the object's type and
    // the class around the call.
    reflected: &'f mut Vec<(usize, Type<'db>, Option<usize>, Reflection)>,
}

impl<'db> Resolver<'_, '_, 'db> {
    fn base(&mut self, expr: &Expr) -> Option<Base<'db>> {
        if generic_base(self.model, expr) {
            return None;
        }
        let db = self.model.db();
        let environment = self.model.program_environment();
        let Some(ty) = expr
            .inferred_type(self.model)
            .filter(|&ty| !expr.is_starred_expr() && !rust_type::contains_dynamic(db, ty))
        else {
            return Some(Base::Unknown);
        };
        // The bases of a class are classes themselves.
        if let [(class, true)] = self.found.of_type(self.model, ty, self.enclosing)[..] {
            return Some(Base::Class(class));
        }
        if let Some(name) = exceptions::hierarchy(self.model, ty, &mut self.found.exceptions) {
            return Some(Base::Exception(name));
        }
        let object = KnownClass::Object.to_instance(db, &environment);
        match ty {
            Type::ClassLiteral(_)
                if ty.definition(db, &environment) == object.definition(db, &environment) =>
            {
                None
            }
            Type::ClassLiteral(_)
            | Type::GenericAlias(_)
            | Type::SpecialForm(_)
            | Type::KnownInstance(_) => Some(Base::External(ty)),
            _ => Some(Base::Unknown),
        }
    }

    fn mangled(&self, name: &str) -> String {
        self.found.mangled(self.enclosing, name)
    }
}

impl<'a> Visitor<'a> for Resolver<'_, 'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if analysis::unreachable(self.model, stmt.range()) {
            return;
        }
        match stmt {
            Stmt::ClassDef(class) => {
                // The code around the class evaluates its decorators and bases.
                for decorator in &class.decorator_list {
                    self.visit_decorator(decorator);
                }
                if let Some(arguments) = &class.arguments {
                    self.visit_arguments(arguments);
                }
                let position = self.found.position(self.model.file(), class);
                let mut bases: Vec<_> = class
                    .bases()
                    .iter()
                    .filter_map(|base| self.base(base))
                    .collect();
                let enclosing = self.enclosing.replace(position);
                let mut body = Body {
                    model: self.model,
                    program: Some((self.program, self.module)),
                    class,
                    members: Vec::new(),
                };
                body.visit_body(&class.body);
                let mut members = body.members;
                let dataclass = Dataclass::read(self.model, position, class, &mut members);
                let enumeration = Enumeration::read(self.model, class, &members);
                if enumeration.is_some() {
                    bases.clear();
                }
                // ty gives a member a type of its own, which names the member.
                for name in enums::member_names(self.model, class) {
                    self.found.index.insert((self.model.file(), name), position);
                }
                let found = &mut self.found.entries[position];
                (found.bases, found.members) = (bases, members);
                (found.dataclass, found.enumeration) = (dataclass, enumeration);
                self.visit_body(&class.body);
                self.enclosing = enclosing;
            }
            Stmt::AugAssign(assign) => {
                self.action = Some(Action::Augment);
                self.visit_expr(&assign.target);
                self.action = None;
                self.visit_expr(&assign.value);
            }
            Stmt::AnnAssign(assign) if assign.value.is_none() => {
                self.action = Some(Action::Declare);
                self.visit_expr(&assign.target);
                self.action = None;
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        // The action concerns the target itself, not what it reads.
        let action = mem::take(&mut self.action);
        if let Expr::Attribute(target) = expr
            && let Some(action) = match target.ctx {
                ExprContext::Store => Some(action.unwrap_or(Action::Bind)),
                ExprContext::Del => Some(Action::Delete),
                _ => None,
            }
            && let Some(ty) = target.value.inferred_type(self.model)
        {
            let assignment = Assignment {
                name: self.mangled(&target.attr),
                module: self.module,
                target,
                on_class: false,
                action,
            };
            self.assigned.push(Assigned {
                object: ty,
                enclosing: self.enclosing,
                assignment,
            });
        }
        if let Expr::Call(call) = expr
            && let [object, name, ..] = call.arguments.args.as_ref()
            && let direct = analysis::object_setattr(self.model, &call.func)
            && let deletes = analysis::builtin(self.model, &call.func, "delattr")
            && (direct || deletes || analysis::builtin(self.model, &call.func, "setattr"))
            && let Some(ty) = object.inferred_type(self.model)
        {
            let name = name.as_string_literal_expr();
            let reflection = Reflection {
                name: name.map(|name| name.value.to_str().to_owned()),
                deletes,
                direct,
            };
            self.reflected
                .push((self.module, ty, self.enclosing, reflection));
        }
        visitor::walk_expr(self, expr);
    }
}

/// The names that the body of `class`, in the module of `model`, binds or
/// declares.
pub(crate) fn names(model: &Model, class: &StmtClassDef) -> HashSet<String> {
    let mut body = Body {
        model,
        program: None,
        class,
        members: Vec::new(),
    };
    body.visit_body(&class.body);
    let members = body.members.into_iter();
    members.map(|member| member.name).collect()
}

// Collect what the statements of a class body bind in its namespace.
struct Body<'f, 'a, 'db> {
    model: &'f Model<'db>,
    // The program and the module of the class, which recognize the native
    // marker. Without them, a marked method counts as decorated.
    program: Option<(&'f Program<'db>, usize)>,
    class: &'a StmtClassDef,
    members: Vec<Member<'a>>,
}

impl<'a> Body<'_, 'a, '_> {
    fn bind(&mut self, name: &str, range: TextRange, kind: MemberKind<'a>) {
        let name = mangle(&self.class.name, name);
        self.members.push(Member {
            dunder: name.parse().ok(),
            name,
            range,
            kind,
        });
    }

    fn capture(&mut self, name: Option<&Identifier>) {
        if let Some(name) = name {
            self.bind(name, name.range(), MemberKind::Other);
        }
    }
}

impl<'a> Visitor<'a> for Body<'_, 'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if analysis::unreachable(self.model, stmt.range()) {
            return;
        }
        match stmt {
            // The implementation that follows an overload signature is the method.
            Stmt::FunctionDef(def) if analysis::decorators::overload(self.model, def) => {}
            Stmt::FunctionDef(def) => {
                let running = match self.program {
                    Some((program, module)) => analysis::decorators::running(program, module, def),
                    None => analysis::decorators::applied(self.model, def),
                };
                let kind = MemberKind::Function(def, role_of(self.model, def, &running));
                self.bind(&def.name, def.name.range(), kind);
            }
            Stmt::ClassDef(class) => {
                self.bind(&class.name, class.name.range(), MemberKind::Other);
            }
            Stmt::Assign(assign) => {
                self.visit_expr(&assign.value);
                for target in &assign.targets {
                    if let Expr::Name(name) = target {
                        let kind = MemberKind::Value(&assign.value);
                        self.bind(&name.id, name.range(), kind);
                    } else {
                        self.visit_expr(target);
                    }
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.visit_expr(value);
                }
                if let Expr::Name(name) = assign.target.as_ref() {
                    let kind = match &assign.value {
                        Some(value) => MemberKind::Value(value),
                        None => MemberKind::Declaration,
                    };
                    self.bind(&name.id, name.range(), kind);
                }
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) => match name.ctx {
                ExprContext::Store | ExprContext::Del => {
                    self.bind(&name.id, name.range(), MemberKind::Other);
                }
                _ => {}
            },
            // These bind names in scopes of their own.
            Expr::Lambda(_)
            | Expr::ListComp(_)
            | Expr::SetComp(_)
            | Expr::DictComp(_)
            | Expr::Generator(_) => {}
            _ => visitor::walk_expr(self, expr),
        }
    }

    fn visit_alias(&mut self, alias: &'a Alias) {
        let name = alias.asname.as_ref().unwrap_or(&alias.name);
        let bound = name.split('.').next().unwrap_or_default();
        self.bind(bound, name.range(), MemberKind::Other);
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(clause) = handler;
        self.capture(clause.name.as_ref());
        visitor::walk_except_handler(self, handler);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        visitor::walk_pattern(self, pattern);
        match pattern {
            Pattern::MatchAs(pattern) => self.capture(pattern.name.as_ref()),
            Pattern::MatchStar(pattern) => self.capture(pattern.name.as_ref()),
            Pattern::MatchMapping(pattern) => self.capture(pattern.rest()),
            _ => {}
        }
    }
}

/// What `def` in a class body of the module at `module` binds.
pub(crate) fn role(program: &Program, module: usize, def: &StmtFunctionDef) -> Role {
    let running = analysis::decorators::running(program, module, def);
    role_of(&program.modules[module].model, def, &running)
}

// What `def` binds, given the decorators that run on it.
fn role_of(model: &Model, def: &StmtFunctionDef, running: &[&Decorator]) -> Role {
    let builtin =
        |decorator: &Decorator, name| analysis::builtin(model, &decorator.expression, name);
    match running {
        [] => match def.name.as_str() {
            "__new__" => Role::Static,
            "__init_subclass__" | "__class_getitem__" => Role::Class,
            _ => Role::Method,
        },
        [decorator] if builtin(decorator, "staticmethod") => Role::Static,
        [decorator] if builtin(decorator, "classmethod") => Role::Class,
        [decorator] if builtin(decorator, "property") => Role::Getter,
        [decorator] => match &decorator.expression {
            // An accessor under another name makes a second property.
            Expr::Attribute(attribute)
                if matches!(attribute.value.as_ref(), Expr::Name(name) if name.id == def.name.id)
                    && matches!(
                        attribute.value.inferred_type(model),
                        Some(Type::PropertyInstance(_))
                    ) =>
            {
                match attribute.attr.as_str() {
                    "getter" => Role::Getter,
                    "setter" => Role::Setter,
                    "deleter" => Role::Deleter,
                    _ => Role::Decorated,
                }
            }
            _ => Role::Decorated,
        },
        _ => Role::Decorated,
    }
}

/// The name under which code in the body of `class` stores `name`. Python
/// adds the class's name to a private name.
pub(crate) fn mangle(class: &str, name: &str) -> String {
    let class = class.trim_start_matches('_');
    if class.is_empty() || !name.starts_with("__") || name.ends_with("__") {
        name.to_owned()
    } else {
        format!("_{class}{name}")
    }
}

// Report whether any module imports `weakref`, whose callbacks run when an
// object drops and can observe drop order.
fn uses_weakref(program: &Program) -> bool {
    struct ImportsWeakref(bool);

    impl<'a> StatementVisitor<'a> for ImportsWeakref {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if self.0 {
                return;
            }
            match stmt {
                Stmt::Import(import)
                    if import
                        .names
                        .iter()
                        .any(|alias| alias.name.as_str() == "weakref") =>
                {
                    self.0 = true;
                }
                Stmt::ImportFrom(import)
                    if import.level == 0 && import.module.as_deref() == Some("weakref") =>
                {
                    self.0 = true;
                }
                _ => statement_visitor::walk_stmt(self, stmt),
            }
        }
    }

    let mut finder = ImportsWeakref(false);
    for module in &program.modules {
        finder.visit_body(module.parsed.suite());
    }
    finder.0
}

#[cfg(test)]
mod tests;
