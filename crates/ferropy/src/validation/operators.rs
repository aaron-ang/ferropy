//! Check the operators that call methods of an object of a class the program
//! defines: binary and augmented operators for every pair of classes that the
//! operands can be, and unary operators and `abs` for every class.

use std::collections::HashMap;

use ruff_python_ast::{
    Expr, ExprBinOp, ExprCall, ExprCompare, ExprUnaryOp, StmtAugAssign, StmtFunctionDef,
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{ResolvedDefinition, types::Type};

use super::{Validator, classes::unread_value, items::Access};
use crate::{
    analysis::{
        aliases::{self, InferredType},
        decorators,
        dunder::Dunder,
        exceptions,
        operators::{self, Attempt, Builtin, Operation, Side},
    },
    hir::ops::{HirCmpOp, HirOperator},
    rust_type::{self, RustType},
    syntax::Unsupported,
};

// The method that an object of the class `concrete` runs, whose definition is
// in the body of `owner`.
#[derive(Clone, Copy)]
pub(super) struct Method<'a> {
    pub(super) owner: usize,
    pub(super) def: &'a StmtFunctionDef,
    pub(super) concrete: usize,
}

impl<'a> Method<'a> {
    // The method that `attempt` calls, unless `dataclass` adds it.
    fn of(attempt: &Attempt<'a>) -> Option<Self> {
        Some(Self {
            owner: attempt.owner,
            def: attempt.def?,
            concrete: attempt.concrete,
        })
    }
}

impl<'a, 'db> Validator<'a, 'db> {
    pub(super) fn special_method(&self, concrete: usize, dunder: Dunder) -> Option<Method<'a>> {
        let (owner, def) = self.classes.defined(concrete, dunder)?;
        Some(Method {
            owner,
            def,
            concrete,
        })
    }

    // The type of the parameter `index` of `method`, or `None` without an
    // annotation that has a Rust type.
    pub(super) fn parameter_type(&self, method: Method, index: usize) -> Option<RustType> {
        let mut parameters = method.def.parameters.iter_non_variadic_params();
        // The method takes every object that the class with its body allows.
        self.annotated_type(method, method.owner, parameters.nth(index)?.annotation()?)
    }

    pub(super) fn return_type(&self, method: Method) -> Option<RustType> {
        self.annotated_type(method, method.concrete, method.def.returns.as_deref()?)
    }

    fn annotated_type(
        &self,
        method: Method,
        enclosing: usize,
        annotation: &Expr,
    ) -> Option<RustType> {
        let ty = self.annotated(method, annotation)?;
        self.type_for(enclosing, ty).ok()
    }

    // The type that ty gives `annotation`, which the def of `method` holds.
    pub(super) fn annotated(&self, method: Method, annotation: &Expr) -> Option<Type<'db>> {
        let owner = &self.program.modules[self.classes.entries[method.owner].module].model;
        annotation.inferred_type(owner)
    }

    // Report whether the method that ty checks a call against takes a type
    // variable or an `object` as parameter `index`. An override that takes one
    // type belongs to a class that fixes the variable to it, and ty has
    // checked that the argument has that type.
    pub(super) fn takes_anything(&self, general: Method, index: usize) -> bool {
        self.parameter_type(general, index)
            .is_some_and(holds_anything)
    }

    // Report whether the method that ty checks a call against returns a type
    // variable, for which ty gives the expression the type that it stands for.
    pub(super) fn returns_anything(&self, general: Method) -> bool {
        self.return_type(general).is_some_and(holds_anything)
    }

    // The construct for an `@` whose operands are both values that are not
    // objects of the program, which the emitter does not translate.
    pub(super) fn unsupported_matmul(&self, expr: &Expr) -> Option<Unsupported> {
        let Expr::BinOp(binary) = expr else {
            return None;
        };
        let object = |operand: &Expr| !Self::object_classes(self.operand_type(operand)).is_empty();
        (HirOperator::from(binary.op) == HirOperator::MatMult
            && !object(&binary.left)
            && !object(&binary.right))
        .then(|| Unsupported::new("`@` operator", false))
    }

    // Check the methods that `binary` calls for each pair of classes its
    // operands can be.
    pub(super) fn check_operator(&mut self, binary: &ExprBinOp) {
        let Some(result) = binary
            .inferred_type(self.model)
            .and_then(|ty| self.rust_type(ty).ok())
        else {
            return;
        };
        let operands = (binary.left.as_ref(), binary.right.as_ref());
        let operation = Operation::Binary(binary.op.into());
        self.check_pairs(binary.range(), operation, Some(binary), operands, result);
    }

    // Check the methods that each ordering comparison of `compare` calls, whose
    // result is a `bool`.
    pub(super) fn check_comparison(&mut self, compare: &ExprCompare) {
        for (index, &op) in compare.ops.iter().enumerate() {
            let op = HirCmpOp::from(op);
            if op.ordering_dunders().is_none() {
                continue;
            }
            let operands = (&compare.operands[index], &compare.operands[index + 1]);
            let range = operands.0.range().cover(operands.1.range());
            self.check_pairs(
                range,
                Operation::Ordering(op),
                None,
                operands,
                RustType::Bool,
            );
        }
    }

    // Check the `__contains__` that `in` calls on an object of each class of
    // the haystack, which must accept each class of the needle. A class without
    // one must define `__iter__`, whose items `in` searches.
    pub(super) fn check_membership(&mut self, compare: &ExprCompare) {
        for (index, &op) in compare.ops.iter().enumerate() {
            if !matches!(HirCmpOp::from(op), HirCmpOp::In | HirCmpOp::NotIn) {
                continue;
            }
            let (needle, haystack) = (&compare.operands[index], &compare.operands[index + 1]);
            let found = match (self.operand_type(needle), self.operand_type(haystack)) {
                // A generator expression makes no object of the program's classes.
                (_, Some(RustType::Generator)) if haystack.is_generator_expr() => None,
                (_, Some(RustType::Generator)) => self.iterator_membership_error(),
                (_, Some(RustType::Value)) if self.may_iterate(haystack) => {
                    self.union_membership_error()
                }
                (Some(needle), Some(_)) => self
                    .searched_classes(haystack)
                    .into_iter()
                    .flatten()
                    .find_map(|class| self.membership_error(class, needle)),
                _ => None,
            };
            if let Some(construct) = found {
                let range = needle.range().cover(haystack.range());
                self.unsupported(range, &Unsupported::new(construct, false));
            }
        }
    }

    // The classes of the program that an object which `in` searches can have, or
    // `None` for a value of several types that ty does not list.
    pub(super) fn searched_classes(&self, haystack: &Expr) -> Option<Vec<usize>> {
        let ty = haystack.inferred_type(self.model)?;
        let found = self.rust_type(ty).ok()?;
        if matches!(found, RustType::Optional(_)) {
            return None;
        }
        if found != RustType::Value {
            return Some(Self::object_classes(Some(found)));
        }
        let members = rust_type::elements(self.model.db(), ty);
        let classes = members
            .into_iter()
            .map(|member| match self.rust_type(member) {
                Ok(
                    RustType::None
                    | RustType::String
                    | RustType::Bytes
                    | RustType::List
                    | RustType::Dict
                    | RustType::Tuple
                    | RustType::Set
                    | RustType::FrozenSet
                    | RustType::Slice
                    | RustType::Range
                    | RustType::DictView,
                ) => Some(None),
                Ok(RustType::Object(class)) => Some(Some(class.index)),
                _ => None,
            });
        let classes: Option<Vec<_>> = classes.collect();
        Some(classes?.into_iter().flatten().collect())
    }

    // Check the methods that an augmented assignment calls, whose result is
    // stored in its target.
    pub(super) fn check_augmented(&mut self, assign: &StmtAugAssign) {
        // An item of an object is read, then stored with the result of the operator.
        if let Expr::Subscript(sub) = assign.target.as_ref() {
            let read = self.check_item(&assign.target, sub, Access::Get, None);
            let stored = self.operand_type(&assign.target);
            if !read {
                self.check_item(&assign.target, sub, Access::Set, stored);
            }
        }
        if let Expr::Attribute(attr) = assign.target.as_ref()
            && self.reads_stop_value(attr)
        {
            self.unsupported(attr.range(), &unread_value());
        }
        let Some(target) = self.operand_type(&assign.target) else {
            return;
        };
        if target == RustType::List
            && let Some(construct) = self.list_error(assign)
        {
            self.unsupported(assign.range(), &Unsupported::new(construct, false));
            return;
        }
        let operands = (assign.target.as_ref(), assign.value.as_ref());
        let operation = Operation::Augmented(assign.op.into());
        self.check_pairs(assign.range(), operation, None, operands, target);
    }

    // The construct that keeps the emitter from calling the reflected method that
    // Python tries before it extends or repeats the list that `assign` updates.
    // ty only checks the in-place method of the list.
    fn list_error(&self, assign: &StmtAugAssign) -> Option<String> {
        let op = HirOperator::from(assign.op);
        if !matches!(op, HirOperator::Add | HirOperator::Mult) {
            return None;
        }
        let dunder = operators::method(op, true);
        let value = self.operand_type(&assign.value)?;
        let classes = Self::object_classes(Some(value));
        // The representation of an iterable only gives its items, but an object of the
        // program can only be one that ty types as a protocol, such as `Iterator`.
        if classes.is_empty()
            && !matches!(
                assign.value.inferred_type(self.model),
                Some(Type::NominalInstance(_))
            )
            && (value.is_tagged() || matches!(value, RustType::Iterable | RustType::Generator))
        {
            let listed = value
                .is_tagged()
                .then(|| self.searched_classes(&assign.value))
                .flatten();
            let defines = |class, dunder| self.classes.defined(class, dunder).is_some();
            let class = match listed {
                Some(classes) => classes
                    .into_iter()
                    .flat_map(|class| self.program.classes.family(class))
                    .find(|&class| defines(class, dunder)),
                None => (0..self.classes.entries.len())
                    .find(|&class| defines(class, Dunder::Iter) && defines(class, dunder)),
            }?;
            let name = self.classes.entries[class].statement.name.as_str();
            return Some(format!(
                "a `{}=` between a list and an iterable that can be a `{name}` object with a \
                 `{dunder}`",
                assign.op.as_str()
            ));
        }
        let list = assign.target.inferred_type(self.model)?;
        let (db, environment) = (self.model.db(), self.model.program_environment());
        for class in classes
            .into_iter()
            .flat_map(|class| self.program.classes.family(class))
        {
            let Some(method) = self.special_method(class, dunder) else {
                continue;
            };
            let caller = format!(
                "a `{}=` that can call `{}.{dunder}`",
                assign.op.as_str(),
                self.classes.entries[class].statement.name
            );
            let mut parameters = method.def.parameters.iter_non_variadic_params();
            let parameter = parameters.nth(1).and_then(|other| other.annotation());
            let accepts = parameter
                .and_then(|other| self.annotated(method, other))
                .is_none_or(|other| list.is_assignable_to(db, &environment, other));
            if !accepts {
                return Some(format!("{caller} with a type that it does not accept"));
            }
            let returns = method.def.returns.as_deref();
            let fits = returns
                .and_then(|returned| self.annotated(method, returned))
                .is_none_or(|returned| returned.is_assignable_to(db, &environment, list));
            if !fits {
                return Some(format!(
                    "{caller} and get a type that the expression does not have"
                ));
            }
        }
        None
    }

    // Check the method that a unary operator calls for each class of its
    // operand, against the type of the expression.
    pub(super) fn check_unary(&mut self, expr: &Expr, unary: &ExprUnaryOp) {
        let Some(dunder) = operators::unary_method(unary.op.into()) else {
            return;
        };
        let subject = format!("a `{unary}`", unary = unary.op);
        self.check_method(expr, &unary.operand, dunder, &subject);
    }

    // Check the method that `abs` calls on its argument.
    pub(super) fn check_abs(&mut self, expr: &Expr, call: &ExprCall) {
        if let [argument] = call.arguments.args.as_ref() {
            self.check_method(expr, argument, Dunder::Abs, "the `abs()` call");
        }
    }

    // Check the method that a unary operator or `abs` calls on an object of
    // each class that `operand` can be. The method takes no other operand, so
    // only its result can fail to fit the expression.
    fn check_method(&mut self, expr: &Expr, operand: &Expr, dunder: Dunder, subject: &str) {
        let Some(ty) = self
            .operand_type(operand)
            .filter(|ty| ty.receivers().is_some())
        else {
            return;
        };
        let Some(result) = expr
            .inferred_type(self.model)
            .and_then(|ty| self.rust_type(ty).ok())
        else {
            return;
        };
        for class in Self::object_classes(Some(ty)) {
            let attempt =
                |class| operators::unary_attempt(self.program, self.classes, dunder, class);
            let pair = Pair {
                subject: subject.to_owned(),
                types: (ty, ty),
                result,
                general: attempt(class).into_iter().collect(),
            };
            let error = self
                .program
                .classes
                .family(class)
                .filter_map(attempt)
                .find_map(|attempt| self.attempt_error(&pair, &attempt));
            if let Some(construct) = error {
                self.unsupported(expr.range(), &Unsupported::new(construct, false));
                return;
            }
        }
    }

    // Report the first attempt, for each pair of classes that the operands can
    // be, that the emitter could not pass an operand to or use the result of.
    fn check_pairs(
        &mut self,
        range: TextRange,
        operation: Operation,
        binary: Option<&ExprBinOp>,
        (left_expr, right_expr): (&Expr, &Expr),
        result: RustType,
    ) {
        let (Some(left), Some(right)) =
            (self.operand_type(left_expr), self.operand_type(right_expr))
        else {
            return;
        };
        let formats =
            matches!(operation, Operation::Binary(op) if operators::formats_text(op, left));
        if left.receivers().is_none() && right.receivers().is_none() || formats {
            return;
        }
        if let Some(construct) = self.hidden_error(operation, left_expr, right_expr) {
            self.unsupported(range, &Unsupported::new(construct, false));
            return;
        }
        // ty tells which method it chose for one pair of classes only.
        let union = |ty| matches!(ty, RustType::Union(_));
        let binary = binary.filter(|_| !union(left) && !union(right));
        let members = |ty: RustType| -> Vec<RustType> {
            match ty {
                RustType::Union(union) => union
                    .members
                    .iter()
                    .copied()
                    .map(RustType::Object)
                    .collect(),
                _ => vec![ty],
            }
        };
        for &a in &members(left) {
            for &b in &members(right) {
                if let Some(construct) = self.pair_error(operation, binary, (a, b), result) {
                    self.unsupported(range, &Unsupported::new(construct, false));
                    return;
                }
            }
        }
    }

    // Report whether an augmented assignment with an object calls the same
    // methods whichever class the other operand has.
    pub(super) fn updates_with_any(&self, assign: &StmtAugAssign) -> bool {
        let named = |operand| {
            self.operand_type(operand)
                .is_some_and(|ty| ty.receivers().is_some())
        };
        let op = HirOperator::from(assign.op);
        let operation = Operation::Augmented(op);
        let builtin = if named(&assign.target) {
            // An object whose methods all give up can count the repetitions of
            // a sequence.
            op == HirOperator::Mult
                && self.possible(&assign.target).into_iter().any(|class| {
                    let attempts = operation.attempts(self.program, self.classes, class, None);
                    class.is_some_and(|class| self.classes.defined(class, Dunder::Index).is_some())
                        && attempts.last().is_none_or(|last| last.defers)
                })
        } else {
            !named(&assign.value)
                || assign
                    .target
                    .inferred_type(self.model)
                    .is_none_or(|target| self.updates_itself(assign, target))
        };
        !builtin
            && self
                .hidden_pair(operation, &assign.target, &assign.value)
                .is_none()
    }

    // Report whether a value of a built-in type in `target` can take the object
    // that updates it. ty then does not check the reflected method that Python
    // calls first, and the emitter only finds the built-in operation when the
    // target has one type.
    fn updates_itself(&self, assign: &StmtAugAssign, target: Type<'db>) -> bool {
        let members = self.union_members(target);
        // ty gives the result the type that the reflected method returns when it
        // checks the method for another member.
        let returns = members.iter().any(|&member| {
            !self.takes_object(assign, member)
                && self
                    .rust_type(member)
                    .is_ok_and(|ty| ty.receivers().is_none())
        });
        members.into_iter().any(|member| {
            self.takes_object(assign, member) && !self.always_reflects(assign, member, returns)
        })
    }

    fn union_members(&self, ty: Type<'db>) -> Vec<Type<'db>> {
        let db = self.model.db();
        match aliases::expand(db, ty) {
            Type::Union(union) => union
                .elements(db)
                .iter()
                .flat_map(|&member| self.union_members(member))
                .collect(),
            ty => vec![ty],
        }
    }

    // Report whether a value of type `member` can take the object that updates
    // it, or can have a type that does.
    fn takes_object(&self, assign: &StmtAugAssign, member: Type<'db>) -> bool {
        let defines = |dunder| {
            let mut classes = self.possible(&assign.value).into_iter().flatten();
            classes.any(|class| self.classes.defined(class, dunder).is_some())
        };
        let op = HirOperator::from(assign.op);
        match (self.rust_type(member), op) {
            (Err(_) | Ok(RustType::Value | RustType::Optional(_) | RustType::Iterable), _) => true,
            (Ok(ty), HirOperator::Mod) => operators::formats_text(op, ty),
            (Ok(ty), HirOperator::Mult) => ty.is_sequence() && defines(Dunder::Index),
            (Ok(RustType::List), HirOperator::Add) => {
                defines(Dunder::Iter) || defines(Dunder::GetItem)
            }
            (Ok(ty), HirOperator::BitOr) => ty == RustType::Dict,
            _ => false,
        }
    }

    // Report whether Python updates a list or repeats a sequence of type
    // `member` with the reflected method of the object, whichever class it has:
    // the method takes the value and cannot return `NotImplemented`. Its result
    // must have a type that ty gives the target, which it does if `returns`.
    fn always_reflects(&self, assign: &StmtAugAssign, member: Type<'db>, returns: bool) -> bool {
        // A `%` formats text and a `|=` updates a dict before Python tries the
        // method.
        let op = HirOperator::from(assign.op);
        if !self
            .rust_type(member)
            .is_ok_and(|ty| matches!(op, HirOperator::Add | HirOperator::Mult) && ty.is_sequence())
        {
            return false;
        }
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let operation = Operation::Augmented(op);
        self.possible(&assign.value).into_iter().all(|class| {
            let attempts = operation.attempts(self.program, self.classes, None, class);
            let [attempt] = attempts.as_slice() else {
                return false;
            };
            let owner = &self.classes.entries[attempt.owner];
            let model = &self.program.modules[owner.module].model;
            let Some(method) = Method::of(attempt) else {
                return false;
            };
            let mut parameters = method.def.parameters.iter_non_variadic_params();
            let parameter = parameters.nth(1).and_then(|other| other.annotation());
            // The implementation of an overloaded method does not tell what ty
            // gives each type of argument.
            !attempt.defers
                && !decorators::overloaded_method(model, owner.statement, attempt.dunder.into())
                && parameter
                    .and_then(|other| self.annotated(method, other))
                    .is_some_and(|other| member.is_assignable_to(db, &environment, other))
                && method
                    .def
                    .returns
                    .as_deref()
                    .and_then(|returned| self.annotated(method, returned))
                    .is_some_and(|returned| {
                        returns || returned.is_assignable_to(db, &environment, member)
                    })
        })
    }

    // The construct that keeps the emitter from finding the method of an object
    // whose type only says that it can be called or iterated, or is an exception.
    fn hidden_error(&self, operation: Operation, left: &Expr, right: &Expr) -> Option<String> {
        let hides = |operand| {
            matches!(
                self.operand_type(operand),
                Some(
                    RustType::Function
                        | RustType::Callable(_)
                        | RustType::Generator
                        | RustType::Exception
                )
            )
        };
        if !hides(left) && !hides(right) {
            return None;
        }
        let (a, b) = self.hidden_pair(operation, left, right)?;
        let hidden = if hides(left) && a.is_some() { a } else { b };
        let name = self.classes.entries[hidden?].statement.name.as_str();
        Some(format!(
            "an operator on a value that can be a `{name}` object with a method for it"
        ))
    }

    // Find classes of the operands for which Python calls other methods than
    // the emitter, which only knows the classes that the types name.
    fn hidden_pair(
        &self,
        operation: Operation,
        left: &Expr,
        right: &Expr,
    ) -> Option<(Option<usize>, Option<usize>)> {
        let named = |operand| {
            self.operand_type(operand)
                .is_some_and(|ty| ty.receivers().is_some())
        };
        let (left_named, right_named) = (named(left), named(right));
        let calls = |a, b| -> Vec<_> {
            operation
                .attempts(self.program, self.classes, a, b)
                .iter()
                .map(|attempt| (attempt.dunder, attempt.owner, attempt.concrete))
                .collect()
        };
        let rights = self.possible(right);
        self.possible(left).into_iter().find_map(|a| {
            rights.iter().find_map(|&b| {
                let known = calls(a.filter(|_| left_named), b.filter(|_| right_named));
                (calls(a, b) != known).then_some((a, b))
            })
        })
    }

    // The classes that the object of an operand can have, also when its type
    // does not name them, or `None` for a value of another type.
    fn possible(&self, operand: &Expr) -> Vec<Option<usize>> {
        match operand.inferred_type(self.model) {
            Some(ty) => self.possible_for(ty),
            None => self.classes_where(|_| true),
        }
    }

    fn possible_for(&self, ty: Type<'db>) -> Vec<Option<usize>> {
        let db = self.model.db();
        let ty = aliases::expand(db, ty);
        match ty {
            // These are always functions.
            Type::FunctionLiteral(_) | Type::BoundMethod(_) => return vec![None],
            Type::Union(union) => {
                return union
                    .elements(db)
                    .iter()
                    .flat_map(|&member| self.possible_for(member))
                    .collect();
            }
            _ => {}
        }
        match self.rust_type(ty) {
            Ok(RustType::Function | RustType::Callable(_)) => {
                self.classes_where(|class| self.classes.defined(class, Dunder::Call).is_some())
            }
            // Only a protocol, such as `Iterator`, also accepts an object. A
            // `Generator` is one with a `send`.
            Ok(RustType::Generator) if !matches!(ty, Type::NominalInstance(_)) => {
                let sends = self.is_generator(ty);
                self.classes_where(|class| {
                    self.classes.defined(class, Dunder::Next).is_some()
                        && (!sends || self.classes.sharing(class, "send").next().is_some())
                })
            }
            Ok(RustType::Exception) => {
                let named = exceptions::hierarchy(self.model, ty, &mut HashMap::new());
                self.classes_where(|class| {
                    let bases = self.classes.exceptions(class);
                    named.map_or(!bases.is_empty(), |name| bases.contains(&name))
                })
            }
            Err(_) | Ok(RustType::Value | RustType::Optional(_)) => self.classes_where(|_| true),
            Ok(ty) => self.concrete(ty),
        }
    }

    // The classes of the program that `accepts` accepts, and `None` for a value
    // of another type.
    fn classes_where(&self, accepts: impl Fn(usize) -> bool) -> Vec<Option<usize>> {
        (0..self.classes.entries.len())
            .filter(|&class| accepts(class))
            .map(Some)
            .chain([None])
            .collect()
    }

    // The construct that keeps the emitter from calling the methods for some
    // pair of classes in the families of `left` and `right`.
    fn pair_error(
        &self,
        operation: Operation,
        binary: Option<&ExprBinOp>,
        (left, right): (RustType, RustType),
        result: RustType,
    ) -> Option<String> {
        let subject = match operation {
            Operation::Binary(op) => format!("a `{}`", op.as_str()),
            Operation::Augmented(op) => format!("a `{}=`", op.as_str()),
            Operation::Ordering(op) => format!("a `{}`", op.as_str()),
        };
        let static_class = |ty: RustType| match ty {
            RustType::Object(class) => Some(class.index),
            _ => None,
        };
        let general =
            self.checked_methods(operation, binary, static_class(left), static_class(right));
        let pair = Pair {
            subject,
            types: (left, right),
            result,
            general,
        };
        for a in self.concrete(left) {
            for b in self.concrete(right) {
                let attempts = operation.attempts(self.program, self.classes, a, b);
                let error = attempts
                    .iter()
                    .find_map(|attempt| self.attempt_error(&pair, attempt));
                if error.is_some() {
                    return error;
                }
                if attempts.last().is_none_or(|attempt| attempt.defers)
                    && let Some(repeated) = self.repeated(operation, (left, a), (right, b))
                    && result.join(repeated) != result
                {
                    return Some(format!(
                        "{} that can repeat a sequence and get a type that the expression does not have",
                        pair.subject
                    ));
                }
            }
        }
        None
    }

    // The methods for operands of the classes `left` and `right` that ty has
    // checked the operands against. ty passes over a method that does not take
    // the operand, while Python calls it anyway, and tells which methods it
    // chose only for a binary operator. The other operators have checked every
    // method if all are of one operand and take the same type.
    fn checked_methods(
        &self,
        operation: Operation,
        binary: Option<&ExprBinOp>,
        left: Option<usize>,
        right: Option<usize>,
    ) -> Vec<Attempt<'a>> {
        let db = self.model.db();
        let mut attempts = operation.attempts(self.program, self.classes, left, right);
        if let Some(binary) = binary {
            let chosen = self
                .model
                .definitions_for_bin_op(binary)
                .map_or_else(Vec::new, |(definitions, _)| definitions);
            attempts.retain(|attempt| {
                let module = self.classes.entries[attempt.owner].module;
                let Some(def) = attempt.def else {
                    return false;
                };
                let method = self.program.modules[module].model.definition_of(def);
                // ty gives the overload that it chose, not the implementation.
                chosen.iter().any(|chosen| {
                    matches!(chosen, ResolvedDefinition::Definition(chosen)
                        if chosen.scope(db) == method.scope(db)
                            && chosen.place(db) == method.place(db))
                })
            });
        } else {
            let operand = |(side, class, dunder)| {
                let method = self.special_method(class, dunder)?;
                let mut parameters = method.def.parameters.iter_non_variadic_params();
                let annotation = parameters.nth(1)?.annotation()?;
                let module = self.classes.entries[method.owner].module;
                let ty = annotation.inferred_type(&self.program.modules[module].model)?;
                Some((side, ty))
            };
            let mut operands = operation.candidates(self.classes, left, right).map(operand);
            let first = operands.next();
            if !operands.all(|other| other.is_some() && Some(other) == first) {
                attempts.clear();
            }
        }
        attempts
    }

    // The type of the sequence that `operation` repeats by an object when no
    // method of the pair gives a value. Each operand is its static type and
    // the class it has.
    fn repeated(
        &self,
        operation: Operation,
        left: (RustType, Option<usize>),
        right: (RustType, Option<usize>),
    ) -> Option<RustType> {
        let exact = |(ty, class): (RustType, Option<usize>)| {
            class.map_or(ty, |class| self.program.classes.exact(class))
        };
        let (left, right) = (exact(left), exact(right));
        match operation.builtin(self.classes, left, right)? {
            Builtin::Repeat(Side::Left) => Some(right),
            Builtin::Repeat(Side::Right) | Builtin::RepeatList => Some(left),
            _ => None,
        }
    }

    // The type of an operand, or `None` when ty gives it no Rust type.
    pub(super) fn operand_type(&self, operand: &Expr) -> Option<RustType> {
        operand
            .inferred_type(self.model)
            .and_then(|ty| self.rust_type(ty).ok())
    }

    // The classes of the program that an object of type `ty` can have: its own
    // class, or each member of a union of classes. Empty for any other type.
    pub(super) fn object_classes(ty: Option<RustType>) -> Vec<usize> {
        match ty {
            Some(RustType::Object(class)) => vec![class.index],
            Some(RustType::Union(union)) => union.members.iter().map(|class| class.index).collect(),
            _ => Vec::new(),
        }
    }

    // The classes that an operand of type `ty` can be: each class of the
    // program in its family, or `None` for a value of another type.
    pub(super) fn concrete(&self, ty: RustType) -> Vec<Option<usize>> {
        match ty.receivers() {
            None => vec![None],
            Some(receivers) => self
                .program
                .classes
                .concrete(receivers)
                .into_iter()
                .map(Some)
                .collect(),
        }
    }

    // The construct that keeps `in` from calling `__contains__` on an object
    // of the class `class` with a needle of type `needle`, or `None`.
    fn membership_error(&self, class: usize, needle: RustType) -> Option<String> {
        let general = self.special_method(class, Dunder::Contains);
        let anything = general.is_some_and(|general| self.takes_anything(general, 1));
        for concrete in self.program.classes.family(class) {
            let name = self.classes.entries[concrete].statement.name.as_str();
            let Some(method) = self.special_method(concrete, Dunder::Contains) else {
                // Without `__contains__`, `in` searches the items of `__iter__`
                // or `__getitem__`.
                if self.classes.defined(concrete, Dunder::Iter).is_some()
                    || self.iterates_by_index(concrete)
                {
                    continue;
                }
                return Some(format!(
                    "`in` on an object of `{name}`, which has no `__contains__` or `__iter__`"
                ));
            };
            if anything {
                continue;
            }
            let parameter = self.parameter_type(method, 1);
            for other in self.concrete(needle) {
                let other = other.map_or(needle, |class| self.program.classes.exact(class));
                let accepts = parameter.is_none_or(|param| operators::accepts(param, other));
                if !accepts {
                    return Some(format!(
                        "`in` that can call `{name}.__contains__` with a type that it does not accept"
                    ));
                }
            }
        }
        None
    }

    // The construct that keeps the emitter from searching the items of an
    // iterator, whose class can define the `__contains__` that `in` calls. The
    // representation of an iterator only gives its items.
    fn iterator_membership_error(&self) -> Option<String> {
        let class = (0..self.classes.entries.len()).find(|&class| {
            [Dunder::Next, Dunder::Contains]
                .into_iter()
                .all(|dunder| self.classes.defined(class, dunder).is_some())
        })?;
        let name = self.classes.entries[class].statement.name.as_str();
        Some(format!(
            "`in` on an iterator that can be a `{name}` object with a `__contains__`"
        ))
    }

    // Report whether `haystack` has a union type with an iterator among its members.
    fn may_iterate(&self, haystack: &Expr) -> bool {
        let ty = haystack.inferred_type(self.model);
        let members = ty.map(|ty| rust_type::elements(self.model.db(), ty));
        members.is_some_and(|members| {
            members
                .into_iter()
                .any(|member| self.rust_type(member) == Ok(RustType::Generator))
        })
    }

    // The construct that keeps `in` from searching a union whose iterator can be
    // an object.
    fn union_membership_error(&self) -> Option<String> {
        let class = (0..self.classes.entries.len())
            .find(|&class| self.classes.defined(class, Dunder::Next).is_some())?;
        let name = self.classes.entries[class].statement.name.as_str();
        Some(format!(
            "`in` on a union with an iterator that can be a `{name}` object"
        ))
    }

    // The construct that keeps the emitter from calling one attempt, or
    // `None` when the operand and the result fit its annotations.
    fn attempt_error(&self, pair: &Pair, attempt: &Attempt) -> Option<String> {
        let (left, right) = pair.types;
        let static_other = match attempt.side {
            Side::Left => right,
            Side::Right => left,
        };
        let caller = format!(
            "{} that can call `{}.{}`",
            pair.subject, self.classes.entries[attempt.concrete].statement.name, attempt.dunder,
        );
        let other = attempt
            .other
            .map_or(static_other, |class| self.program.classes.exact(class));
        // A pair whose own method is another one gets its type from that.
        let general = pair
            .general
            .iter()
            .find(|general| general.side == attempt.side && general.dunder == attempt.dunder)
            .and_then(Method::of);
        let method = Method::of(attempt)?;
        // An ordinary call passes a `bool` to an `int` parameter, as `convert`
        // does, so the attempt must too.
        if let Some(param) = self.parameter_type(method, 1)
            && !operators::accepts(param, other)
            && !general.is_some_and(|general| self.takes_anything(general, 1))
        {
            return Some(format!("{caller} with a type that it does not accept"));
        }
        let returned = self.return_type(method)?;
        (pair.result.join(returned) != pair.result
            && !general.is_some_and(|general| self.returns_anything(general)))
        .then(|| format!("{caller} and get a type that the expression does not have"))
    }
}

// Report whether `ty` holds the value of a type variable or an `object`.
fn holds_anything(ty: RustType) -> bool {
    matches!(ty, RustType::Value | RustType::Optional(RustType::Value))
}

// A pair of operands and the result that the operator gives.
struct Pair<'a> {
    // The operation as a message names it, such as "a `+`".
    subject: String,
    types: (RustType, RustType),
    result: RustType,
    // The methods for the classes that ty gives the operands which ty checked
    // the operands against.
    general: Vec<Attempt<'a>>,
}

#[cfg(test)]
mod tests;
