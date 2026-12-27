//! The classes a program defines: their bases and method resolution order,
//! what their bodies bind, and every place that sets an attribute.

use std::{collections::HashMap, mem, ptr, slice};

use ruff_db::files::File;
use ruff_python_ast::{
    Alias, Decorator, ExceptHandler, Expr, ExprAttribute, ExprContext, Identifier, Pattern, Stmt,
    StmtClassDef, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::{
    HasType, SemanticModel,
    types::{KnownClass, Type, TypeVarKind},
};

use crate::{
    analysis,
    program::Program,
    rust_type::{self, ClassTable},
};

/// Every class statement in the program that can run.
pub(crate) struct Classes<'a, 'db> {
    pub(crate) classes: Vec<Class<'a, 'db>>,
    // The position of a class by its file and where its name starts.
    index: HashMap<(File, TextSize), usize>,
}

/// One class statement.
pub(crate) struct Class<'a, 'db> {
    pub(crate) module: usize,
    pub(crate) statement: &'a StmtClassDef,
    pub(crate) scope: Scope,
    /// The bases the statement names, in order.
    pub(crate) bases: Vec<Base<'db>>,
    /// The names that the body binds or declares, in source order.
    pub(crate) members: Vec<Member<'a>>,
    /// The code anywhere in the program that sets, declares or deletes an
    /// attribute through a value whose type is this class.
    pub(crate) assignments: Vec<Assignment<'a>>,
}

/// Where a class statement runs.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Scope {
    /// A statement of the module itself.
    Module,
    /// A block of the module, such as an `if`, which may not run.
    Block,
    Class,
    Function,
}

/// A class in another class's bases or resolution order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Base<'db> {
    /// The class at this position in [`Classes::classes`].
    Class(usize),
    /// A class or special form from outside the program.
    External(Type<'db>),
    /// A base ty cannot prove to be one class.
    Unknown,
}

/// A name that a class body binds or declares.
#[derive(Debug)]
pub(crate) struct Member<'a> {
    /// The attribute's name, after private name mangling.
    pub(crate) name: String,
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

/// What an attribute of a class or its instances names.
pub(crate) enum Lookup<'a> {
    /// A value that only instances hold.
    Instance,
    /// A value that the body of the class at `owner` assigns, and that an
    /// instance can hide with its own when `instance` is set.
    Value { owner: usize, instance: bool },
    /// A function in the body of the class at `owner`.
    Function {
        owner: usize,
        def: &'a StmtFunctionDef,
        role: Role,
    },
    /// A property that the body of the class at `owner` defines.
    Property { owner: usize },
    /// Any other binding.
    Other,
}

/// What reading a function in a class body as an attribute returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Method,
    Static,
    Class,
    Getter,
    Setter,
    Deleter,
    /// Whatever the function's decorators make of it.
    Decorated,
}

/// Code that sets, declares or deletes an attribute.
#[derive(Debug)]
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
        let mut table = ClassTable::default();
        for class in Classes::find(program).classes {
            let name = &class.statement.name;
            let file = program.modules[class.module].model.file();
            table.push(file, name.start(), name.to_string());
        }
        table
    }

    fn find(program: &'a Program<'db>) -> Self {
        let mut found = Self {
            classes: Vec::new(),
            index: HashMap::new(),
        };
        for (module, loaded) in program.modules.iter().enumerate() {
            let mut finder = Finder {
                model: &loaded.model,
                module,
                scope: Scope::Module,
                found: &mut found,
            };
            finder.visit_body(loaded.parsed.suite());
        }
        found
    }

    pub(crate) fn collect(program: &'a Program<'db>) -> Self {
        let mut found = Self::find(program);
        for (module, loaded) in program.modules.iter().enumerate() {
            let mut resolver = Resolver {
                model: &loaded.model,
                module,
                enclosing: None,
                action: None,
                found: &mut found,
            };
            resolver.visit_body(loaded.parsed.suite());
        }
        found
    }

    /// The order in which attribute lookup visits `class` and its bases,
    /// without the `object` that ends every order or the `Generic` that a
    /// type parameter list adds.
    ///
    /// Returns `None` when a base is unknown or no order is consistent, which
    /// ty reports, and when more than one base comes from outside the
    /// program: how those relate at run time is not known, because typeshed
    /// gives builtin classes bases that they lack.
    pub(crate) fn resolution_order(&self, class: usize) -> Option<Vec<Base<'db>>> {
        let order = self.linearize(class, &mut Vec::new())?;
        let external = order
            .iter()
            .filter(|base| matches!(base, Base::External(_)))
            .count();
        (external <= 1).then_some(order)
    }

    // The C3 linearization that `type` computes.
    fn linearize(&self, class: usize, visiting: &mut Vec<usize>) -> Option<Vec<Base<'db>>> {
        // Modules that import each other can name each other's classes.
        if visiting.contains(&class) {
            return None;
        }
        visiting.push(class);
        let bases = &self.classes[class].bases;
        let mut orders = Vec::new();
        for &base in bases {
            orders.push(match base {
                Base::Class(base) => self.linearize(base, visiting)?,
                Base::External(_) => vec![base],
                Base::Unknown => return None,
            });
        }
        visiting.pop();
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
    /// Returns `None` when no such class exists, and when the order is
    /// unknown or a base from outside the program comes before it.
    pub(crate) fn member(&self, class: usize, name: &str) -> Option<(usize, Vec<&Member<'a>>)> {
        for base in self.resolution_order(class)? {
            let Base::Class(owner) = base else {
                return None;
            };
            let bindings: Vec<_> = self.classes[owner]
                .members
                .iter()
                .filter(|member| {
                    member.name == name && !matches!(member.kind, MemberKind::Declaration)
                })
                .collect();
            if !bindings.is_empty() {
                return Some((owner, bindings));
            }
        }
        None
    }

    /// Find what `name` names on `class` and its instances.
    pub(crate) fn lookup(&self, class: usize, name: &str) -> Lookup<'a> {
        let Some((owner, members)) = self.member(class, name) else {
            return Lookup::Instance;
        };
        let accessor = |member: &&Member| {
            matches!(
                member.kind,
                MemberKind::Function(_, Role::Getter | Role::Setter | Role::Deleter)
            )
        };
        match members.as_slice() {
            members if members.iter().all(accessor) => Lookup::Property { owner },
            [
                Member {
                    kind: MemberKind::Function(def, role),
                    ..
                },
            ] => Lookup::Function {
                owner,
                def,
                role: *role,
            },
            [
                Member {
                    kind: MemberKind::Value(_),
                    ..
                },
            ] => Lookup::Value {
                owner,
                instance: self.classes[class].assignments.iter().any(|assignment| {
                    assignment.name == name
                        && !assignment.on_class
                        && matches!(assignment.action, Action::Bind | Action::Augment)
                }),
            },
            _ => Lookup::Other,
        }
    }

    /// The names that the literal `__slots__` of `class` lists, or `None`
    /// when it has none or not a literal one.
    pub(crate) fn slots(&self, class: usize) -> Option<Vec<String>> {
        let value = self.classes[class]
            .members
            .iter()
            .find_map(|member| match member.kind {
                MemberKind::Value(value) if member.name == "__slots__" => Some(value),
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

    /// Report whether instances of `class` can hold an attribute `name`.
    pub(crate) fn has_slot(&self, class: usize, name: &str) -> bool {
        self.slots(class)
            .is_none_or(|slots| slots.iter().any(|slot| slot == name || slot == "__dict__"))
    }

    /// Report whether any class defines `__del__`, so that dropping a value
    /// can run the program's code.
    pub(crate) fn finalizes(&self) -> bool {
        (0..self.classes.len()).any(|class| self.finalizer(class).is_some())
    }

    /// The `__del__` method of the class at `class`, with the class whose
    /// body defines it.
    pub(crate) fn finalizer(&self, class: usize) -> Option<(usize, &'a StmtFunctionDef)> {
        match self.lookup(class, "__del__") {
            Lookup::Function { owner, def, .. } => Some((owner, def)),
            _ => None,
        }
    }

    /// The classes among the parts of `ty` that the program defines, each
    /// with whether the value is the class itself rather than an instance.
    /// `Self` is the class `enclosing` whose body holds the code.
    pub(crate) fn of_type(
        &self,
        model: &SemanticModel<'db>,
        ty: Type<'db>,
        enclosing: Option<usize>,
    ) -> Vec<(usize, bool)> {
        let db = model.db();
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

    /// The one class of the program that `ty` is an instance of, or that is
    /// `ty` itself when the returned flag is set.
    pub(crate) fn exact(
        &self,
        model: &SemanticModel<'db>,
        ty: Type<'db>,
        enclosing: Option<usize>,
    ) -> Option<(usize, bool)> {
        (!matches!(ty, Type::Union(_)))
            .then(|| self.of_type(model, ty, enclosing).first().copied())
            .flatten()
    }

    /// The class that the statement `class` in the module `model` defines.
    pub(crate) fn defined_by(&self, model: &SemanticModel, class: &StmtClassDef) -> usize {
        self.position(model.file(), class)
    }

    /// The attribute name and role of a function in the body of `class`.
    pub(crate) fn role_of(&self, class: usize, def: &StmtFunctionDef) -> (String, Role) {
        self.classes[class]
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
            Some(class) => mangle(&self.classes[class].statement.name, name),
            None => name.to_owned(),
        }
    }

    fn position(&self, file: File, class: &StmtClassDef) -> usize {
        self.index[&(file, class.name.start())]
    }
}

// Collect the class statements, before any name resolves to one.
struct Finder<'f, 'a, 'db> {
    model: &'f SemanticModel<'db>,
    module: usize,
    scope: Scope,
    found: &'f mut Classes<'a, 'db>,
}

impl<'a> Visitor<'a> for Finder<'_, 'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if analysis::unreachable(self.model, stmt.range()) {
            return;
        }
        let scope = self.scope;
        match stmt {
            Stmt::ClassDef(class) => {
                let position = self.found.classes.len();
                self.found
                    .index
                    .insert((self.model.file(), class.name.start()), position);
                self.found.classes.push(Class {
                    module: self.module,
                    statement: class,
                    scope,
                    bases: Vec::new(),
                    members: Vec::new(),
                    assignments: Vec::new(),
                });
                self.scope = Scope::Class;
            }
            Stmt::FunctionDef(_) => self.scope = Scope::Function,
            _ if matches!(scope, Scope::Module) => self.scope = Scope::Block,
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        self.scope = scope;
    }

    // An expression holds no statements.
    fn visit_expr(&mut self, _: &'a Expr) {}
}

struct Resolver<'f, 'a, 'db> {
    model: &'f SemanticModel<'db>,
    module: usize,
    // The innermost class around the code, whose name mangles private names.
    enclosing: Option<usize>,
    // How the statement being visited uses its target, when its context alone
    // does not tell.
    action: Option<Action>,
    found: &'f mut Classes<'a, 'db>,
}

impl<'db> Resolver<'_, '_, 'db> {
    fn base(&self, expr: &Expr) -> Option<Base<'db>> {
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
                let bases = class
                    .bases()
                    .iter()
                    .filter_map(|base| self.base(base))
                    .collect();
                let enclosing = self.enclosing.replace(position);
                let mut body = Body {
                    model: self.model,
                    class,
                    members: Vec::new(),
                };
                body.visit_body(&class.body);
                let members = body.members;
                let found = &mut self.found.classes[position];
                (found.bases, found.members) = (bases, members);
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
            for (class, on_class) in self.found.of_type(self.model, ty, self.enclosing) {
                let assignment = Assignment {
                    name: self.mangled(&target.attr),
                    module: self.module,
                    target,
                    on_class,
                    action,
                };
                self.found.classes[class].assignments.push(assignment);
            }
        }
        visitor::walk_expr(self, expr);
    }
}

// Collect what the statements of a class body bind in its namespace.
struct Body<'f, 'a, 'db> {
    model: &'f SemanticModel<'db>,
    class: &'a StmtClassDef,
    members: Vec<Member<'a>>,
}

impl<'a> Body<'_, 'a, '_> {
    fn bind(&mut self, name: &str, range: TextRange, kind: MemberKind<'a>) {
        self.members.push(Member {
            name: mangle(&self.class.name, name),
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
            Stmt::FunctionDef(def) => {
                let kind = MemberKind::Function(def, role(self.model, def));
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

fn role(model: &SemanticModel, def: &StmtFunctionDef) -> Role {
    let builtin =
        |decorator: &Decorator, name| analysis::builtin(model, &decorator.expression, name);
    match def.decorator_list.as_slice() {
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

// The name under which code in the body of `class` stores `name`. Python
// adds the class's name to a private name.
fn mangle(class: &str, name: &str) -> String {
    let class = class.trim_start_matches('_');
    if class.is_empty() || !name.starts_with("__") || name.ends_with("__") {
        name.to_owned()
    } else {
        format!("_{class}{name}")
    }
}

#[cfg(test)]
mod tests;
