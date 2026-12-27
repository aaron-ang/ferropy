//! Check class statements and the attributes of the program's classes.

use std::mem;

use ruff_python_ast::{
    Expr, ExprAttribute, ExprContext, Stmt, StmtClassDef,
    visitor::{self, Visitor},
};
use ruff_python_stdlib::identifiers;
use ruff_text_size::Ranged;
use ty_python_semantic::HasType;

use super::Validator;
use crate::{
    analysis::{
        self,
        classes::{Base, Lookup, MemberKind, Role, Scope},
    },
    syntax::Unsupported,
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
        let found = &classes.classes[index];
        let place = match found.scope {
            Scope::Module => None,
            Scope::Block => Some("class defined in a block"),
            Scope::Class => Some("class defined in a class"),
            Scope::Function => Some("class defined in a function"),
        };
        if let Some(place) = place {
            self.unsupported(name, &Unsupported::new(place, true));
        } else if !self.functions.insert(class.name.as_str()) {
            let construct = format!("redefinition of `{}`", class.name);
            self.unsupported(name, &Unsupported::new(construct, false));
        } else if self.imported.contains(class.name.as_str()) {
            let construct = format!("class `{}` with the name of an import", class.name);
            self.unsupported(name, &Unsupported::new(construct, false));
        }
        if let Some(decorator) = class.decorator_list.first() {
            self.unsupported(
                decorator.range(),
                &Unsupported::new("class decorator", true),
            );
        }
        if let Some(parameters) = &class.type_params {
            let construct = Unsupported::new("type parameter list", false);
            self.unsupported(parameters.range(), &construct);
        }
        for keyword in class.keywords() {
            let construct = Unsupported::new("keyword argument of a class", true);
            self.unsupported(keyword.range(), &construct);
        }
        for (base, expr) in found.bases.iter().zip(class.bases()) {
            let object =
                matches!(base, Base::External(_)) && analysis::builtin(self.model, expr, "object");
            if !object {
                let construct = Unsupported::new("class with a base class", true);
                self.unsupported(expr.range(), &construct);
            }
        }
        self.check_members(index);
        self.check_slots(index);
        let mut private = PrivateNames {
            validator: self,
            class: index,
        };
        private.visit_body(&class.body);
    }

    fn check_members(&mut self, index: usize) {
        let classes = self.classes;
        let members = &classes.classes[index].members;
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
            let special = special(&member.name);
            match member.kind {
                MemberKind::Function(def, role) => {
                    if special && !matches!(member.name.as_str(), "__init__" | "__del__") {
                        let construct = format!("method `{}`", member.name);
                        self.unsupported(member.range, &Unsupported::new(construct, true));
                    } else if special && role != Role::Method {
                        let construct = format!("decorator on `{}`", member.name);
                        self.unsupported(member.range, &Unsupported::new(construct, false));
                    } else if role == Role::Decorated
                        && let Some(decorator) = def.decorator_list.first()
                    {
                        self.unsupported(decorator.range(), &Unsupported::new("decorator", true));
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
                    let accessed = match role {
                        Role::Getter | Role::Deleter => 1,
                        Role::Setter => 2,
                        _ if member.name == "__del__" => 1,
                        _ => continue,
                    };
                    let parameters = &def.parameters;
                    let positional = parameters.posonlyargs.len() + parameters.args.len();
                    if positional != accessed || parameters.len() != accessed {
                        let construct = format!(
                            "`{}` with parameters other than the {accessed} that Python passes by position",
                            member.name
                        );
                        self.unsupported(member.range, &Unsupported::new(construct, false));
                    }
                }
                _ if special && member.name != "__slots__" => {
                    let construct = format!("binding `{}` in a class body", member.name);
                    self.unsupported(member.range, &Unsupported::new(construct, true));
                }
                _ => {}
            }
        }
    }

    // The attributes `__slots__` names must be known, and the class cannot
    // also give one of them a value.
    fn check_slots(&mut self, index: usize) {
        let classes = self.classes;
        let Some(slots) = classes.classes[index]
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
            } else if classes.classes[index].members.iter().any(|member| {
                member.name == name && !matches!(member.kind, MemberKind::Declaration)
            }) {
                let construct = format!("`__slots__` with `{name}`, which the class body binds");
                self.unsupported(slots.range, &Unsupported::new(construct, false));
            }
        }
    }

    fn class_statement(&mut self, index: usize, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(def) => {
                let (_, role) = self.classes.role_of(index, def);
                self.method(def, role);
            }
            Stmt::Assign(assign) if let [Expr::Name(name)] = assign.targets.as_slice() => {
                if &name.id != "__slots__" {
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
            (class, true) if matches!(expr, Expr::Name(_)) => Some(class),
            (class, true)
                if let Expr::Attribute(attr) = expr
                    && self.program.module_of(self.module, &attr.value).is_some() =>
            {
                Some(class)
            }
            _ => None,
        }
    }

    // Check code that reads, sets or deletes an attribute of an object or a
    // class, and report whether `expr` is such code. `called` tells whether
    // a call calls the attribute.
    pub(super) fn object_attribute(&mut self, attr: &'a ExprAttribute, called: bool) -> bool {
        let Some(ty) = attr.value.inferred_type(self.model) else {
            return false;
        };
        let found = self.classes.of_type(self.model, ty, self.class);
        if found.is_empty() {
            return false;
        }
        let named = self.named_class(&attr.value);
        if named.is_none() {
            self.visit_expr(&attr.value);
        }
        let Some((class, on_class)) = self.classes.exact(self.model, ty, self.class) else {
            self.check_union(&attr.value);
            return true;
        };
        if on_class && named.is_none() {
            // Visiting the value reported it.
            return true;
        }
        let name = self.classes.mangled(self.class, &attr.attr);
        if let Some(construct) = self.attribute_error(attr, class, on_class, &name, called) {
            self.unsupported(attr.range(), &construct);
        } else if attr.ctx.is_load() && !called {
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

    // The construct that keeps the emitter from accessing an attribute.
    fn attribute_error(
        &self,
        attr: &ExprAttribute,
        class: usize,
        on_class: bool,
        name: &str,
        called: bool,
    ) -> Option<Unsupported> {
        if special(name) {
            return Some(Unsupported::new(format!("attribute `{name}`"), true));
        }
        let lookup = self.classes.lookup(class, name);
        let (construct, planned) = match (&lookup, attr.ctx) {
            (Lookup::Function { .. }, ExprContext::Load) if called => return None,
            (Lookup::Function { .. }, ExprContext::Load) => {
                (format!("method `{name}` as a value"), true)
            }
            (Lookup::Function { .. }, _) => (format!("replacing the method `{name}`"), true),
            _ if called => (format!("calling the value of attribute `{name}`"), true),
            (Lookup::Other, _) => (format!("attribute `{name}`"), false),
            (Lookup::Property { .. }, _) if on_class => {
                (format!("property `{name}` as a value"), true)
            }
            (Lookup::Instance, _) if on_class => (
                format!("attribute `{name}` of a class whose body does not assign it"),
                true,
            ),
            (Lookup::Value { .. }, ExprContext::Del) if on_class => {
                (format!("deleting the class attribute `{name}`"), false)
            }
            (Lookup::Instance | Lookup::Value { .. }, ExprContext::Store)
                if !on_class && !self.classes.has_slot(class, name) =>
            {
                (
                    format!("assigning attribute `{name}`, which `__slots__` leaves out"),
                    false,
                )
            }
            _ => return None,
        };
        Some(Unsupported::new(construct, planned))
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
}

// Report whether Python gives `name` a meaning of its own.
fn special(name: &str) -> bool {
    name.len() > 4 && name.starts_with("__") && name.ends_with("__")
}
