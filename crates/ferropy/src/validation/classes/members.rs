//! Check class members, special methods and method decorators.

use ruff_python_ast::{Expr, StmtFunctionDef, visitor::Visitor};
use ruff_text_size::{Ranged, TextRange};

use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Member, MemberKind, Role},
        decorators,
        managers,
    },
    hir::dunder::Dunder,
    marker,
    rust_type::{self, RustType},
    syntax::{self, Unsupported},
    validation::{Validator, exits},
};

impl<'a> Validator<'a, '_> {
    // Report whether the code being checked is directly in a method that can
    // return `NotImplemented`.
    pub(in crate::validation) fn defers(&self) -> bool {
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

    pub(super) fn check_members(&mut self, index: usize) {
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
