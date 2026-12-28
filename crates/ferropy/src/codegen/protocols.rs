//! Calls of the methods that a protocol of Python runs on an object of a class
//! of the program: `__bool__` and `__len__` for truth, `len` and `bool`, and
//! `__contains__` for `in`. Each method takes the object as its receiver, as
//! [`operators`](super::operators) does.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_text_size::TextRange;

use super::{
    Emitter,
    expr::{Typed, discard},
};
use crate::{
    analysis::{classes::Role, dunder::Dunder},
    rust_type::{Class, RustType},
};

// Report whether a value of `ty` can hold an object whose methods can raise.
fn fallible(ty: RustType) -> bool {
    match ty {
        RustType::Value | RustType::Exception => true,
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
            RustType::Object(class) if self.family_defines_truth(class.index) => {
                self.object_truth(range, code, class)?
            }
            RustType::Optional(&RustType::Object(class))
                if self.family_defines_truth(class.index) =>
            {
                let test = self.object_truth(range, &quote!(object), class)?;
                quote!(match &#code { Some(object) => #test, None => false })
            }
            _ if fallible(ty) && self.program_defines_truth() => {
                quote!(TryTruth::try_truth(&#code)?)
            }
            _ => quote!(Truth::truth(&#code)),
        })
    }

    // Report whether the class at `index` or one of its subclasses defines
    // `__bool__` or `__len__`.
    fn family_defines_truth(&self, index: usize) -> bool {
        self.program
            .classes
            .family(index)
            .any(|class| self.defines_truth(class))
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
        class: &'static Class,
    ) -> Result<TokenStream> {
        let (value, _) =
            self.dispatch(range.start(), object, class, |scope, concrete, handle| {
                let test = if scope.classes.defined(concrete, Dunder::Bool).is_some() {
                    let Some(called) =
                        scope.method_call(range, Dunder::Bool, concrete, &handle, None)?
                    else {
                        return scope.undeclared_class(&range, RustType::Bool);
                    };
                    scope.converted(called, RustType::Bool, range.start())?
                } else if scope.classes.defined(concrete, Dunder::Len).is_some() {
                    let Some(called) =
                        scope.method_call(range, Dunder::Len, concrete, &handle, None)?
                    else {
                        return scope.undeclared_class(&range, RustType::Bool);
                    };
                    let length = scope.converted(called, RustType::Int, range.start())?;
                    quote!(Truth::truth(&rt::object::sized(#length)?))
                } else {
                    discard(&handle, quote!(true))
                };
                Ok((test, RustType::Bool))
            })?;
        Ok(value)
    }

    // Emit `len(object)`, which calls the class's `__len__` and checks the
    // length. A class without one raises `TypeError`.
    pub(super) fn object_len(&mut self, range: TextRange, (code, ty): Typed) -> Result<Typed> {
        let RustType::Object(class) = ty else {
            unreachable!("only an object has a `__len__` to call")
        };
        let (value, _) =
            self.dispatch(range.start(), &code, class, |scope, concrete, handle| {
                if scope.classes.defined(concrete, Dunder::Len).is_none() {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    let code = quote!(rt::object::no_length::<PyInt>(#name)?);
                    return Ok((code, RustType::Int));
                }
                let Some(called) =
                    scope.method_call(range, Dunder::Len, concrete, &handle, None)?
                else {
                    return scope.undeclared_class(&range, RustType::Int);
                };
                let length = scope.converted(called, RustType::Int, range.start())?;
                Ok((quote!(rt::object::sized(#length)?), RustType::Int))
            })?;
        Ok((value, RustType::Int))
    }

    // Emit `needle in haystack` where the haystack is an object: its class's
    // `__contains__` receives the needle. The needle is evaluated first.
    pub(super) fn object_contains(
        &mut self,
        range: TextRange,
        needle: Typed,
        haystack: Typed,
        class: &'static Class,
    ) -> Result<TokenStream> {
        let (needle_code, needle_ty) = needle;
        let (haystack_code, _) = haystack;
        let (value, _) = self.dispatch(
            range.start(),
            &quote!(haystack),
            class,
            |scope, concrete, handle| {
                let argument = (quote!(needle), needle_ty);
                let Some(called) = scope.method_call(
                    range,
                    Dunder::Contains,
                    concrete,
                    &handle,
                    Some(argument),
                )?
                else {
                    return scope.undeclared_class(&range, RustType::Bool);
                };
                Ok((
                    scope.converted(called, RustType::Bool, range.start())?,
                    RustType::Bool,
                ))
            },
        )?;
        Ok(quote!({ let needle = #needle_code; let haystack = #haystack_code; #value }))
    }

    // Call the method `dunder` that objects of the class `concrete` run on the
    // object at `receiver`, or return `None` when its copy is not declared.
    fn method_call(
        &mut self,
        range: TextRange,
        dunder: Dunder,
        concrete: usize,
        receiver: &TokenStream,
        argument: Option<Typed>,
    ) -> Result<Option<Typed>> {
        let Some((owner, _)) = self.classes.defined(concrete, dunder) else {
            return Ok(None);
        };
        let name: &str = dunder.into();
        let Some(sig) = self.method_signature(owner, concrete, name, Role::Method) else {
            return Ok(None);
        };
        self.accessor(range.start(), sig, receiver, concrete, argument)
            .map(Some)
    }
}
