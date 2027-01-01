//! The attributes that class patterns read.

use ruff_python_ast::{
    Expr, ExprAttribute, Pattern, PatternMatchClass, PatternOrKeyword, Singleton, Stmt,
    StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::{KnownClass, Type, UnionType, list_members};

use crate::analysis::Model;
use crate::hir::dunder::{Dunder, SpecialAttr};
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Action, Classes, Lookup, MemberKind, Role},
    },
    program::Program,
    syntax::Unsupported,
};

// Builtin functions that read no attribute of a value that is not an object
// of the program.
const PLAIN: [&str; 6] = ["abs", "len", "max", "min", "round", "sum"];

/// The attributes that `pattern` reads from an instance of the program's class
/// at `class`, each with the pattern that tests it, in the order Python reads
/// them.
///
/// ty reports more positional patterns than `__match_args__` has names.
///
/// # Errors
/// Names the construct when the program does not say which attributes the
/// positional patterns test.
pub(crate) fn attributes<'e>(
    classes: &Classes,
    class: usize,
    pattern: &'e PatternMatchClass,
) -> Result<Vec<(String, &'e Pattern)>, Unsupported> {
    let mut found = Vec::new();
    let mut positional = pattern.arguments.iter_positionals().peekable();
    if positional.peek().is_some() {
        found.extend(names(classes, class)?.into_iter().zip(positional));
    }
    found.extend(keywords(pattern));
    Ok(found)
}

/// The attributes that the keywords of `pattern` name, each with the pattern
/// that tests it.
pub(crate) fn keywords(pattern: &PatternMatchClass) -> impl Iterator<Item = (String, &Pattern)> {
    let items = pattern.arguments.items.iter();
    items.filter_map(|item| match item {
        PatternOrKeyword::Keyword(keyword) => Some((keyword.attr.to_string(), &keyword.pattern)),
        PatternOrKeyword::Pattern(_) => None,
    })
}

// The names in the `__match_args__` of a class.
fn names(classes: &Classes, class: usize) -> Result<Vec<String>, Unsupported> {
    let unknown = || {
        let construct = "positional pattern for a class whose `__match_args__` is not \
                         an unannotated tuple of literal names";
        Unsupported::new(construct, false)
    };
    let owner = match classes.lookup(class, SpecialAttr::MatchArgs.as_str()) {
        // `dataclass` adds the names unless the class's own body binds them.
        lookup
            if let Some(base) = classes
                .line(class)
                .into_iter()
                .find(|&base| classes.entries[base].dataclass.is_some())
                && !matches!(lookup, Lookup::Value { owner, .. }
                    if classes.precedes(class, owner, base)) =>
        {
            if !matches!(lookup, Lookup::Instance | Lookup::Value { .. }) {
                return Err(unknown());
            }
            let fields = classes.field_parameters(base).into_iter();
            let positional = fields.filter(|field| !field.keyword_only);
            return Ok(positional.map(|field| field.name.clone()).collect());
        }
        Lookup::Instance => return Ok(Vec::new()),
        Lookup::Value { owner, .. } => owner,
        _ => return Err(unknown()),
    };
    let entry = &classes.entries[owner];
    let annotated = entry.statement.body.iter().any(|stmt| {
        matches!(stmt, Stmt::AnnAssign(assign)
            if matches!(assign.target.as_ref(), Expr::Name(name) if name.id == SpecialAttr::MatchArgs.as_str()))
    });
    let value = entry.members.iter().find_map(|member| match member.kind {
        MemberKind::Value(Expr::Tuple(tuple)) if member.name == SpecialAttr::MatchArgs.as_str() => {
            Some(tuple)
        }
        _ => None,
    });
    let Some(value) = value.filter(|_| !annotated) else {
        return Err(unknown());
    };
    value
        .iter()
        .map(|name| match name {
            Expr::StringLiteral(name) => Ok(name.value.to_str().to_owned()),
            _ => Err(unknown()),
        })
        .collect()
}

/// The type of the attribute `name` of the instances of `class`, or `None` when
/// no code gives them one.
pub(crate) fn attribute_type<'db>(
    program: &Program<'db>,
    classes: &Classes<'_, 'db>,
    class: usize,
    name: &str,
) -> Option<Type<'db>> {
    let model = |module: usize| &program.modules[module].model;
    let body = |owner: usize| {
        let entry = &classes.entries[owner];
        entry
            .members
            .iter()
            .filter(|member| member.name == name)
            .find_map(|member| match member.kind {
                MemberKind::Value(value) => value.inferred_type(model(entry.module)),
                MemberKind::Function(def, Role::Getter) => {
                    def.returns.as_deref()?.inferred_type(model(entry.module))
                }
                _ => None,
            })
    };
    match classes.lookup(class, name) {
        Lookup::Value { owner, .. } | Lookup::Property { owner } => body(owner),
        Lookup::Descriptor(desc) => {
            if let Some((definer, def)) = classes.defined(desc.class, Dunder::Get) {
                def.returns
                    .as_deref()?
                    .inferred_type(model(classes.entries[definer].module))
            } else {
                body(desc.owner)
            }
        }
        Lookup::Instance => {
            let mut owners: Vec<_> = classes.sharing(class, name).collect();
            owners.sort_unstable();
            owners.into_iter().find_map(|owner| {
                if let Some(field) = classes.initialized_field(owner, name) {
                    let module = classes.entries[field.owner].module;
                    return field.annotation.inferred_type(model(module));
                }
                let mut assignments = classes.entries[owner].assignments.iter();
                let set = assignments.find(|set| {
                    set.name == name
                        && !set.on_class
                        && matches!(set.action, Action::Bind | Action::Augment)
                })?;
                analysis::attribute_type(model(set.module), set.target)
            })
        }
        Lookup::Function { .. } | Lookup::Exception | Lookup::Other => None,
    }
}

/// Find the attributes that `pattern` reads and that an object may lack, where
/// ty can take the pattern to match every object that has the right class.
///
/// ty holds that every attribute it knows is set and that no property raises
/// `AttributeError`, so it finds that code after such a pattern never runs.
pub(crate) fn unproven(
    program: &Program,
    classes: &Classes,
    model: &Model,
    enclosing: Option<usize>,
    pattern: &Pattern,
) -> Vec<(TextRange, String)> {
    let mut finder = Finder {
        objects: Objects { program, classes },
        model,
        enclosing,
        found: Vec::new(),
    };
    finder.visit_pattern(pattern);
    finder.found
}

// Finds the attributes for `unproven`.
struct Finder<'f, 'a, 'db> {
    objects: Objects<'f, 'a, 'db>,
    model: &'f Model<'db>,
    enclosing: Option<usize>,
    found: Vec<(TextRange, String)>,
}

impl<'e> Visitor<'e> for Finder<'_, '_, '_> {
    fn visit_pattern(&mut self, pattern: &'e Pattern) {
        let Pattern::MatchClass(class) = pattern else {
            visitor::walk_pattern(self, pattern);
            return;
        };
        let Objects { program, classes } = self.objects;
        let named = class
            .cls
            .inferred_type(self.model)
            .and_then(|ty| classes.exact(self.model, ty, self.enclosing));
        let Some((index, true)) = named else {
            visitor::walk_pattern(self, pattern);
            return;
        };
        let Ok(attributes) = attributes(classes, index, class) else {
            return;
        };
        // ty reads the attributes of the subject's class, which can be any
        // subclass of the pattern's class.
        let covered: Vec<_> = program
            .classes
            .family(index)
            .filter(|&class| {
                attributes.iter().all(|(name, pattern)| {
                    let ty = self.objects.member_type(class, name);
                    ty.is_some_and(|ty| self.covers(pattern, ty))
                })
            })
            .collect();
        if covered.is_empty() {
            return;
        }
        for (name, pattern) in attributes {
            if !covered.iter().all(|&class| self.objects.have(class, &name)) {
                self.found.push((pattern.range(), name));
            }
            self.visit_pattern(pattern);
        }
    }

    fn visit_expr(&mut self, _: &'e Expr) {}
}

impl<'db> Finder<'_, '_, 'db> {
    // Report whether ty can take `pattern` to match every value of `ty`.
    fn covers(&self, pattern: &Pattern, ty: Type<'db>) -> bool {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let mut values = Vec::new();
        if !self.values(pattern, &mut values) {
            return true;
        }
        let values = UnionType::from_elements(db, &environment, values);
        ty.is_assignable_to(db, &environment, values)
    }

    // Collect the values that `pattern` matches, unless it can match others.
    // Members of `IntEnum` and `StrEnum` equal plain literals, which this does
    // not model, so enum support must extend it.
    fn values(&self, pattern: &Pattern, values: &mut Vec<Type<'db>>) -> bool {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let value = match pattern {
            Pattern::MatchAs(pattern) => {
                let pattern = pattern.pattern.as_deref();
                return pattern.is_some_and(|pattern| self.values(pattern, values));
            }
            Pattern::MatchOr(pattern) => {
                let mut patterns = pattern.patterns.iter();
                return patterns.all(|pattern| self.values(pattern, values));
            }
            Pattern::MatchSequence(_)
            | Pattern::MatchMapping(_)
            | Pattern::MatchClass(_)
            | Pattern::MatchStar(_) => None,
            Pattern::MatchValue(pattern) => pattern.value.inferred_type(self.model),
            Pattern::MatchSingleton(pattern) => Some(match pattern.value {
                Singleton::None => Type::none(db, &environment),
                Singleton::True => Type::bool_literal(true),
                Singleton::False => Type::bool_literal(false),
            }),
        };
        values.extend(value);
        // ty knows that values of different types can be equal, such as `1` and
        // `True`, or tuples of them.
        if let (Pattern::MatchValue(_), Some(value)) = (pattern, value) {
            let is = |class: KnownClass| {
                value.is_assignable_to(db, &environment, class.to_instance(db, &environment))
            };
            if is(KnownClass::Bool) {
                return false;
            }
            if is(KnownClass::Int) {
                values.push(KnownClass::Bool.to_instance(db, &environment));
            } else if ![KnownClass::Float, KnownClass::Str, KnownClass::Bytes]
                .into_iter()
                .any(is)
            {
                return false;
            }
        }
        value.is_some()
    }
}

/// Report whether every object of `class` and its subclasses has the attribute
/// `name` wherever code can match the object, and reading it runs no code.
pub(crate) fn plain(program: &Program, classes: &Classes, class: usize, name: &str) -> bool {
    let objects = Objects { program, classes };
    let property = |class| matches!(classes.lookup(class, name), Lookup::Property { .. });
    objects.have(class, name) && !program.classes.family(class).any(property)
}

/// Report whether every object of `class` and its subclasses has the attribute
/// `name` wherever code can test for it, as ty takes a class that declares the
/// attribute to say.
pub(crate) fn always(program: &Program, classes: &Classes, class: usize, name: &str) -> bool {
    let objects = Objects { program, classes };
    program.classes.family(class).all(|class| {
        matches!(classes.lookup(class, name), Lookup::Function { .. })
            || objects.has(class, name, &mut Vec::new())
    })
}

/// The type of the attribute `name` of the objects of `class` itself, which
/// ty widens from the value that a class body gives it.
pub(crate) fn held_type<'db>(
    program: &Program<'db>,
    classes: &Classes<'_, 'db>,
    class: usize,
    name: &str,
) -> Option<Type<'db>> {
    Objects { program, classes }.member_type(class, name)
}

#[derive(Clone, Copy)]
struct Objects<'p, 'a, 'db> {
    program: &'p Program<'db>,
    classes: &'p Classes<'a, 'db>,
}

// What an `__init__` method does before it ends.
#[derive(PartialEq, Eq)]
enum Start {
    // It sets the attribute before other code can use the object.
    Sets,
    // It does not set the attribute, and no other code uses the object.
    Skips,
    Unknown,
}

impl<'a, 'db> Objects<'_, 'a, 'db> {
    // The type that ty gives the attribute `name` of the instances of `class`.
    // It widens the value `5` of a class body to `int`, and trusts a declaration
    // that nothing sets.
    fn member_type(self, class: usize, name: &str) -> Option<Type<'db>> {
        // For a field in a slot, ty gives the type of the class's own attribute.
        if let Some(field) = self.classes.slot_field(class, name) {
            return field.annotation.inferred_type(self.model(field.owner));
        }
        if !matches!(self.classes.lookup(class, name), Lookup::Value { .. })
            && let Some(ty) = attribute_type(self.program, self.classes, class, name)
        {
            return Some(ty);
        }
        let model = self.model(class);
        let class = self.classes.entries[class].statement.inferred_type(model)?;
        list_members::all_members(model.db(), &model.program_environment(), class)
            .into_iter()
            .find(|member| member.name == name)
            .map(|member| analysis::aliases::expand(model.db(), member.ty))
    }

    fn have(self, class: usize, name: &str) -> bool {
        let mut family = self.program.classes.family(class);
        family.all(|class| self.has(class, name, &mut Vec::new()))
    }

    // Report whether reading `name` from an object of `class` itself always
    // succeeds. `reading` holds the properties being read.
    fn has(self, class: usize, name: &str, reading: &mut Vec<String>) -> bool {
        match self.classes.lookup(class, name) {
            Lookup::Value { .. } | Lookup::Exception => true,
            Lookup::Instance => {
                let deleted = self.classes.reflects(class, name, true)
                    || self.classes.sharing(class, name).any(|owner| {
                        let mut assignments = self.classes.entries[owner].assignments.iter();
                        assignments.any(|set| set.name == name && set.action == Action::Delete)
                    });
                // `__del__` also runs for an object whose `__init__` raised.
                !deleted
                    && self.classes.finalizer(class).is_none()
                    && self.start(class, &self.classes.lookup(class, "__init__"), name)
                        == Start::Sets
            }
            Lookup::Property { owner } => {
                let members = &self.classes.entries[owner].members;
                let getter = members.iter().find_map(|member| match member.kind {
                    MemberKind::Function(def, Role::Getter) if member.name == name => Some(def),
                    _ => None,
                });
                if reading.iter().any(|read| read == name) {
                    return false;
                }
                reading.push(name.to_owned());
                let succeeds =
                    getter.is_some_and(|getter| self.returns(class, owner, getter, reading));
                reading.pop();
                succeeds
            }
            Lookup::Descriptor(_) | Lookup::Function { .. } | Lookup::Other => false,
        }
    }

    fn start(self, class: usize, method: &Lookup, name: &str) -> Start {
        let (owner, def) = match method {
            Lookup::Function {
                owner,
                def: Some(def),
                ..
            } => (*owner, *def),
            Lookup::Function { owner, .. } => {
                if self.classes.initialized_field(*owner, name).is_some() {
                    return Start::Sets;
                }
                let end = self.classes.lookup(class, Dunder::PostInit.into());
                return self.start(class, &end, name);
            }
            // `object.__init__` does nothing, and that of a built-in exception
            // sets only what every exception has.
            Lookup::Instance | Lookup::Exception => return Start::Skips,
            _ => return Start::Unknown,
        };
        let Some(receiver) = receiver(def) else {
            return Start::Unknown;
        };
        let mut uses = Uses {
            objects: self,
            class,
            owner,
            receiver,
            found: false,
        };
        for stmt in &def.body {
            match stmt {
                Stmt::Assign(assign) => {
                    uses.visit_expr(&assign.value);
                    let sets = |target| uses.sets(target, name);
                    if !uses.found && assign.targets.iter().any(sets) {
                        return Start::Sets;
                    }
                }
                Stmt::AnnAssign(assign) if let Some(value) = &assign.value => {
                    uses.visit_expr(value);
                    if !uses.found && uses.sets(&assign.target, name) {
                        return Start::Sets;
                    }
                }
                Stmt::Expr(expression)
                    if let Expr::Call(call) = expression.value.as_ref()
                        && let Expr::Attribute(attr) = call.func.as_ref()
                        && attr.attr.as_str() == "__init__"
                        && analysis::is_super(self.model(owner), &attr.value) =>
                {
                    uses.visit_arguments(&call.arguments);
                    let base = self.classes.lookup_after(class, owner, "__init__");
                    match self.start(class, &base, name) {
                        Start::Skips => {}
                        _ if uses.found => return Start::Unknown,
                        start => return start,
                    }
                    continue;
                }
                _ => {}
            }
            uses.visit_stmt(stmt);
            if uses.found {
                return Start::Unknown;
            }
        }
        Start::Skips
    }

    // Report whether a getter only returns a value that it computes without
    // code that can raise `AttributeError`.
    fn returns(
        self,
        class: usize,
        owner: usize,
        getter: &StmtFunctionDef,
        reading: &mut Vec<String>,
    ) -> bool {
        let body = match getter.body.as_slice() {
            [Stmt::Expr(text), body @ ..] if text.value.is_string_literal_expr() => body,
            body => body,
        };
        let ([Stmt::Return(returned)], Some(receiver)) = (body, receiver(getter)) else {
            return false;
        };
        let mut getter = Getter {
            objects: self,
            class,
            owner,
            receiver,
            reading,
            raises: false,
        };
        if let Some(value) = &returned.value {
            getter.visit_expr(value);
        }
        !getter.raises
    }

    fn model(self, class: usize) -> &'a Model<'db>
    where
        Self: 'a,
    {
        &self.program.modules[self.classes.entries[class].module].model
    }
}

fn receiver(def: &StmtFunctionDef) -> Option<&str> {
    let parameters = &def.parameters;
    let mut positional = parameters.posonlyargs.iter().chain(&parameters.args);
    positional
        .next()
        .map(|parameter| parameter.parameter.name.as_str())
}

// Whether `__init__` returns or lets other code use the object.
struct Uses<'u, 'p, 'a, 'db> {
    objects: Objects<'p, 'a, 'db>,
    class: usize,
    // The class whose body holds the method.
    owner: usize,
    receiver: &'u str,
    found: bool,
}

impl Uses<'_, '_, '_, '_> {
    // The attribute of the object itself that `expr` names.
    fn own(&self, expr: &Expr) -> Option<String> {
        own_attribute(self.objects.classes, self.owner, self.receiver, expr)
    }

    fn sets(&self, target: &Expr, name: &str) -> bool {
        match target {
            Expr::Tuple(tuple) => tuple.iter().any(|target| self.sets(target, name)),
            Expr::List(list) => list.iter().any(|target| self.sets(target, name)),
            _ => self.own(target).is_some_and(|own| own == name),
        }
    }
}

impl<'e> Visitor<'e> for Uses<'_, '_, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'e Stmt) {
        self.found |= stmt.is_return_stmt();
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'e Expr) {
        if let Some(name) = self.own(expr) {
            self.found |= !matches!(
                self.objects.classes.lookup(self.class, &name),
                Lookup::Instance | Lookup::Value { .. }
            );
            return;
        }
        if let Expr::Name(name) = expr {
            self.found |= name.id.as_str() == self.receiver || name.id.as_str() == "super";
        }
        visitor::walk_expr(self, expr);
    }
}

struct Getter<'g, 'p, 'a, 'db> {
    objects: Objects<'p, 'a, 'db>,
    class: usize,
    owner: usize,
    receiver: &'g str,
    reading: &'g mut Vec<String>,
    raises: bool,
}

impl<'e> Visitor<'e> for Getter<'_, '_, '_, '_> {
    fn visit_expr(&mut self, expr: &'e Expr) {
        let Objects { program, classes } = self.objects;
        let module = classes.entries[self.owner].module;
        let model = &program.modules[module].model;
        if let Some(name) = own_attribute(classes, self.owner, self.receiver, expr) {
            self.raises |= !self.objects.has(self.class, &name, self.reading);
            // An operation on an object can call its methods.
        } else if expr
            .inferred_type(model)
            .is_none_or(|ty| !classes.of_type(model, ty, Some(self.owner)).is_empty())
        {
            self.raises = true;
        } else {
            self.raises |= match expr {
                Expr::Call(call) => {
                    let plain = |name: &&str| analysis::builtin(model, &call.func, name);
                    if call.arguments.keywords.is_empty() && PLAIN.iter().any(plain) {
                        call.arguments
                            .args
                            .iter()
                            .for_each(|argument| self.visit_expr(argument));
                        return;
                    }
                    true
                }
                Expr::Attribute(attr) => program.module_of(module, &attr.value).is_some(),
                Expr::Generator(_) | Expr::Lambda(_) | Expr::Yield(_) | Expr::YieldFrom(_) => true,
                _ => false,
            };
            visitor::walk_expr(self, expr);
        }
    }
}

// The attribute that `expr` names on `receiver` in the body of `owner`.
fn own_attribute(classes: &Classes, owner: usize, receiver: &str, expr: &Expr) -> Option<String> {
    let Expr::Attribute(ExprAttribute { value, attr, .. }) = expr else {
        return None;
    };
    matches!(value.as_ref(), Expr::Name(name) if name.id.as_str() == receiver)
        .then(|| classes.mangled(Some(owner), attr))
}

#[cfg(test)]
mod tests;
