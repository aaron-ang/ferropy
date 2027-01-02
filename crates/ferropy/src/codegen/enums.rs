//! Emit the members of the classes that inherit from `enum.Enum`, and what
//! such a class does as a container of them.

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Emitter, Shared, Unsupported,
    arguments::KeywordArg,
    classes,
    classes::ClassGuard,
    expr::{self, Typed},
    operands::Operand,
    stmt,
};
use ferropy_hir::dunder::Dunder;
use ferropy_hir::metadata::{ClassEnum as Enumeration, ClassTable as Classes};
use ferropy_hir::query::EnumGiven as Given;
use ferropy_hir::rust_type::{Class, RustType};
use ferropy_hir::span::{Span, Spanned};

// A call through a value that `EnumType.__call__` can take in its own way.
pub(super) const HELD_CALL: &str =
    "calling a value that can be an enum with anything but one positional argument";

impl Emitter<'_> {
    // The type of the members of the class that `target` gives.
    pub(super) fn member_type(&self, target: &Operand) -> Option<RustType> {
        let class = self.enumeration_class_operand(target)?;
        Some(self.classes.exact(class))
    }

    // The code that evaluates `target`, which gives the class of an enumeration.
    fn evaluated_class(&mut self, target: &Operand) -> Result<TokenStream> {
        if !self.held_class_operand(target) {
            return match self.class_guard_operand(target, "reading")? {
                ClassGuard::Declared(guard) => Ok(guard.unwrap_or_default()),
                ClassGuard::Undeclared => {
                    self.undeclared_class_operand(target, RustType::Class)?;
                    Ok(TokenStream::new())
                }
            };
        }
        let class = self.inspected_operand(target)?;
        Ok(quote!(let _ = #class;))
    }

    // The globals that hold the members of `class`.
    fn member_places(&mut self, class: usize) -> Vec<TokenStream> {
        let object = self.classes.exact(class);
        let enumeration = self.classes.entries[class].enumeration.as_ref();
        let members = enumeration.into_iter().flat_map(Enumeration::members);
        members
            .map(|member| self.class_value(class, &member.name, object).0)
            .collect()
    }

    // A tuple of the members of the class that `target` gives.
    pub(super) fn enum_members(&mut self, target: &Operand) -> Result<TokenStream> {
        let class = self
            .enumeration_class_operand(target)
            .expect("the caller found the class of an enumeration");
        let evaluated = self.evaluated_class(target)?;
        let members = program_members(self.shared, self.classes.entries[class].module, class);
        Ok(quote!({ #evaluated #members() }))
    }

    // The function that reads the members of `class`, if it is an enumeration.
    pub(super) fn members_function(&mut self, class: usize) -> TokenStream {
        if self.classes.entries[class].enumeration.is_none() {
            return TokenStream::new();
        }
        let members = self.member_places(class);
        let id = members_id(class);
        let visibility = self.shared.visibility(self.module);
        quote! {
            #visibility fn #id() -> PyTuple {
                rt::enumeration::members(&[#(&#members),*])
            }
        }
    }

    // Emit `C["NAME"]`, or return `None` for any other subscript.
    pub(super) fn member_by_name(
        &mut self,
        target: &Operand,
        slice: &Operand,
    ) -> Result<Option<Typed>> {
        let Some(class) = self.enumeration_class_operand(target) else {
            return Ok(None);
        };
        let evaluated = self.evaluated_class(target)?;
        let object = self.classes.exact(class);
        let enumeration = self.classes.entries[class].enumeration.as_ref();
        let variants = enumeration.map_or(&[][..], |found| &found.variants);
        let names: Vec<_> = variants
            .iter()
            .map(|variant| {
                let (name, place) = (
                    variant.name.as_str(),
                    self.class_value(class, &variant.name, object).0,
                );
                quote!((#name, &#place))
            })
            .collect();
        let (key, ty) = self.borrowed_operand(slice)?;
        let key = self.converted((key, ty), RustType::String, slice.start())?;
        let found = quote!({
            #evaluated
            rt::enumeration::by_name(&[#(#names),*], &#key)?
        });
        Ok(Some((found, object)))
    }

    // Emit `C(value)`.
    pub(super) fn member_by_value(
        &mut self,
        call: &impl Spanned,
        args: &[Operand],
        keywords: &[KeywordArg],
        class: usize,
    ) -> Result<Typed> {
        let ([value], []) = (args, keywords) else {
            return Err(Unsupported::planned(
                call,
                "calling an enum with anything but one positional argument",
            ));
        };
        if value.is_starred() {
            return Err(Unsupported::planned(
                call,
                "calling an enum with an unpacked argument",
            ));
        }
        let value = self.boxed_operand(value)?;
        let found = self.found_by_value(class, &quote!(value));
        let object = self.classes.exact(class);
        Ok((quote!({ let value = #value; #found }), object))
    }

    // Reject a call of a value that can be the class of an enumeration, unless it
    // passes what every release takes as the value to look up, or nothing.
    pub(super) fn check_enum_call(
        &self,
        call: &impl Spanned,
        func: &Operand,
        args: &[Operand],
        keywords: &[KeywordArg],
    ) -> Result<()> {
        let plain = args.len() <= 1 && keywords.is_empty();
        let has_unpack = args.iter().any(Operand::is_starred)
            || keywords.iter().any(|keyword| keyword.name.is_none());
        if plain && !has_unpack || !self.may_hold_enum(func) {
            return Ok(());
        }
        Err(Unsupported::planned(call, HELD_CALL))
    }

    // Report whether `function` can give the class of an enumeration. The
    // signature in its type does not tell: a `Callable[..., R]` or `Any` that
    // holds the class converts to any signature. So once code can call an
    // enumeration through a value, only the type of one function, method or other
    // class rules it out.
    pub(super) fn may_hold_enum(&self, function: &Operand) -> bool {
        self.may_hold_enum_operand(function)
    }

    // Find the member of `class` with the value in the variable `value`.
    pub(super) fn found_by_value(&mut self, class: usize, value: &TokenStream) -> TokenStream {
        let enumeration = self.classes.entries[class].enumeration.as_ref();
        let variants = enumeration.map_or(&[][..], |found| &found.variants);
        let object = self.classes.exact(class);
        let names: Vec<_> = variants
            .iter()
            .map(|variant| self.class_value(class, &variant.name, object).0)
            .collect();
        let members = self.member_places(class);
        let read = self.member_attribute(class, "value", &quote!(member));
        let read = expr::boxed(read);
        quote!(rt::enumeration::by_value(
            &[#(&#members),*],
            &[#(&#names),*],
            &#value,
            |member| Ok(#read),
            PYTHON
        )?)
    }

    // The attribute `name` that every member of `class` has, read from the one
    // that `object` borrows.
    fn member_attribute(&mut self, class: usize, name: &str, object: &TokenStream) -> Typed {
        let given = match name {
            "name" => RustType::String,
            _ => self.value_type(class),
        };
        let (slot, ty) = self.attribute_storage(class, name, given);
        let description = classes::description(class);
        (quote!(#object.#slot.get(&#description, #name)?), ty)
    }

    // A type that holds the value of each member of `class`.
    fn value_type(&self, class: usize) -> RustType {
        let enumeration = self.classes.entries[class].enumeration.as_ref();
        let members = enumeration.into_iter().flat_map(Enumeration::members);
        members
            .map(|member| match member.value {
                Given::Auto(_) => RustType::Int,
                // The gate reports a value without a type.
                Given::Expr(value) => self.ty(self.syntax.expr(value)).unwrap_or(RustType::Value),
            })
            .reduce(RustType::join)
            .unwrap_or(RustType::Value)
    }

    // Run the statement `stmt` in the body of `class` if it binds a member of an
    // enumeration, and report whether it does.
    pub(super) fn member_statement(
        &mut self,
        class: usize,
        assign_target: Option<Span>,
    ) -> Result<bool> {
        let Some(enumeration) = &self.classes.entries[class].enumeration else {
            return Ok(false);
        };
        let Some(target_range) = assign_target else {
            return Ok(false);
        };
        let mut variants = enumeration.variants.iter();
        let Some(variant) =
            variants.find(|variant| target_range == self.syntax.name(variant.target).range())
        else {
            return Ok(true);
        };
        let target = self.syntax.name(variant.target);
        let value = match variant.value {
            Given::Expr(value) => self.expr(self.syntax.expr(value))?,
            Given::Auto(value) => {
                let value = i64::try_from(value)?;
                (quote!(PyInt::from(#value)), RustType::Int)
            }
        };
        let object = self.classes.exact(class);
        if let Some(first) = variant.alias {
            let first = enumeration.variants[first].name.as_str();
            let (place, _) = self.class_value(class, first, object);
            let value = stmt::ungroup(value.0);
            self.push(quote!(let _ = #value;));
            let member = (quote!(rt::Global::get(&#place)), object);
            self.write_class(&target, class, &variant.name, member)?;
            return Ok(true);
        }
        let ty = self.value_type(class);
        let (value_slot, storage) = self.attribute_storage(class, "value", ty);
        let value = stmt::ungroup(self.converted(value, storage, target.start())?);
        let (name_slot, _) = self.attribute_storage(class, "name", RustType::String);
        let (new, name) = (classes::new(class), variant.name.as_str());
        let member = quote!({
            let member = #new;
            member.#name_slot.set(#name.to_owned());
            member.#value_slot.set(#value);
            member
        });
        self.write_class(&target, class, &variant.name, (member, object))?;
        Ok(true)
    }

    // The parameters after the object and the body of the method `name` that
    // `Enum` gives `class`.
    pub(super) fn enum_method_body(
        &mut self,
        class: &'static Class,
        name: Dunder,
    ) -> (TokenStream, TokenStream) {
        let label = &class.name;
        let (own, _) = self.member_attribute(class.index, "name", &quote!(object));
        match name {
            Dunder::Repr => {
                let value = self.member_attribute(class.index, "value", &quote!(object));
                let value = expr::boxed(value);
                let text = quote!(rt::enumeration::repr(#label, &#own, &#value));
                (TokenStream::new(), text)
            }
            Dunder::Str => {
                let template = format!("{label}.{{}}");
                (TokenStream::new(), quote!(Ok(format!(#template, #own))))
            }
            _ => (
                quote!(format_spec: &str),
                quote! {
                    let text = Value::from(object.clone()).to_str()?;
                    rt::format::string(&text, format_spec, PYTHON)
                },
            ),
        }
    }
}

// The function that reads the members of `class`, for its description.
pub(super) fn members_path(shared: &Shared, classes: &Classes, class: usize) -> TokenStream {
    let entry = &classes.entries[class];
    if entry.enumeration.is_none() {
        return quote!(None);
    }
    let path = program_members(shared, entry.module, class);
    quote!(Some(#path))
}

fn program_members(shared: &Shared, module: usize, class: usize) -> TokenStream {
    shared.path(module, &members_id(class))
}

fn members_id(class: usize) -> Ident {
    format_ident!("members{class}")
}
