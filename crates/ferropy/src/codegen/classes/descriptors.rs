//! Emit user-defined descriptor protocol operations (`__get__`, `__set__`, `__delete__`).

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;

use super::{description, narrow};
use crate::{
    analysis::dunder::Dunder,
    codegen::{
        Emitter, class_values,
        expr::{self, Typed},
        projection::Consumption,
        stmt,
    },
    hir::{resolve::Descriptor, span::Spanned},
    rust_type::{Class, RustType},
};

impl Emitter<'_, '_> {
    // Read a user-defined descriptor through an instance, respecting Python's
    // descriptor protocol: data descriptors with `__get__` override instance
    // storage; non-data descriptors (and data descriptors without `__get__`)
    // yield to a set instance attribute.
    pub(super) fn read_descriptor_instance(
        &mut self,
        node: &impl Spanned,
        (receiver, class): (&TokenStream, &'static Class),
        name: &str,
        desc: Descriptor,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let desc_ty = self.program.classes.exact(desc.class);
        let (desc_expr, _) =
            self.read_class_value(desc.owner, name, desc_ty, Consumption::Typed)?;
        let fallback = if desc.has_get {
            self.call_later([class.index], node);
            let desc_var = quote!(desc);
            let instance = (
                quote!(#receiver.clone()),
                self.program.classes.exact(class.index),
            );
            let owner_cls = (class_values::program_class(class.index), RustType::Class);
            let Some((call, call_ty)) = self.method_call(
                node.range(),
                Dunder::Get,
                desc.class,
                &desc_var,
                vec![instance, owner_cls],
            )?
            else {
                return self.undeclared_class(node, narrowed);
            };
            (quote!({ let desc = #desc_expr; #call }), call_ty)
        } else {
            (desc_expr, desc_ty)
        };
        if desc.instance {
            let (id, storage) = self.attribute_storage(class.index, name, narrowed);
            let fallback_val = stmt::ungroup(self.converted(fallback, storage, node.start())?);
            let found = if class.extended {
                quote!(#receiver.#id().found())
            } else {
                quote!(#receiver.#id.found())
            };
            let code = quote!(match #found { Some(value) => value, None => #fallback_val });
            return narrow((code, storage), narrowed, consumption);
        }
        narrow(fallback, narrowed, consumption)
    }

    // Read a user-defined descriptor through a class: call `__get__(None, cls)`
    // if defined, or return the descriptor object itself otherwise.
    pub(super) fn read_descriptor_class(
        &mut self,
        node: &impl Spanned,
        class: usize,
        name: &str,
        desc: Descriptor,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let desc_ty = self.program.classes.exact(desc.class);
        let (desc_expr, _) =
            self.read_class_value(desc.owner, name, desc_ty, Consumption::Typed)?;
        if !desc.has_get {
            return narrow((desc_expr, desc_ty), narrowed, consumption);
        }
        self.call_later([class], node);
        let desc_var = quote!(desc);
        let instance = (quote!(()), RustType::None);
        let owner_cls = (class_values::program_class(class), RustType::Class);
        let Some((call, call_ty)) = self.method_call(
            node.range(),
            Dunder::Get,
            desc.class,
            &desc_var,
            vec![instance, owner_cls],
        )?
        else {
            return self.undeclared_class(node, narrowed);
        };
        narrow(
            (quote!({ let desc = #desc_expr; #call }), call_ty),
            narrowed,
            consumption,
        )
    }

    // Write to a user-defined descriptor on an instance of `concrete`.
    pub(in crate::codegen) fn write_descriptor(
        &mut self,
        node: &impl Spanned,
        object: &TokenStream,
        concrete: usize,
        name: &str,
        desc: Descriptor,
        value: Typed,
    ) -> Result<Typed> {
        if desc.has_set {
            let desc_ty = self.program.classes.exact(desc.class);
            let (desc_expr, _) =
                self.read_class_value(desc.owner, name, desc_ty, Consumption::Typed)?;
            let desc_var = quote!(desc);
            let instance = (
                quote!(#object.clone()),
                self.program.classes.exact(concrete),
            );
            let Some((call, _)) = self.method_call(
                node.range(),
                Dunder::Set,
                desc.class,
                &desc_var,
                vec![instance, value],
            )?
            else {
                return self.undeclared_class(node, RustType::None);
            };
            Ok((quote!({ let desc = #desc_expr; #call; }), RustType::None))
        } else if desc.is_data() {
            let class_name = self.classes.entries[concrete].statement.name.as_str();
            let message = format!("attribute '{name}' of '{class_name}' objects is not writable");
            let error = quote!(rt::Exception::raised(
                rt::ExceptionKind::AttributeError,
                Some(rt::Value::Str(#message.to_owned())),
            ));
            Ok((expr::raised(&error, RustType::None), RustType::None))
        } else {
            let (id, storage) = self.attribute_storage(concrete, name, value.1);
            let value = stmt::ungroup(self.converted(value, storage, node.start())?);
            Ok((quote!(#object.#id.set(#value)), RustType::None))
        }
    }

    // Delete a user-defined descriptor attribute on an instance of `concrete`.
    pub(in crate::codegen) fn delete_descriptor(
        &mut self,
        node: &impl Spanned,
        object: &TokenStream,
        concrete: usize,
        name: &str,
        desc: Descriptor,
    ) -> Result<Typed> {
        if desc.has_delete {
            let desc_ty = self.program.classes.exact(desc.class);
            let (desc_expr, _) =
                self.read_class_value(desc.owner, name, desc_ty, Consumption::Typed)?;
            let desc_var = quote!(desc);
            let instance = (
                quote!(#object.clone()),
                self.program.classes.exact(concrete),
            );
            let Some((call, _)) = self.method_call(
                node.range(),
                Dunder::Delete,
                desc.class,
                &desc_var,
                vec![instance],
            )?
            else {
                return self.undeclared_class(node, RustType::None);
            };
            Ok((quote!({ let desc = #desc_expr; #call; }), RustType::None))
        } else if desc.is_data() {
            let class_name = self.classes.entries[concrete].statement.name.as_str();
            let message = format!("attribute '{name}' of '{class_name}' objects is not deletable");
            let error = quote!(rt::Exception::raised(
                rt::ExceptionKind::AttributeError,
                Some(rt::Value::Str(#message.to_owned())),
            ));
            Ok((expr::raised(&error, RustType::None), RustType::None))
        } else {
            let (id, _) = self.attribute_storage(concrete, name, RustType::None);
            let desc_static = description(concrete);
            Ok((
                quote!(#object.#id.delete(&#desc_static, #name)?),
                RustType::None,
            ))
        }
    }
}
