//! Check the tuple and list targets that unpack a value. Unpacking an object
//! whose class defines `__getitem__` runs that method through the old sequence
//! protocol, which the emitter does not run, so such an object is rejected. A
//! program in which every class with a `__getitem__` also has an `__iter__` skips
//! the check. A literal value is checked element by element. Any other value is
//! checked by the types that ty gives it and its elements, at each depth of the
//! target. An iterable whose element types ty does not give is rejected too, since
//! it may hold such objects.

use ruff_python_ast::Expr;
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::{KnownClass, Type};

use super::Validator;
use crate::hir::dunder::Dunder;
use crate::{
    analysis::aliases::InferredType,
    rust_type::{self, RustType},
    syntax::Unsupported,
};

impl<'db> Validator<'_, 'db> {
    // Check the targets that a `for` loop or a comprehension unpacks from its
    // iterable. A literal iterable gives each element to the target.
    pub(super) fn check_iterated_unpacking(&mut self, target: &Expr, iter: &Expr) {
        if sequence_elements(target).is_none() || !self.program_unpacks_by_index() {
            return;
        }
        if let Some(elements) = sequence_elements(iter) {
            for element in elements {
                if let Expr::Starred(starred) = element {
                    self.check_iterated_unpacking(target, &starred.value);
                } else {
                    self.check_unpacking(target, element);
                }
            }
            return;
        }
        self.check_dict_view(target, iter);
        if let Some(ty) = iter.inferred_type(self.model) {
            self.unpack_iterated(target, ty, iter.range());
        }
    }

    // Check the targets that an `async for` clause unpacks from its iterable.
    pub(super) fn check_awaited_unpacking(&mut self, target: &Expr, iter: &Expr) {
        if sequence_elements(target).is_none() || !self.program_unpacks_by_index() {
            return;
        }
        let db = self.model.db();
        let ty = iter.inferred_type(self.model);
        for part in ty.map_or_else(Vec::new, |ty| rust_type::elements(db, ty)) {
            if let Some((_, item)) = rust_type::async_iterable(db, &self.environment, part) {
                self.unpack_values(target, &[item], iter.range());
            }
        }
        for class in Self::object_classes(self.operand_type(iter)) {
            match self.object_elements(class, true) {
                Some(values) => self.unpack_values(target, &values, iter.range()),
                None => self.report_unknown_elements(iter.range()),
            }
        }
    }

    // Check a target that unpacks a view of a dict. The view's own type has no
    // elements that `elements_of` sees, so they come from the dict. The object
    // that the view is taken from may be a dict in only some cases.
    fn check_dict_view(&mut self, target: &Expr, iter: &Expr) {
        if let Expr::Call(call) = iter
            && let Expr::Attribute(attribute) = call.func.as_ref()
            && let method @ ("items" | "keys" | "values") = attribute.attr.as_str()
            && let Some(ty) = attribute.value.inferred_type(self.model)
        {
            let db = self.model.db();
            for member in rust_type::elements(db, ty) {
                if rust_type::contains_dynamic(db, member)
                    || self.rust_type(member) != Ok(RustType::Dict)
                {
                    continue;
                }
                let environment = self.model.program_environment();
                let dict = rust_type::specialization(db, &environment, member, KnownClass::Dict);
                match (method, dict.map(|dict| dict.types(db))) {
                    // The pair itself is not an object.
                    ("items", Some(items)) => self.unpack_elements(target, items),
                    ("keys", Some([key, _])) => self.unpack_values(target, &[*key], iter.range()),
                    ("values", Some([_, value])) => {
                        self.unpack_values(target, &[*value], iter.range());
                    }
                    _ => self.report_unknown_elements(iter.range()),
                }
            }
        }
    }

    // Check a target that an assignment unpacks from `value`.
    pub(super) fn check_unpacking(&mut self, target: &Expr, value: &Expr) {
        let Some(targets) = sequence_elements(target) else {
            return;
        };
        if !self.program_unpacks_by_index() {
            return;
        }
        if let Some(values) = sequence_elements(value)
            && values.len() == targets.len()
            && !targets.iter().chain(values).any(Expr::is_starred_expr)
        {
            for (target, value) in targets.iter().zip(values) {
                self.check_unpacking(target, value);
            }
            return;
        }
        if let Some(ty) = value.inferred_type(self.model) {
            self.unpack_values(target, &[ty], value.range());
        }
    }

    // Check a target that unpacks the elements of an iterable of type `ty`.
    fn unpack_iterated(&mut self, target: &Expr, ty: Type<'db>, at: TextRange) {
        match self.elements_of(ty) {
            Some(values) => self.unpack_values(target, &values, at),
            None => self.report_unknown_elements(at),
        }
    }

    // Check a target that unpacks values of `types`, which are reported at `at`.
    fn unpack_values(&mut self, target: &Expr, types: &[Type<'db>], at: TextRange) {
        if sequence_elements(target).is_none() {
            return;
        }
        let members = types
            .iter()
            .flat_map(|&ty| rust_type::elements(self.model.db(), ty))
            .collect::<Vec<_>>();
        if members.iter().any(|&member| self.indexable_object(member)) {
            self.unsupported(at, &Unsupported::new("unpacking an object", false));
            return;
        }
        match types
            .iter()
            .map(|&ty| self.elements_of(ty))
            .collect::<Option<Vec<_>>>()
        {
            Some(items) => {
                let items = items.into_iter().flatten().collect::<Vec<_>>();
                self.unpack_elements(target, &items);
            }
            None => self.report_unknown_elements(at),
        }
    }

    // Check the targets of a tuple or list target, each of which gets one of
    // `items`. Ty gives no type per position, so each target gets all of them.
    fn unpack_elements(&mut self, target: &Expr, items: &[Type<'db>]) {
        let Some(targets) = sequence_elements(target) else {
            return;
        };
        for element in targets {
            // A starred target takes a list of the items, and unpacks each one.
            if let Expr::Starred(starred) = element {
                if let Some(inner) = sequence_elements(&starred.value) {
                    for inner in inner {
                        self.unpack_values(inner, items, inner.range());
                    }
                }
            } else {
                self.unpack_values(element, items, element.range());
            }
        }
    }

    // Report whether unpacking an object of the class at `class` would fall
    // back to a `__getitem__` that the emitter cannot call with an `int` index.
    fn unpacks_by_index(&self, class: usize) -> bool {
        self.classes.defined(class, Dunder::GetItem).is_some()
            && self.classes.defined(class, Dunder::Iter).is_none()
            && !self.iterates_by_index(class)
    }

    // Report whether the program has a class whose objects unpack by index.
    fn program_unpacks_by_index(&self) -> bool {
        (0..self.classes.entries.len()).any(|class| self.unpacks_by_index(class))
    }

    // Report whether `ty` is an object with a class in its family that unpacks
    // by index.
    fn indexable_object(&self, ty: Type<'db>) -> bool {
        let Ok(RustType::Object(class)) = self.rust_type(ty) else {
            return false;
        };
        self.program
            .classes
            .family(class.index)
            .any(|concrete| self.unpacks_by_index(concrete))
    }

    // The types of the elements that iterating the values of `ty` gives, or
    // `None` when ty does not give them. A dict gives its keys. A tuple gives all
    // of its type arguments, since ty gives no type per position. A dynamic or
    // unmapped type already has an error, and a scalar, a string, bytes or a
    // callable gives no elements that the gate needs to see.
    fn elements_of(&self, ty: Type<'db>) -> Option<Vec<Type<'db>>> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        let mut items = Vec::new();
        for member in rust_type::elements(db, ty) {
            if rust_type::contains_dynamic(db, member) {
                continue;
            }
            let known = |class| rust_type::specialization(db, &environment, member, class);
            if let Some(specialization) = [
                KnownClass::List,
                KnownClass::Set,
                KnownClass::FrozenSet,
                KnownClass::Dict,
                KnownClass::Generator,
                KnownClass::GeneratorType,
                KnownClass::Iterator,
                KnownClass::Iterable,
            ]
            .into_iter()
            .find_map(known)
            {
                items.push(specialization.types(db).first().copied()?);
            } else if let Some(specialization) = known(KnownClass::Tuple) {
                items.extend(specialization.types(db).iter().copied());
            } else {
                match self.rust_type(member) {
                    Ok(RustType::Object(class)) => {
                        items.extend(self.object_elements(class.index, false)?);
                    }
                    // An unmapped type has its own error.
                    Err(_)
                    | Ok(
                        RustType::Bool
                        | RustType::Int
                        | RustType::F64
                        | RustType::Complex
                        | RustType::Number
                        | RustType::None
                        | RustType::String
                        | RustType::Bytes
                        | RustType::Slice
                        | RustType::Range
                        | RustType::DictView
                        | RustType::Function
                        | RustType::Coroutine
                        | RustType::AsyncGenerator
                        | RustType::Future
                        | RustType::WeakRef
                        | RustType::Callable(_)
                        | RustType::Exception,
                    ) => {}
                    _ => return None,
                }
            }
        }
        Some(items)
    }

    // The types of the items that objects of the class at `class` and of its
    // subclasses give: those of the generator that `__iter__` returns, or the
    // result of `__next__` of the object that it returns. `is_async` selects the
    // methods of an `async for` clause. A method without a return annotation has
    // its own error.
    fn object_elements(&self, class: usize, is_async: bool) -> Option<Vec<Type<'db>>> {
        let (iter, next) = Dunder::iterators(is_async);
        let returned = |concrete, dunder| {
            let method = self.special_method(concrete, dunder)?;
            let ty = self.annotated(method, method.def.returns.as_deref()?)?;
            Some((ty, self.return_type(method)))
        };
        let mut items = Vec::new();
        for concrete in self.program.classes.family(class) {
            match returned(concrete, iter) {
                Some((_, Some(ty @ (RustType::Object(_) | RustType::Union(_))))) => items.extend(
                    self.concrete(ty)
                        .into_iter()
                        .flatten()
                        .filter_map(|iterator| Some(returned(iterator, next)?.0)),
                ),
                Some((iterator, _)) if is_async => {
                    let db = self.model.db();
                    items.push(rust_type::async_iterable(db, &self.environment, iterator)?.1);
                }
                Some((iterator, _)) => items.extend(self.elements_of(iterator)?),
                None if !is_async => {
                    if let Some((ty, _)) = returned(concrete, Dunder::GetItem) {
                        items.push(ty);
                    }
                }
                None => {}
            }
        }
        Some(items)
    }

    fn report_unknown_elements(&mut self, at: TextRange) {
        self.unsupported(
            at,
            &Unsupported::new(
                "unpacking an iterable whose elements ty does not give",
                false,
            ),
        );
    }
}

// The targets of a tuple or list, or the elements of a tuple or list display.
fn sequence_elements(expr: &Expr) -> Option<&[Expr]> {
    match expr {
        Expr::Tuple(tuple) => Some(&tuple.elts),
        Expr::List(list) => Some(&list.elts),
        _ => None,
    }
}
