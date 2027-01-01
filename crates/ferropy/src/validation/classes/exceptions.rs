//! Check exception classes, exception calls and exception attributes.

use ruff_python_ast::{Expr, ExprAttribute, ExprCall, StmtClassDef, visitor::Visitor};
use ruff_text_size::Ranged;
use ty_python_semantic::types::Type;

use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Lookup, MemberKind, Role},
        exceptions::{self, Attribute},
    },
    rust_type::RustType,
    syntax::{self, Unsupported},
    validation::Validator,
};

impl<'a, 'db> Validator<'a, 'db> {
    // The runtime holds what built-in exceptions define, so the program's
    // classes cannot give those names another meaning. An exception also keeps
    // the arguments of its `__init__`.
    pub(super) fn check_exception(&mut self, index: usize, class: &StmtClassDef) {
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
    pub(in crate::validation) fn check_group_call(&mut self, call: &'a ExprCall) -> bool {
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
    pub(in crate::validation) fn check_exception_call(&mut self, call: &ExprCall) -> bool {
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

    // Check code that uses an attribute of a built-in exception class, or of
    // an exception that no single class of the program describes, and report
    // whether `attr` is such code.
    pub(super) fn exception_attribute(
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
}

// Name an attribute that a built-in exception class defines and the emitter
// does not translate.
pub(in crate::validation) fn builtin_attribute(name: &str) -> Unsupported {
    Unsupported::new(format!("attribute `{name}` of a built-in exception"), true)
}

// ty knows no type for the `value` of a `StopIteration`.
pub(in crate::validation) fn unread_value() -> Unsupported {
    let construct = "`value` of a `StopIteration` outside an assignment to a variable with an annotation other than `Final`";
    Unsupported::new(construct, false)
}
