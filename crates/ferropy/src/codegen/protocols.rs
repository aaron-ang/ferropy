//! Calls of the methods that a protocol of Python runs on an object of a class
//! of the program: `__bool__` and `__len__` for truth, `len` and `bool`,
//! `__contains__` for `in`, `__getitem__`, `__setitem__` and `__delitem__` for
//! items, `__index__` for indexes, `__int__`, `__float__` and `__round__` for
//! `int`, `float` and `round`, and `__format__` for f-strings and `format`.
//! Each method takes the object as its receiver, as
//! [`operators`](super::operators) does.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprSubscript, StmtAugAssign};
use ruff_text_size::{Ranged, TextRange};

use super::operands::Operand;
use super::sequence::Sequence;
use super::state::Kind;
use super::{
    Emitter, Unsupported,
    expr::{self, Typed, discard},
    functions, iteration,
};
use crate::{
    analysis::{aliases::InferredType, classes::Role, dunder::Dunder, iterables::Form},
    rust_type::{self, Receivers, RustType, Union},
};

// Report whether a value of `ty` can hold an object whose methods can raise.
fn fallible(ty: RustType) -> bool {
    match ty {
        RustType::Value | RustType::Union(_) | RustType::Exception => true,
        RustType::Optional(inner) => fallible(*inner),
        _ => false,
    }
}

impl Emitter<'_, '_> {
    // Emit the truth of `code`, a value of type `ty`. Only a class that defines
    // `__bool__` or `__len__` can run code here, so a program without them keeps
    // the plain test.
    pub(super) fn truth_of(
        &mut self,
        range: TextRange,
        code: &TokenStream,
        ty: RustType,
    ) -> Result<TokenStream> {
        Ok(match ty {
            RustType::Object(class) if self.family_defines_truth(Receivers::Class(class)) => {
                self.object_truth(range, code, Receivers::Class(class))?
            }
            RustType::Union(union) if self.family_defines_truth(Receivers::Union(union)) => {
                self.object_truth(range, code, Receivers::Union(union))?
            }
            RustType::Optional(&RustType::Object(class))
                if self.family_defines_truth(Receivers::Class(class)) =>
            {
                let test = self.object_truth(range, &quote!(object), Receivers::Class(class))?;
                quote!(match &#code { Some(object) => #test, None => false })
            }
            _ if fallible(ty) && self.program_defines_truth() => {
                quote!(TryTruth::try_truth(&#code)?)
            }
            _ => quote!(Truth::truth(&#code)),
        })
    }

    // Report whether the truth of a value of type `ty` can run a method.
    pub(super) fn runs_truth(&self, ty: RustType) -> bool {
        match ty {
            RustType::Object(class) => self.family_defines_truth(Receivers::Class(class)),
            RustType::Optional(inner) => self.runs_truth(*inner),
            _ => fallible(ty) && self.program_defines_truth(),
        }
    }

    // Report whether a class that `receivers` hold, or one of its subclasses,
    // defines `__bool__` or `__len__`.
    fn family_defines_truth(&self, receivers: Receivers) -> bool {
        match receivers {
            Receivers::Class(class) => self
                .program
                .classes
                .family(class.index)
                .any(|class| self.defines_truth(class)),
            Receivers::Union(union) => union
                .members
                .iter()
                .any(|&member| self.family_defines_truth(Receivers::Class(member))),
        }
    }

    // Report whether any class of the program defines `__bool__` or `__len__`.
    fn program_defines_truth(&self) -> bool {
        (0..self.classes.entries.len()).any(|class| self.defines_truth(class))
    }

    fn defines_truth(&self, class: usize) -> bool {
        self.classes.defined(class, Dunder::Bool).is_some()
            || self.classes.defined(class, Dunder::Len).is_some()
    }

    // The truth of the object that `object` evaluates to: its class's
    // `__bool__`, else its `__len__`, else true.
    fn object_truth(
        &mut self,
        range: TextRange,
        object: &TokenStream,
        receivers: Receivers,
    ) -> Result<TokenStream> {
        let (value, _) = self.dispatch(
            range.start(),
            object,
            receivers,
            |scope, concrete, handle| {
                let no_arguments = Vec::new();
                let defined = scope.method_result(
                    range,
                    Dunder::Bool,
                    concrete,
                    &handle,
                    no_arguments,
                    RustType::Bool,
                )?;
                let test = if let Some(test) = defined {
                    test
                } else if let Some(length) = scope.checked_length(range, concrete, &handle)? {
                    quote!(Truth::truth(&#length))
                } else {
                    discard(&handle, quote!(true))
                };
                Ok((test, RustType::Bool))
            },
        )?;
        Ok(value)
    }

    // Emit the truth of a `range` or a dict view, which has no representation of
    // its own, or return `None` for any other expression.
    pub(super) fn iterable_truth(&mut self, expr: &Expr) -> Result<Option<TokenStream>> {
        Ok(match self.form(expr) {
            Form::Range(call) => {
                let (operands, start, end, step) = self.range_parts(call)?;
                let test = quote!(rt::range_truth(&#start, &#end, #step));
                Some(operands.value(test))
            }
            Form::View(dict, _) => {
                let (dict, _) = self.borrowed(dict)?;
                Some(quote!(Truth::truth(&#dict)))
            }
            Form::Generator(_) | Form::Value => None,
        })
    }

    // Emit `len(arg)`.
    pub(super) fn length(&mut self, range: TextRange, arg: &Operand) -> Result<TokenStream> {
        if let Operand::Expr(expr) = arg {
            match self.form(expr) {
                Form::Range(call) => {
                    let (operands, start, end, step) = self.range_parts(call)?;
                    let length = quote!(rt::range_length(#start, #end, #step)?);
                    return Ok(operands.value(length));
                }
                Form::View(dict, _) => {
                    let (dict, _) = self.borrowed(dict)?;
                    return Ok(quote!(#dict.length()));
                }
                Form::Generator(_) | Form::Value => {}
            }
        }
        let declared = self.operand_type(arg)?;
        if declared.receivers().is_some() {
            let object = self.value_operand(arg)?;
            return self.object_length(range, object);
        }
        // Code that suppresses ty's error can pass a value without a length, for
        // which the runtime raises `TypeError`.
        if matches!(
            declared,
            RustType::Optional(_)
                | RustType::None
                | RustType::Bool
                | RustType::Int
                | RustType::F64
                | RustType::Number
                | RustType::Complex
        ) {
            let value = self.tagged_operand(arg)?;
            return Ok(quote!(#value.length()?));
        }
        let (value, ty) = self.borrowed_operand(arg)?;
        Ok(match ty {
            RustType::String => quote!(rt::strings::length(&#value)),
            RustType::Bytes
            | RustType::List
            | RustType::Dict
            | RustType::Tuple
            | RustType::Set
            | RustType::FrozenSet => quote!(#value.length()),
            RustType::Value | RustType::Union(_) => quote!(#value.length()?),
            _ => {
                return Err(Unsupported::operation(
                    &TextRange::empty(arg.start()),
                    "`len` of a value that has no length",
                ));
            }
        })
    }

    // The length of the object that `object` evaluates to. A class without a
    // `__len__` raises `TypeError`.
    fn object_length(&mut self, range: TextRange, (object, ty): Typed) -> Result<TokenStream> {
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has a `__len__` to call")
        };
        let (value, _) = self.dispatch(
            range.start(),
            &object,
            receivers,
            |scope, concrete, handle| {
                let length = if let Some(length) = scope.checked_length(range, concrete, &handle)? {
                    length
                } else {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    quote!(rt::object::no_length::<PyInt>(#name)?)
                };
                Ok((length, RustType::Int))
            },
        )?;
        Ok(value)
    }

    // Call the `__len__` of the class `concrete` and check the length, or return
    // `None` for a class without one.
    fn checked_length(
        &mut self,
        range: TextRange,
        concrete: usize,
        handle: &TokenStream,
    ) -> Result<Option<TokenStream>> {
        let length = self.method_result(
            range,
            Dunder::Len,
            concrete,
            handle,
            Vec::new(),
            RustType::Int,
        )?;
        Ok(length.map(|length| quote!(rt::object::sized(#length)?)))
    }

    // Emit `needle in haystack`. Python evaluates the needle first.
    pub(super) fn membership(
        &mut self,
        range: TextRange,
        needle: &Operand,
        haystack: &Operand,
    ) -> Result<TokenStream> {
        if let Operand::Expr(expr) = haystack
            && (!matches!(self.form(expr), Form::Value)
                || self.ty(*expr).is_ok_and(|ty| ty == RustType::Generator))
        {
            return self.iterated_membership(needle, expr);
        }
        let ty = self.operand_type(haystack)?;
        if let Some(searched) = self.searched_objects(haystack, ty) {
            let needle = self.value_operand(needle)?;
            let haystack = self.value_operand(haystack)?;
            // `self` can have a type narrower than ty gives it.
            let receivers = haystack.1.receivers().unwrap_or(searched);
            return self.object_membership(range, needle, haystack, receivers);
        }
        if ty == RustType::String {
            let needle = self.string_operand(needle)?;
            let haystack = self.string_operand(haystack)?;
            return Ok(quote!(rt::strings::contains(&#needle, &#haystack)));
        }
        if !matches!(
            ty,
            RustType::Bytes | RustType::List | RustType::Dict | RustType::Tuple | RustType::Value
        ) && !ty.is_set()
        {
            return Err(Unsupported::operation(
                &range,
                "`in` on a value that is not a container",
            ));
        }
        let needle = self.boxed_operand(needle)?;
        // Reading a local in place has no side effects, so it can follow the
        // needle directly. Unwrapping or unboxing it can fail, so it cannot.
        if let Operand::Held((haystack, _), _) = haystack {
            return Ok(quote!(#haystack.contains(&#needle)?));
        }
        if let Operand::Expr(Expr::Name(name)) = haystack {
            let (haystack, _) = self.read(name, false)?;
            if self
                .stored(name)
                .is_some_and(|(place, _)| self.ownership.same_place(&place, &haystack))
            {
                return Ok(quote!(#haystack.contains(&#needle)?));
            }
        }
        let (haystack, _) = self.value_operand(haystack)?;
        let mut sequence = Sequence::default();
        let needle = sequence.bind("needle", needle);
        Ok(sequence.value(quote!(#haystack.contains(&#needle)?)))
    }

    // Emit a membership test in a `range`, a dict view or a generator, which
    // has no representation with a test of its own.
    fn iterated_membership(&mut self, needle: &Operand, haystack: &Expr) -> Result<TokenStream> {
        let mut sequence = Sequence::default();
        let needle = sequence.bind("needle", self.boxed_operand(needle)?);
        if let Form::Range(call) = self.form(haystack) {
            let (operands, start, end, step) = self.range_parts(call)?;
            sequence.append(operands);
            let test = quote!(rt::range_contains(#start, #end, #step, &#needle)?);
            return Ok(sequence.value(test));
        }
        let iterated = self.iterated(haystack)?;
        let place = sequence.bind("haystack", iterated.held());
        let test = match iterated.kind {
            iteration::Kind::View("keys") => quote!(#place.contains(&#needle)?),
            iteration::Kind::View("items") => quote!(#place.contains_item(&#needle)?),
            kind => {
                let Some(pass) = self.pass(kind, place)? else {
                    return Err(Unsupported::operation(
                        &TextRange::empty(haystack.start()),
                        "`in` on a value that is not a container",
                    ));
                };
                let values = pass.values();
                quote!(rt::object::search(#values, &#needle)?)
            }
        };
        Ok(sequence.value(test))
    }

    // Emit a membership test in a haystack that can be an object of `receivers`,
    // or in a tagged one a value of another type.
    fn object_membership(
        &mut self,
        range: TextRange,
        (needle, needle_ty): Typed,
        (haystack, haystack_ty): Typed,
        receivers: Receivers,
    ) -> Result<TokenStream> {
        let mut sequence = Sequence::default();
        let needle = (sequence.bind("needle", needle), needle_ty);
        let haystack = sequence.bind("haystack", haystack);
        let test = self.object_contains(range, &needle, &haystack, receivers)?;
        if haystack_ty != RustType::Value {
            return Ok(sequence.value(test));
        }
        let needle = expr::boxed(needle);
        Ok(sequence.value(quote! {
            if let Value::Object(_) = &#haystack {
                #test
            } else {
                #haystack.contains(&#needle)?
            }
        }))
    }

    // Test whether the variable `needle` is in the object that the variable
    // `haystack` holds: its class's `__contains__` receives the needle, or a
    // class without one is searched by iteration.
    fn object_contains(
        &mut self,
        range: TextRange,
        (needle, needle_ty): &Typed,
        haystack: &TokenStream,
        receivers: Receivers,
    ) -> Result<TokenStream> {
        let (test, _) = self.dispatch(
            range.start(),
            haystack,
            receivers,
            |scope, concrete, handle| {
                scope.check_searched(range, concrete)?;
                let argument = (needle.clone(), *needle_ty);
                let defined = scope.method_result(
                    range,
                    Dunder::Contains,
                    concrete,
                    &handle,
                    vec![argument.clone()],
                    RustType::Bool,
                )?;
                let test = defined.unwrap_or_else(|| {
                    let needle = expr::boxed(argument);
                    quote!(rt::object::contains(Value::from(#handle.clone()), &#needle)?)
                });
                Ok((test, RustType::Bool))
            },
        )?;
        Ok(test)
    }

    // Reject a `__contains__` that borrows a function as its needle, because `in`
    // passes a stored one. Only the signature tells, which the body can widen.
    fn check_searched(&mut self, range: TextRange, concrete: usize) -> Result<()> {
        let dunder = Dunder::Contains;
        let Some((owner, _)) = self.classes.defined(concrete, dunder) else {
            return Ok(());
        };
        let borrows = self
            .method_signature(owner, concrete, dunder.into(), Role::Method)
            .is_some_and(|sig| matches!(sig.params.get(1), Some(RustType::Callable(_))));
        if !borrows {
            return Ok(());
        }
        let name = self.classes.entries[concrete].statement.name.as_str();
        Err(Unsupported::operation(
            &range,
            format!("`in` that passes a function to `{name}.__contains__`"),
        ))
    }

    // The classes of the objects that a haystack can be, also as members of a
    // union with other types.
    fn searched_objects(&self, haystack: &Operand, ty: RustType) -> Option<Receivers> {
        if ty != RustType::Value {
            return ty.receivers();
        }
        let (Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr)) = haystack
        else {
            return None;
        };
        let members = rust_type::elements(self.model.db(), expr.inferred_type(&self.model)?);
        let classes: Vec<_> = members
            .into_iter()
            .filter_map(|member| match self.rust_type(member) {
                Ok(RustType::Object(class)) => Some(class),
                _ => None,
            })
            .collect();
        if classes.is_empty() {
            return None;
        }
        Some(match rust_type::of_classes(classes) {
            RustType::Object(class) => Receivers::Union(Union::intern(vec![class])),
            RustType::Union(union) => Receivers::Union(union),
            _ => unreachable!("classes make an object or a union"),
        })
    }

    // Call the method `dunder` of an object of the class `concrete` and convert
    // its result to `ty`, or return `None` for a class without the method.
    fn method_result(
        &mut self,
        range: TextRange,
        dunder: Dunder,
        concrete: usize,
        handle: &TokenStream,
        arguments: Vec<Typed>,
        ty: RustType,
    ) -> Result<Option<TokenStream>> {
        if self.classes.defined(concrete, dunder).is_none() {
            return Ok(None);
        }
        let result = match self.method_call(range, dunder, concrete, handle, arguments)? {
            Some(called) => self.converted(called, ty, range.start())?,
            None => self.undeclared_class(&range, ty)?.0,
        };
        Ok(Some(result))
    }

    // The class of the object that `sub` indexes, or `None` when the container
    // is not an object.
    pub(super) fn item_class(&self, sub: &ExprSubscript) -> Option<Receivers> {
        self.ty(sub.value.as_ref()).ok()?.receivers()
    }

    // Read `object[key]`, which evaluates the object, then the key. The class's
    // `__getitem__` receives the key unchanged.
    pub(super) fn object_item(&mut self, sub: &ExprSubscript, inferred: RustType) -> Result<Typed> {
        let (container, receivers) = self.object_receivers(&sub.value)?;
        let (key, key_ty) = self.expr(&sub.slice)?;
        let (value, ty) =
            self.object_get(sub.range(), receivers, &(quote!(key), key_ty), inferred)?;
        let mut sequence = Sequence::default();
        hold_item(&mut sequence, &container, key);
        Ok((sequence.block(value), ty))
    }

    // Emit `object[key] = value`. Python evaluates the value, then the object,
    // then the key.
    pub(super) fn object_item_store(
        &mut self,
        sub: &ExprSubscript,
        (value, ty): Typed,
    ) -> Result<()> {
        let (container, receivers) = self.object_receivers(&sub.value)?;
        let (key, key_ty) = self.expr(&sub.slice)?;
        let update = self.object_update(
            sub.range(),
            receivers,
            Dunder::SetItem,
            "item assignment",
            &[(quote!(key), key_ty), (quote!(value), ty)],
        )?;
        let mut sequence = Sequence::default();
        sequence.bind("value", value);
        hold_item(&mut sequence, &container, key);
        self.push(sequence.block(update));
        Ok(())
    }

    // Emit `del object[key]`, which evaluates the object, then the key.
    pub(super) fn object_item_delete(&mut self, sub: &ExprSubscript) -> Result<()> {
        let (container, receivers) = self.object_receivers(&sub.value)?;
        let (key, key_ty) = self.expr(&sub.slice)?;
        let update = self.object_update(
            sub.range(),
            receivers,
            Dunder::DelItem,
            "item deletion",
            &[(quote!(key), key_ty)],
        )?;
        let mut sequence = Sequence::default();
        hold_item(&mut sequence, &container, key);
        self.push(sequence.block(update));
        Ok(())
    }

    // Emit `object[key] op= value`. Python evaluates the object and key once,
    // gets the item, evaluates the value, and stores the result; a raised
    // exception leaves the item unchanged.
    pub(super) fn augment_object_item(
        &mut self,
        assign: &StmtAugAssign,
        sub: &ExprSubscript,
    ) -> Result<()> {
        let range = sub.range();
        let (container, receivers) = self.object_receivers(&sub.value)?;
        let (key, key_ty) = self.expr(&sub.slice)?;
        let inferred = self.ty(assign.target.as_ref())?;
        let left = self.object_get(range, receivers, &(quote!(key.clone()), key_ty), inferred)?;
        let right = self.augmented_right(&assign.value, assign.op, left.1)?;
        let (value, ty) =
            self.augmented([&assign.target, &assign.value], left, assign.op, right)?;
        let update = self.object_update(
            range,
            receivers,
            Dunder::SetItem,
            "item assignment",
            &[(quote!(key), key_ty), (quote!(value), ty)],
        )?;
        let mut sequence = Sequence::default();
        hold_item(&mut sequence, &container, key);
        sequence.bind("value", value);
        self.push(sequence.block(update));
        Ok(())
    }

    // Call the class's `__getitem__` on the object bound to `target`, with the
    // key. A class without one raises `TypeError`.
    pub(super) fn object_get(
        &mut self,
        range: TextRange,
        receivers: Receivers,
        key: &Typed,
        inferred: RustType,
    ) -> Result<Typed> {
        // A method can return a `bool` for an `int`, so it holds the wider type.
        let inferred = functions::boundary(inferred);
        self.dispatch(
            range.start(),
            &quote!(target),
            receivers,
            |scope, concrete, handle| {
                if scope.classes.defined(concrete, Dunder::GetItem).is_none() {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    let code = quote!(rt::object::no_item::<#inferred>(#name, "item access")?);
                    return Ok((code, inferred));
                }
                let Some(called) = scope.method_call(
                    range,
                    Dunder::GetItem,
                    concrete,
                    &handle,
                    vec![key.clone()],
                )?
                else {
                    return scope.undeclared_class(&range, inferred);
                };
                let called = expr::specialized(called, RustType::Value, inferred);
                Ok((scope.converted(called, inferred, range.start())?, inferred))
            },
        )
    }

    // Report whether `ty` is an object of a class that defines `__index__`, as
    // every class of a union must.
    pub(super) fn has_index(&self, ty: RustType) -> bool {
        match ty.receivers() {
            Some(Receivers::Class(class)) => {
                self.classes.defined(class.index, Dunder::Index).is_some()
            }
            Some(receivers @ Receivers::Union(_)) => self
                .program
                .classes
                .concrete(receivers)
                .into_iter()
                .all(|class| self.classes.defined(class, Dunder::Index).is_some()),
            None => false,
        }
    }

    // Report whether a value of type `ty` can be an object, which `object_index`
    // or `optional_index` converts where the program needs an integer. The
    // values of any other type convert without a call.
    pub(super) fn converts_index(&self, ty: RustType) -> bool {
        match ty {
            RustType::Value => self.defines(Dunder::Index),
            RustType::Optional(inner) => inner.receivers().is_some(),
            _ => ty.receivers().is_some(),
        }
    }

    // As `object_index`, for a bound that `None` leaves open.
    pub(super) fn optional_index(
        &mut self,
        range: TextRange,
        (code, ty): Typed,
    ) -> Result<TokenStream> {
        if ty.receivers().is_some() {
            let index = self.object_index(range, (code, ty))?;
            return Ok(quote!(Some(#index)));
        }
        let value = expr::boxed((code, ty));
        Ok(quote!(#value.optional_index()?))
    }

    // Convert an object to the integer that an index, a slice bound or a
    // repeat count takes, by calling its `__index__`. A class without one
    // raises `TypeError`. The runtime tells an object from an `int` in a value
    // that can be either.
    pub(super) fn object_index(
        &mut self,
        range: TextRange,
        (code, ty): Typed,
    ) -> Result<TokenStream> {
        let Some(receivers) = ty.receivers() else {
            let value = expr::boxed((code, ty));
            return Ok(quote!(#value.index()?));
        };
        let (value, _) = self.dispatch(
            range.start(),
            &code,
            receivers,
            |scope, concrete, handle| {
                if scope.classes.defined(concrete, Dunder::Index).is_none() {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    let code = quote!(rt::object::no_index::<PyInt>(#name)?);
                    return Ok((code, RustType::Int));
                }
                let Some(called) =
                    scope.method_call(range, Dunder::Index, concrete, &handle, Vec::new())?
                else {
                    return scope.undeclared_class(&range, RustType::Int);
                };
                // A method annotated `int` can return a `bool`, which converts too.
                let number = scope.converted(called, RustType::Number, range.start())?;
                Ok((quote!(#number.integer()?), RustType::Int))
            },
        )?;
        Ok(value)
    }

    // Emit the iterator of a loop, comprehension or generator expression over an
    // object: its class's `__iter__`, which a generator serves as it is. An
    // iterator that is an object yields items through its `__next__`, and
    // `StopIteration` ends them.
    pub(super) fn object_items(
        &mut self,
        range: TextRange,
        (code, ty): Typed,
    ) -> Result<TokenStream> {
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has an `__iter__` to call")
        };
        if !self.iterators_agree(receivers) {
            let value = expr::boxed((code, ty));
            return Ok(quote!(rt::object::iterate(#value)?));
        }
        let (iterator, iterator_ty) = self.object_iterator(range, (code, ty))?;
        if iterator_ty == RustType::Generator {
            return Ok(quote!({ #iterator }));
        }
        // Validation rejects an `__iter__` that returns anything else.
        let Some(next) = iterator_ty.receivers() else {
            return Ok(self.undeclared_class(&range, RustType::Generator)?.0);
        };
        let (item, item_ty) = self.dispatch(
            range.start(),
            &quote!(iterator),
            next,
            |scope, concrete, handle| {
                let Some(called) =
                    scope.method_call(range, Dunder::Next, concrete, &handle, Vec::new())?
                else {
                    return scope.undeclared_class(&range, RustType::Value);
                };
                Ok(called)
            },
        )?;
        let item = expr::boxed((item, item_ty));
        Ok(quote!({
            let iterator = #iterator;
            rt::object::items(move || Ok(#item))
        }))
    }

    // Call the `__iter__` of an object, which gives its iterator: a generator,
    // or an object with a `__next__`. Every class of the object's family must
    // return the same type, which one emitted call needs.
    pub(super) fn object_iterator(&mut self, range: TextRange, (code, ty): Typed) -> Result<Typed> {
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has an `__iter__` to call")
        };
        if !self.iterators_agree(receivers) {
            return Err(Unsupported::operation(
                &range,
                "`iter` of an object whose classes return different iterators from `__iter__`",
            ));
        }
        self.dispatch(
            range.start(),
            &code,
            receivers,
            |scope, concrete, handle| {
                let Some(called) =
                    scope.method_call(range, Dunder::Iter, concrete, &handle, Vec::new())?
                else {
                    return scope.undeclared_class(&range, RustType::Generator);
                };
                Ok(called)
            },
        )
    }

    // Call the `__next__` of an iterator object, which lets its exceptions
    // through, and convert its result to `inferred`.
    pub(super) fn object_next(
        &mut self,
        range: TextRange,
        (code, ty): Typed,
        inferred: RustType,
    ) -> Result<Typed> {
        let result = functions::boundary(inferred);
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has a `__next__` to call")
        };
        self.dispatch(
            range.start(),
            &code,
            receivers,
            |scope, concrete, handle| {
                let Some(called) =
                    scope.method_call(range, Dunder::Next, concrete, &handle, Vec::new())?
                else {
                    return scope.undeclared_class(&range, result);
                };
                Ok((scope.converted(called, result, range.start())?, result))
            },
        )
    }

    // Call the `__enter__` of the manager at `object`, which gives the value
    // that a `with` statement binds. Its type is `Value`, since the managers of a
    // family can enter with values of different types.
    pub(super) fn object_enter(&mut self, range: TextRange, (code, ty): Typed) -> Result<Typed> {
        let result = RustType::Value;
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has an `__enter__` to call")
        };
        self.dispatch(
            range.start(),
            &code,
            receivers,
            |scope, concrete, handle| {
                let Some(called) =
                    scope.method_call(range, Dunder::Enter, concrete, &handle, Vec::new())?
                else {
                    return scope.undeclared_class(&range, result);
                };
                Ok((scope.converted(called, result, range.start())?, result))
            },
        )
    }

    // Call the `__exit__` of the manager at `object` with `arguments`, and
    // give whether it suppresses an exception: its result is `True` only when
    // it returns `True`, and `False` when it returns `None`.
    pub(super) fn object_exit(
        &mut self,
        range: TextRange,
        (code, ty): Typed,
        arguments: &[Typed],
    ) -> Result<Typed> {
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has an `__exit__` to call")
        };
        self.dispatch(
            range.start(),
            &code,
            receivers,
            |scope, concrete, handle| {
                let Some(called) = scope.method_call(
                    range,
                    Dunder::Exit,
                    concrete,
                    &handle,
                    arguments.to_vec(),
                )?
                else {
                    return scope.undeclared_class(&range, RustType::Bool);
                };
                let suppresses = if called.1 == RustType::None {
                    discard(&called.0, quote!(false))
                } else {
                    scope.converted(called, RustType::Bool, range.start())?
                };
                Ok((suppresses, RustType::Bool))
            },
        )
    }

    // Report whether every class of `receivers` returns the same iterator type
    // from `__iter__`, so that one emitted call serves all of them.
    fn iterators_agree(&mut self, receivers: Receivers) -> bool {
        self.returned(receivers, Dunder::Iter)
            .is_some_and(|types| types.windows(2).all(|pair| pair[0] == pair[1]))
    }

    // Report whether one emitted call of `__reversed__` serves every class of
    // `receivers`. A generator and an iterator object share no type.
    pub(super) fn reverses_directly(&mut self, receivers: Receivers) -> bool {
        self.returned(receivers, Dunder::Reversed)
            .is_some_and(|types| {
                let generator = |ty: &RustType| *ty == RustType::Generator;
                types.iter().all(generator) || !types.iter().any(generator)
            })
    }

    // The type that `dunder` returns in each class of `receivers`, or `None`
    // when a class lacks the method.
    fn returned(&mut self, receivers: Receivers, dunder: Dunder) -> Option<Vec<RustType>> {
        self.program
            .classes
            .concrete(receivers)
            .into_iter()
            .map(|concrete| {
                let (owner, _) = self.classes.defined(concrete, dunder)?;
                self.method_signature(owner, concrete, &dunder.to_string(), Role::Method)
                    .map(|sig| sig.returns)
            })
            .collect()
    }

    // Report whether the program has a class that defines `__format__`, so that
    // an f-string field of an object or of a dynamic value calls it.
    pub(super) fn program_defines_format(&self) -> bool {
        (0..self.classes.entries.len())
            .any(|class| self.classes.defined(class, Dunder::Format).is_some())
    }

    // Emit `int(object)`, which calls the class's `__int__`, else its `__index__`.
    // A class with neither raises `TypeError`.
    pub(super) fn object_int(&mut self, range: TextRange, (code, ty): Typed) -> Result<Typed> {
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has a conversion to call")
        };
        let (value, _) = self.dispatch(
            range.start(),
            &code,
            receivers,
            |scope, concrete, handle| {
                if scope.classes.defined(concrete, Dunder::Int).is_some() {
                    let Some(called) =
                        scope.method_call(range, Dunder::Int, concrete, &handle, Vec::new())?
                    else {
                        return scope.undeclared_class(&range, RustType::Int);
                    };
                    let number = scope.converted(called, RustType::Int, range.start())?;
                    return Ok((number, RustType::Int));
                }
                if scope.classes.defined(concrete, Dunder::Index).is_some() {
                    let Some(called) =
                        scope.method_call(range, Dunder::Index, concrete, &handle, Vec::new())?
                    else {
                        return scope.undeclared_class(&range, RustType::Int);
                    };
                    let number = scope.converted(called, RustType::Number, range.start())?;
                    return Ok((quote!(#number.integer()?), RustType::Int));
                }
                let name = scope.classes.entries[concrete].statement.name.as_str();
                Ok((quote!(rt::object::no_int::<PyInt>(#name)?), RustType::Int))
            },
        )?;
        Ok((value, RustType::Int))
    }

    // Emit `float(object)`, which calls the class's `__float__`, else its
    // `__index__`, whose integer converts to a float. A class with neither
    // raises `TypeError`.
    pub(super) fn object_float(&mut self, range: TextRange, (code, ty): Typed) -> Result<Typed> {
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has a conversion to call")
        };
        let (value, _) = self.dispatch(
            range.start(),
            &code,
            receivers,
            |scope, concrete, handle| {
                if scope.classes.defined(concrete, Dunder::Float).is_some() {
                    let Some(called) =
                        scope.method_call(range, Dunder::Float, concrete, &handle, Vec::new())?
                    else {
                        return scope.undeclared_class(&range, RustType::Number);
                    };
                    let number = scope.converted(called, RustType::Number, range.start())?;
                    return Ok((quote!(rt::object::float_result(#number)?), RustType::Number));
                }
                if scope.classes.defined(concrete, Dunder::Index).is_some() {
                    let Some(called) =
                        scope.method_call(range, Dunder::Index, concrete, &handle, Vec::new())?
                    else {
                        return scope.undeclared_class(&range, RustType::Number);
                    };
                    let number = scope.converted(called, RustType::Number, range.start())?;
                    return Ok((quote!(PyNumber::Float(#number.float()?)), RustType::Number));
                }
                let name = scope.classes.entries[concrete].statement.name.as_str();
                Ok((
                    quote!(rt::object::no_float::<PyNumber>(#name)?),
                    RustType::Number,
                ))
            },
        )?;
        Ok((value, RustType::Number))
    }

    // Evaluate both arguments of `complex(real, imaginary)`, then convert each
    // object among them, with statements that bind `real` and `imaginary`.
    pub(super) fn object_parts(
        &mut self,
        range: TextRange,
        real: &Operand,
        imaginary: &Operand,
    ) -> Result<(TokenStream, TokenStream)> {
        let (a, b) = (self.value_operand(real)?, self.value_operand(imaginary)?);
        let mut part = |name: TokenStream, ty: RustType| {
            if ty.receivers().is_some() {
                Ok(self.object_float(range, (name, ty))?.0)
            } else {
                self.converted((name, ty), RustType::Number, range.start())
            }
        };
        let (real, imaginary) = (part(quote!(real), a.1)?, part(quote!(imaginary), b.1)?);
        let (a, b) = (a.0, b.0);
        Ok((
            quote!(let (real, imaginary) = (#a, #b);),
            quote!(let (real, imaginary) = (#real, #imaginary);),
        ))
    }

    // Emit `round(object)` or `round(object, digits)`, which calls the class's
    // `__round__` with the digits that are given. Digits of `None` count as
    // omitted, and the gate rejects digits that can be either. The result has
    // the type that `inferred` gives the call. ty rejects a class without
    // `__round__`.
    pub(super) fn object_round(
        &mut self,
        range: TextRange,
        (code, ty): Typed,
        digits: Option<&Typed>,
        inferred: RustType,
    ) -> Result<Typed> {
        let result = functions::boundary(inferred);
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has a `__round__` to call")
        };
        let (omitted, given) = match digits {
            Some((digits, RustType::None)) => (Some(digits), None),
            given => (None, given),
        };
        // Digits of `None` can have side effects, which come after the object's.
        let object = if omitted.is_some() {
            quote!(object)
        } else {
            code.clone()
        };
        let (rounded, _) = self.dispatch(
            range.start(),
            &object,
            receivers,
            |scope, concrete, handle| {
                let arguments = given.cloned().into_iter().collect();
                let Some(called) =
                    scope.method_call(range, Dunder::Round, concrete, &handle, arguments)?
                else {
                    return scope.undeclared_class(&range, result);
                };
                Ok((scope.converted(called, result, range.start())?, result))
            },
        )?;
        let rounded = match omitted {
            Some(digits) => {
                let rounded = discard(digits, rounded);
                quote!({ let object = #code; #rounded })
            }
            None => rounded,
        };
        Ok((rounded, result))
    }

    // The statement that calls the class's `dunder` on the object bound to
    // `target`, with `arguments`. Python ignores its result. A class without
    // the method raises `TypeError`.
    fn object_update(
        &mut self,
        range: TextRange,
        receivers: Receivers,
        dunder: Dunder,
        operation: &str,
        arguments: &[Typed],
    ) -> Result<TokenStream> {
        let (update, _) = self.dispatch(
            range.start(),
            &quote!(target),
            receivers,
            |scope, concrete, handle| {
                if scope.classes.defined(concrete, dunder).is_none() {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    let code = quote!({ rt::object::no_item::<()>(#name, #operation)?; });
                    return Ok((code, RustType::None));
                }
                let Some((called, _)) =
                    scope.method_call(range, dunder, concrete, &handle, arguments.to_vec())?
                else {
                    return scope.undeclared_class(&range, RustType::None);
                };
                Ok((quote!({ let _ = #called; }), RustType::None))
            },
        )?;
        Ok(update)
    }

    // Call the method `dunder` that objects of the class `concrete` run on the
    // object at `receiver`, or return `None` when its copy is not declared.
    pub(super) fn method_call(
        &mut self,
        range: TextRange,
        dunder: Dunder,
        concrete: usize,
        receiver: &TokenStream,
        arguments: Vec<Typed>,
    ) -> Result<Option<Typed>> {
        let Some((owner, _)) = self.classes.defined(concrete, dunder) else {
            return Ok(None);
        };
        let name: &str = dunder.into();
        let Some(sig) = self.method_signature(owner, concrete, name, Role::Method) else {
            return Ok(None);
        };
        // Arguments beyond the named parameters go into the `*args` tuple.
        let variadic = sig.variadic(Kind::Variadic);
        let fixed = variadic.map_or(sig.params.len() - 1, |index| index - 1);
        let mut positional = arguments;
        let rest = positional.split_off(fixed.min(positional.len()));
        let mut arguments: Vec<Typed> = positional
            .into_iter()
            .zip(&sig.params[1..])
            .map(|(value, &param)| expr::specialized(value, RustType::Value, param))
            .collect();
        if variadic.is_some() {
            let items: Vec<TokenStream> = rest.into_iter().map(expr::boxed).collect();
            arguments.push((quote!(PyTuple::new(vec![#(#items),*])), RustType::Tuple));
        }
        self.accessor(range.start(), sig, receiver, concrete, arguments)
            .map(Some)
    }
}

// Evaluate the object that an item belongs to, then the key.
fn hold_item(sequence: &mut Sequence, container: &TokenStream, key: TokenStream) {
    sequence.bind("target", quote!(#container.clone()));
    sequence.bind("key", key);
}
