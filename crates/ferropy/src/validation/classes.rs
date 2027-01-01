//! Check class statements and the attributes of the program's classes.

mod attributes;
mod exceptions;
mod inheritance;
mod members;

use std::{collections::HashSet, mem};

use ruff_python_ast::{
    Expr, ExprName, Parameters, Stmt, StmtClassDef, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_python_stdlib::identifiers;
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::SemanticModel;

pub(super) use exceptions::{builtin_attribute, unread_value};

use super::{Validator, imports::imported};
use crate::{
    analysis::{
        self,
        aliases::{self, InferredType},
        classes::{Base, Classes, Lookup, MemberKind, Role, Scope, generic_base, origin},
        decorators,
        dunder::Dunder,
        exceptions as exception_analysis,
    },
    syntax::{self, Unsupported},
};

impl<'a> Validator<'a, '_> {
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
                Base::Exception(name) => match exception_analysis::uncreatable(name) {
                    Some(planned) => {
                        let construct = format!("class that inherits from `{name}`");
                        self.unsupported(expr.range(), &Unsupported::new(construct, planned));
                        continue;
                    }
                    None if expr.is_name_expr() => continue,
                    None if exception_analysis::is_group(name)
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

#[cfg(test)]
mod tests;
