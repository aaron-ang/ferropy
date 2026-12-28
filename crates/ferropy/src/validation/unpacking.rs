//! Check the tuple and list targets that unpack a value. Unpacking an object
//! whose class defines `__getitem__` runs that method through the old sequence
//! protocol, which the emitter does not run, so such an object is rejected. A
//! program without any `__getitem__` skips the check. A literal value is checked
//! element by element. Any other value is checked by the types that ty gives it
//! and its elements, at each depth of the target. An iterable whose element types
//! ty does not give is rejected too, since it may hold such objects.

use ruff_python_ast::Expr;
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::{KnownClass, Type};

use super::Validator;
use crate::{
    analysis::{aliases::InferredType, dunder::Dunder},
    rust_type::{self, RustType},
    syntax::Unsupported,
};

impl<'db> Validator<'_, 'db> {
    // Check the targets that a `for` loop or a comprehension unpacks from its
    // iterable. A literal iterable gives each element to the target.
    pub(super) fn check_iterated_unpacking(&mut self, target: &Expr, iter: &Expr) {
        if sequence_elements(target).is_none() || !self.program_defines_getitem() {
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
        // A dict view yields pairs of the dict's keys and values, or one of them.
        if let Expr::Call(call) = iter
            && call.arguments.is_empty()
            && let Expr::Attribute(attribute) = call.func.as_ref()
            && let Some(dict) = attribute.value.inferred_type(self.model)
            && matches!(attribute.attr.as_str(), "items" | "keys" | "values")
        {
            if attribute.attr.as_str() == "items" {
                self.unpack_iterated_pairs(target, dict, iter.range());
            } else {
                self.unpack_iterated(target, dict, iter.range());
            }
            return;
        }
        if let Some(ty) = iter.inferred_type(self.model) {
            self.unpack_iterated(target, ty, iter.range());
        }
    }

    // Check a target that an assignment unpacks from `value`.
    pub(super) fn check_unpacking(&mut self, target: &Expr, value: &Expr) {
        let Some(targets) = sequence_elements(target) else {
            return;
        };
        if !self.program_defines_getitem() {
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

    // Check a target that unpacks the pairs that `dict.items()` yields. Each
    // element of a pair is a key or a value of the dict, so the pair itself is
    // not an object.
    fn unpack_iterated_pairs(&mut self, target: &Expr, dict: Type<'db>, at: TextRange) {
        match self.elements_of(dict) {
            Some(items) => self.unpack_elements(target, &items),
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

    // Report whether the program has a class that defines `__getitem__`, which
    // is what makes unpacking an object a use of the feature.
    fn program_defines_getitem(&self) -> bool {
        (0..self.classes.entries.len())
            .any(|class| self.classes.defined(class, Dunder::GetItem).is_some())
    }

    // Report whether `ty` is an object whose class or a subclass defines
    // `__getitem__`.
    fn indexable_object(&self, ty: Type<'db>) -> bool {
        let Ok(RustType::Object(class)) = self.rust_type(ty) else {
            return false;
        };
        self.program
            .classes
            .family(class.index)
            .any(|concrete| self.classes.defined(concrete, Dunder::GetItem).is_some())
    }

    // The types of the elements that the values of `ty` hold, or `None` when
    // ty does not give them. A list, set or frozenset holds its item. A tuple or
    // dict holds all of its type arguments, since ty gives no type per position.
    // A dynamic or unmapped type already has an error, and a scalar, a string,
    // bytes, an object or a callable holds no elements that the gate needs to see.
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
                KnownClass::Generator,
                KnownClass::GeneratorType,
                KnownClass::Iterator,
                KnownClass::Iterable,
            ]
            .into_iter()
            .find_map(known)
            {
                items.push(specialization.types(db).first().copied()?);
            } else if let Some(specialization) = [KnownClass::Tuple, KnownClass::Dict]
                .into_iter()
                .find_map(known)
            {
                items.extend(specialization.types(db).iter().copied());
            } else {
                match self.rust_type(member) {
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
                        | RustType::Function
                        | RustType::Callable(_)
                        | RustType::Exception
                        | RustType::Object(_),
                    ) => {}
                    _ => return None,
                }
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
