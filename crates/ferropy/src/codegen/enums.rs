//! Emit the members of the classes that inherit from `enum.Enum`, and what
//! such a class does as a container of them.

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, ExprSubscript, Stmt};
use ruff_text_size::Ranged;
use ty_python_semantic::types::Type;

use super::{
    Emitter, Shared, Unsupported, classes,
    classes::ClassGuard,
    expr::{self, Typed},
    stmt,
    unpacking::unpacks,
};
use crate::{
    analysis::{
        aliases::InferredType,
        classes::Classes,
        dunder::Dunder,
        enums::{Enumeration, Given},
    },
    rust_type::{Class, RustType},
};

// A call through a value that `EnumType.__call__` can take in its own way.
pub(super) const HELD_CALL: &str =
    "calling a value that can be an enum with anything but one positional argument";

impl<'a, 'db> Emitter<'a, 'db> {
    // The enumeration that `expr` gives the class of. No class inherits from an
    // enumeration with members, so a value of the type is that class.
    fn enumeration_class(&self, expr: &Expr) -> Option<usize> {
        let ty = expr.inferred_type(&self.model)?;
        let (class, true) = self.classes.exact(&self.model, ty, self.class)? else {
            return None;
        };
        let enumeration = &self.classes.entries[class].enumeration;
        enumeration.is_some().then_some(class)
    }

    pub(super) fn enumeration(&self, expr: &Expr) -> Option<&'a Enumeration<'a, 'db>> {
        let class = self.enumeration_class(expr)?;
        self.classes.entries[class].enumeration.as_ref()
    }

    // The type of the members of the class that `expr` gives.
    pub(super) fn member_type(&self, expr: &Expr) -> Option<RustType> {
        let class = self.enumeration_class(expr)?;
        Some(self.program.classes.exact(class))
    }

    // The code that evaluates `expr`, which gives the class of an enumeration.
    fn evaluated_class(&mut self, expr: &Expr) -> Result<TokenStream> {
        if !self.held_class(expr) {
            return match self.class_guard(expr, "reading")? {
                ClassGuard::Declared(guard) => Ok(guard.unwrap_or_default()),
                ClassGuard::Undeclared => {
                    self.undeclared_class(expr, RustType::Class)?;
                    Ok(TokenStream::new())
                }
            };
        }
        let class = self.inspected(expr)?;
        Ok(quote!(let _ = #class;))
    }

    // The globals that hold the members of `class`.
    fn member_places(&mut self, class: usize) -> Vec<TokenStream> {
        let object = self.program.classes.exact(class);
        let enumeration = self.classes.entries[class].enumeration.as_ref();
        let members = enumeration.into_iter().flat_map(Enumeration::members);
        members
            .map(|member| self.class_value(class, member.name, object).0)
            .collect()
    }

    // A tuple of the members of the class that `expr` gives.
    pub(super) fn enum_members(&mut self, expr: &Expr) -> Result<TokenStream> {
        let class = self
            .enumeration_class(expr)
            .expect("the caller found the class of an enumeration");
        let evaluated = self.evaluated_class(expr)?;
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
    pub(super) fn member_by_name(&mut self, sub: &ExprSubscript) -> Result<Option<Typed>> {
        let Some(class) = self.enumeration_class(&sub.value) else {
            return Ok(None);
        };
        let evaluated = self.evaluated_class(&sub.value)?;
        let object = self.program.classes.exact(class);
        let enumeration = self.classes.entries[class].enumeration.as_ref();
        let variants = enumeration.map_or(&[][..], |found| &found.variants);
        let names: Vec<_> = variants
            .iter()
            .map(|variant| {
                let (name, place) = (
                    variant.name,
                    self.class_value(class, variant.name, object).0,
                );
                quote!((#name, &#place))
            })
            .collect();
        let (key, ty) = self.borrowed(&sub.slice)?;
        let key = self.converted((key, ty), RustType::String, sub.slice.start())?;
        let found = quote!({
            #evaluated
            rt::enumeration::by_name(&[#(#names),*], &#key)?
        });
        Ok(Some((found, object)))
    }

    // Emit `C(value)`.
    pub(super) fn member_by_value(&mut self, call: &ExprCall, class: usize) -> Result<Typed> {
        let ([value], []) = (
            call.arguments.args.as_ref(),
            call.arguments.keywords.as_ref(),
        ) else {
            return Err(Unsupported::planned(
                call,
                "calling an enum with anything but one positional argument",
            ));
        };
        if value.is_starred_expr() {
            return Err(Unsupported::planned(
                call,
                "calling an enum with an unpacked argument",
            ));
        }
        let value = self.boxed(value)?;
        let found = self.found_by_value(class, &quote!(value));
        let object = self.program.classes.exact(class);
        Ok((quote!({ let value = #value; #found }), object))
    }

    // Reject a call of a value that can be the class of an enumeration, unless it
    // passes what every release takes as the value to look up, or nothing.
    pub(super) fn check_enum_call(&self, call: &ExprCall) -> Result<()> {
        let plain = call.arguments.len() <= 1 && call.arguments.keywords.is_empty();
        if plain && !unpacks(call) || !self.may_hold_enum(&call.func) {
            return Ok(());
        }
        Err(Unsupported::planned(call, HELD_CALL))
    }

    // Report whether `function` can give the class of an enumeration. The
    // signature in its type does not tell: a `Callable[..., R]` or `Any` that
    // holds the class converts to any signature. So once code can call an
    // enumeration through a value, only the type of one function, method or other
    // class rules it out.
    pub(super) fn may_hold_enum(&self, function: &Expr) -> bool {
        let mut held = self.shared.constructed.iter();
        held.any(|&class| self.classes.entries[class].enumeration.is_some())
            && match function.inferred_type(&self.model) {
                Some(Type::FunctionLiteral(_) | Type::BoundMethod(_)) => false,
                Some(Type::ClassLiteral(_)) => self.enumeration_class(function).is_some(),
                _ => true,
            }
    }

    // Find the member of `class` with the value in the variable `value`.
    pub(super) fn found_by_value(&mut self, class: usize, value: &TokenStream) -> TokenStream {
        let enumeration = self.classes.entries[class].enumeration.as_ref();
        let variants = enumeration.map_or(&[][..], |found| &found.variants);
        let object = self.program.classes.exact(class);
        let names: Vec<_> = variants
            .iter()
            .map(|variant| self.class_value(class, variant.name, object).0)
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
                Given::Expr(value) => self.ty(value).unwrap_or(RustType::Value),
            })
            .reduce(RustType::join)
            .unwrap_or(RustType::Value)
    }

    // Run the statement `stmt` in the body of `class` if it binds a member of an
    // enumeration, and report whether it does.
    pub(super) fn member_statement(&mut self, class: usize, stmt: &Stmt) -> Result<bool> {
        let Some(enumeration) = &self.classes.entries[class].enumeration else {
            return Ok(false);
        };
        let Stmt::Assign(assign) = stmt else {
            return Ok(false);
        };
        let mut variants = enumeration.variants.iter();
        let Some(variant) =
            variants.find(|variant| assign.targets[0].range() == variant.target.range())
        else {
            return Ok(true);
        };
        let value = match variant.value {
            Given::Expr(value) => self.expr(value)?,
            Given::Auto(value) => {
                let value = i64::try_from(value)?;
                (quote!(PyInt::from(#value)), RustType::Int)
            }
        };
        let object = self.program.classes.exact(class);
        if let Some(first) = variant.alias {
            let first = enumeration.variants[first].name;
            let (place, _) = self.class_value(class, first, object);
            let value = stmt::ungroup(value.0);
            self.push(quote!(let _ = #value;));
            let member = (quote!(rt::Global::get(&#place)), object);
            self.write_class(variant.target, class, variant.name, member)?;
            return Ok(true);
        }
        let ty = self.value_type(class);
        let (value_slot, storage) = self.attribute_storage(class, "value", ty);
        let value = stmt::ungroup(self.converted(value, storage, variant.target.start())?);
        let (name_slot, _) = self.attribute_storage(class, "name", RustType::String);
        let (new, name) = (classes::new(class), variant.name);
        let member = quote!({
            let member = #new;
            member.#name_slot.set(#name.to_owned());
            member.#value_slot.set(#value);
            member
        });
        self.write_class(variant.target, class, variant.name, (member, object))?;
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
