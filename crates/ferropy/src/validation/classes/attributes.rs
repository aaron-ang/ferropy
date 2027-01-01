//! Check attribute access on objects, classes, unions, descriptors and `super()`.

use std::collections::HashSet;

use ruff_python_ast::{Expr, ExprAttribute, ExprCall, ExprContext, visitor::Visitor};
use ruff_text_size::Ranged;
use ty_python_semantic::types::{Type, TypeVarKind};

use super::exceptions::{builtin_attribute, unread_value};
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Action, Descriptor, Lookup, MemberKind, Role, specializes},
        decorators,
        exceptions::{self, Attribute},
    },
    hir::dunder::{Dunder, SpecialAttr},
    rust_type::{self, RustType, Union},
    syntax::{self, Unsupported},
    validation::Validator,
};

impl<'a> Validator<'a, '_> {
    // Check code that reads, sets or deletes an attribute of an object or a
    // class, and report whether `expr` is such code. `called` tells whether
    // a call calls the attribute.
    pub(in crate::validation) fn object_attribute(
        &mut self,
        attr: &'a ExprAttribute,
        called: bool,
    ) -> bool {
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
        if attr.attr.as_str() == SpecialAttr::Name.as_str()
            && attr.ctx.is_load()
            && !called
            && matches!(self.rust_type(ty), Ok(RustType::Class))
        {
            self.visit_expr(&attr.value);
            return true;
        }
        if attr.attr.as_str() == SpecialAttr::Callback.as_str()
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
    pub(in crate::validation) fn check_receiver(&mut self, call: &ExprCall) {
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
    pub(in crate::validation) fn holds_function(&self, attr: &ExprAttribute) -> bool {
        !syntax::special_name(&attr.attr)
            && self.found(attr).is_some_and(|lookup| {
                !matches!(lookup, Lookup::Function { .. } | Lookup::Exception)
            })
            && attr.inferred_type(self.model).is_some_and(|ty| {
                rust_type::is_function(self.model.db(), ty)
                    || self.rust_type(ty) == Ok(RustType::Class)
            })
    }

    // Report whether `expr` is an object of the program's classes. A call
    // of an object calls its `__call__`.
    pub(in crate::validation) fn is_object_instance(&self, expr: &impl InferredType) -> bool {
        expr.inferred_type(self.model).is_some_and(|ty| {
            matches!(
                self.classes.exact(self.model, ty, self.class),
                Some((_, false))
            )
        })
    }

    // Report whether `attr` reads a method that a decorator returned or that
    // the program replaces at runtime.
    pub(in crate::validation) fn reads_decorated(&self, attr: &ExprAttribute) -> bool {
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

    // Check an expression that is an attribute of an object or a class of the
    // program, and report whether it is one.
    pub(in crate::validation) fn own_attribute(&mut self, expr: &'a Expr) -> bool {
        matches!(expr, Expr::Attribute(attr) if self.object_attribute(attr, false))
    }

    // Check the type of the value an attribute holds. Native code that works
    // on the interpreter's objects checks it as it runs, so an unknown type
    // stops only the emitter.
    pub(super) fn check_attribute(&mut self, attr: &ExprAttribute) {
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
        if let Lookup::Exception = lookup {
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
            (Lookup::Exception | Lookup::Other, _) => (format!("attribute `{name}`"), false),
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
        desc: Descriptor,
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
    pub(in crate::validation) fn binds_function(&self, class: usize, name: &str) -> bool {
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
        if let Lookup::Exception = found {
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
        if dunder == Some(Dunder::Init)
            && let Some(construct) = self.super_init_error(class, method)
        {
            return Some(construct);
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
            Lookup::Exception | Lookup::Other => unsupported(format!("attribute `{name}`"), false),
        }
    }
}

fn bound_function(name: &str) -> String {
    format!("reading `{name}`, which a class can set to a function, through an object")
}

fn held_attribute(name: &str) -> Unsupported {
    let construct = format!("attribute `{name}` of a class that a value holds");
    Unsupported::new(construct, true)
}
