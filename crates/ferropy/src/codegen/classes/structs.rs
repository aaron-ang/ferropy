//! Emit the `mod classes` Rust structs, runtime descriptions and family enums
//! for the program's classes.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use super::{description, hooks, nests, variant};
use crate::codegen::{
    Shared, class_values, containers, enums,
    module::{identifiers, runtime_imports},
};
use ferropy_hir::decl::HirProgram;
use ferropy_hir::dunder::Dunder;
use ferropy_hir::metadata::{ClassBase as Base, ClassTable as Classes, ProgramMeta as Program};
use ferropy_hir::rust_type::{Class, RustType};

// Emit the module that holds the struct of each class.
pub(in crate::codegen) fn define(
    program: &Program,
    classes: &Classes,
    hir: &HirProgram,
    shared: &Shared,
) -> Result<TokenStream> {
    if classes.entries.is_empty() {
        return Ok(TokenStream::new());
    }
    let mut items = TokenStream::new();
    for (index, class) in classes.entries.iter().enumerate() {
        let hir_class = &hir.classes[index];
        let mut attributes: Vec<_> = shared
            .attributes
            .iter()
            .filter(|((home, name), _)| *home == classes.home(index, name))
            .map(|((_, name), (slot, ty))| (*slot, name, *ty))
            .collect();
        attributes.sort_by_key(|(slot, ..)| *slot);
        let fields = attributes.iter().map(|(slot, name, ty)| {
            let (id, name) = (format_ident!("a{slot}"), format!(" {name}"));
            quote!(#[doc = #name] pub(crate) #id: rt::Attribute<#ty>)
        });
        let extra = classes.holds_undeclared(index);
        let raises = !hir_class.exception_bases.is_empty();
        let grouped = classes.is_group(index);
        let release = release(&attributes, extra, raises, grouped);
        let extra = extra.then(|| quote!(pub(crate) extra: rt::Extra,));
        let raisable = raises.then(|| quote!(pub(crate) raisable: rt::Raisable,));
        let group = grouped.then(|| quote!(pub(crate) group: rt::GroupState,));
        let finalizer = hooks::hook(classes, shared, index, Dunder::Del);
        let texts = hooks::texts(classes, shared, index)?;
        let equality = hooks::equality(classes, shared, index);
        let truth = hooks::truth(classes, shared, index)?;
        let conversion = hooks::conversion(program, classes, shared, index)?;
        let iteration = hooks::iteration(classes, shared, index);
        let reversal = hooks::reversal(classes, shared, index);
        let merge = containers::merge_hook(shared, class.module, index);
        let callable = hooks::callable(classes, shared, index);
        let derive = hooks::derive(classes, shared, index)?;
        let finalize = finalizer.map(|sig| {
            let finalize = hooks::run(sig, shared, None);
            quote! {
                fn finalizer(&self) -> Option<&rt::Finalizer> {
                    Some(&self.finalizer)
                }
                fn finalize(object: &rt::Object<Self>) -> rt::Result<()> {
                    #finalize
                }
            }
        });
        let finalizer = finalizer.map(|_| quote!(finalizer: rt::Finalizer,));
        let weakrefable = classes.weakrefable(index);
        let weakrefs_method = weakrefable.then(|| {
            quote! {
                fn weakrefs(&self) -> Option<&rt::WeakRefs> {
                    Some(&self.weakrefs)
                }
            }
        });
        let weakrefs = weakrefable.then(|| quote!(weakrefs: rt::WeakRefs,));
        let (id, description) = (format_ident!("C{index}"), format_ident!("D{index}"));
        let name = class.name.as_str();
        let module = &program.modules[class.module].name;
        let doc = format!(" `{module}.{name}`");
        let description_item = description_item(program, classes, shared, index);
        let state = raisable_state(raises, grouped);
        items.extend(quote! {
            #description_item
            #[doc = #doc]
            #[derive(Default)]
            pub(crate) struct #id { #(#fields,)* #extra #raisable #group #finalizer #weakrefs }
            impl rt::Instance for #id {
                const CLASS: &'static rt::Description = &#description;
                #state
                #derive
                #release
                #finalize
                #weakrefs_method
                #texts
                #equality
                #truth
                #conversion
                #iteration
                #reversal
                #merge
                #callable
            }
        });
        if let RustType::Object(class) = program.classes.object(index)
            && class.extended
        {
            items.extend(family(program, classes, class, &attributes));
        }
    }
    let imports = runtime_imports(&identifiers(&items));
    Ok(quote!(mod classes { #imports #items }))
}

fn raisable_state(raises: bool, grouped: bool) -> Option<TokenStream> {
    raises.then(|| {
        let group = grouped.then(|| {
            quote!(
                fn group(&self) -> Option<&rt::GroupState> {
                    Some(&self.group)
                }
            )
        });
        quote! {
            fn raisable(&self) -> Option<&rt::Raisable> { Some(&self.raisable) }
            #group
        }
    })
}

// The hook that moves the values of an object's attributes elsewhere before
// the object drops, unless none of them can hold objects.
fn release(
    attributes: &[(usize, &String, RustType)],
    extra: bool,
    raises: bool,
    grouped: bool,
) -> Option<TokenStream> {
    // Values release in the order they are popped, last first.
    let released: Vec<_> = attributes
        .iter()
        .rev()
        .filter(|(.., ty)| nests(*ty))
        .map(|(slot, ..)| format_ident!("a{slot}"))
        .collect();
    let raises = raises.then(|| quote!(self.raisable.release(values);));
    let grouped = grouped.then(|| quote!(self.group.release(values);));
    let extra = extra.then(|| quote!(self.extra.release(values);));
    (raises.is_some() || grouped.is_some() || extra.is_some() || !released.is_empty()).then(|| {
        quote! {
            fn release(&self, values: &mut Vec<Value>) {
                #raises
                #grouped
                #extra
                #(self.#released.release(values);)*
            }
        }
    })
}

fn description_item(
    program: &Program,
    classes: &Classes,
    shared: &Shared,
    index: usize,
) -> TokenStream {
    let class = &classes.entries[index];
    let description = format_ident!("D{index}");
    let name = class.name.as_str();
    let module = &program.modules[class.module].name;
    let bases = bases(classes, index);
    let construct = class_values::constructor_path(shared, class.module, index);
    let members = enums::members_path(shared, classes, index);
    let metaclass = classes.metaclass(index).map(|meta| {
        let desc = format_ident!("D{meta}");
        quote!(metaclass: Some(&#desc),)
    });
    let is_metaclass = classes
        .is_metaclass(index)
        .then(|| quote!(is_metaclass: true,));
    let type_construct = class_values::type_constructor_path(shared, classes, class.module, index);
    let type_construct =
        (type_construct.to_string() != "None").then(|| quote!(type_construct: #type_construct,));
    quote! {
        pub(crate) static #description: rt::Description = rt::Description {
            name: #name,
            module: #module,
            bases: &[#(#bases),*],
            construct: #construct,
            members: #members,
            #metaclass
            #is_metaclass
            #type_construct
            ..rt::Description::PLAIN
        };
    }
}

// The descriptions of the classes after `class` in its resolution order.
fn bases(classes: &Classes, class: usize) -> Vec<TokenStream> {
    let order = classes.resolution_order(class).unwrap_or_default();
    let add_exception = classes.is_exception_group(class)
        && !order
            .iter()
            .any(|base| matches!(base, Base::Exception("Exception")));
    let mut descriptions = Vec::new();
    for base in order.iter().skip(1) {
        match base {
            Base::Class(base) => {
                let base = format_ident!("D{base}");
                descriptions.push(quote!(&#base));
            }
            Base::Exception(name) => {
                let kind = format_ident!("{name}");
                descriptions.push(quote!(rt::ExceptionKind::#kind.class()));
                if add_exception && *name == "BaseExceptionGroup" {
                    descriptions.push(quote!(rt::ExceptionKind::Exception.class()));
                }
            }
            Base::External | Base::Unknown => {}
        }
    }
    descriptions
}

// The handle to an object of `class` or one of its subclasses. Attributes
// that every one of them stores have the same field in each.
fn family(
    program: &Program,
    all_classes: &Classes,
    class: &'static Class,
    attributes: &[(usize, &String, RustType)],
) -> TokenStream {
    let name = format_ident!("E{}", class.index);
    let own = description(class.index);
    let classes: Vec<_> = program.classes.family(class.index).collect();
    let variants: Vec<_> = classes.iter().map(|class| variant(*class)).collect();
    let structs: Vec<_> = classes
        .iter()
        .map(|class| format_ident!("C{class}"))
        .collect();
    let fields = attributes.iter().map(|(slot, attribute, ty)| {
        let (id, doc) = (format_ident!("a{slot}"), format!(" {attribute}"));
        quote! {
            #[doc = #doc]
            #[inline]
            pub(crate) fn #id(&self) -> &rt::Attribute<#ty> {
                match self { #(Self::#variants(object) => &object.#id,)* }
            }
        }
    });
    let subclasses = classes.iter().filter_map(|&index| {
        let RustType::Object(subclass) = program.classes.object(index) else {
            return None;
        };
        (subclass != class && subclass.extended).then(|| {
            let from = format_ident!("E{index}");
            let variants: Vec<_> = program.classes.family(index).map(variant).collect();
            quote! {
                impl From<#from> for #name {
                    fn from(object: #from) -> Self {
                        match object { #(#from::#variants(object) => Self::#variants(object),)* }
                    }
                }
            }
        })
    });
    let raisable = class.exception.then(|| {
        quote! {
            pub(crate) fn raisable(&self) -> &rt::Raisable {
                match self { #(Self::#variants(object) => &object.raisable,)* }
            }
        }
    });
    let group = all_classes.is_group(class.index).then(|| {
        quote! {
            pub(crate) fn group(&self) -> &rt::GroupState {
                match self { #(Self::#variants(object) => &object.group,)* }
            }
        }
    });
    let exception = class.exception.then(|| {
        quote! {
            impl From<#name> for rt::Exception {
                fn from(object: #name) -> Self {
                    match object { #(#name::#variants(object) => Self::from(object),)* }
                }
            }
        }
    });
    quote! {
        #[derive(Clone, Debug, PartialEq)]
        pub(crate) enum #name { #(#variants(rt::Object<#structs>),)* }
        impl #name {
            pub(crate) fn class(&self) -> &'static rt::Description {
                rt::Handle::class(self)
            }
            #(#fields)*
            #raisable
            #group
        }
        #exception
        impl rt::Handle for #name {
            const CLASS: &'static rt::Description = &#own;
            fn class(&self) -> &'static rt::Description {
                match self { #(Self::#variants(object) => rt::Handle::class(object),)* }
            }
            fn downcast(object: &rt::AnyObject) -> Option<Self> {
                #(if let Some(object) = rt::Handle::downcast(object) {
                    return Some(Self::#variants(object));
                })*
                None
            }
        }
        impl Truth for #name {
            fn truth(&self) -> bool {
                true
            }
        }
        impl From<#name> for Value {
            fn from(object: #name) -> Self {
                match object { #(#name::#variants(object) => Self::from(object),)* }
            }
        }
        #(impl From<rt::Object<#structs>> for #name {
            fn from(object: rt::Object<#structs>) -> Self {
                Self::#variants(object)
            }
        })*
        #(#subclasses)*
    }
}
