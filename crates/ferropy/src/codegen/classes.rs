//! Emit the program's classes: a Rust struct for the attributes of each
//! class's instances, and the code that builds, reads and changes objects.
//!
//! A struct also holds the attributes its class inherits, and each class has
//! its own copy of the methods it inherits, so code for an object of a known
//! class reads a field and calls a function directly. A value that can also
//! hold objects of subclasses is an enum with a variant for each class.
//!
//! The values a class body binds are module state of the class's module,
//! under names that no Python name can spell. Methods are functions like
//! any other, which take the instance first.

use std::{collections::HashMap, iter, rc::Rc};

use anyhow::{Result, anyhow, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprName, PythonVersion, Stmt, StmtAugAssign, StmtClassDef,
    StmtFunctionDef,
};
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::types::Type;

use super::sequence::Sequence;
use super::{
    Emitter, Mismatch, Shared, Signature, Unsupported, calls,
    class_hooks::Bound,
    class_values, comparisons, containers, coroutines,
    dataclasses::Given,
    dispatch::{self, Callee, Passed, Selector},
    enums, exceptions,
    expr::{self, Typed},
    imports,
    invocation::Receiver,
    module::{self, identifiers, runtime_imports},
    operands::Operand,
    projection::Consumption,
    state::Kind,
    stmt::{self, Source},
    stored,
};
use crate::analysis::{
    self,
    aliases::{self, InferredType},
    class_patterns,
    classes::{Base, Classes, Descriptor, Lookup, MemberKind, Role, Scope, generic_base},
    decorators,
    dunder::Dunder,
    exceptions::Attribute,
    ownership::Operations,
};
use crate::program::Program;
use crate::rust_type::{self, Class, Receivers, RustType, Union};
use crate::syntax;

// The method that a call of an object runs.
pub(super) const CALL: &str = "__call__";

// The path of the struct that holds the attributes of a class's instances.
pub(super) fn path(class: usize) -> TokenStream {
    let id = format_ident!("C{class}");
    quote!(crate::classes::#id)
}

pub(super) fn description(class: usize) -> TokenStream {
    let id = format_ident!("D{class}");
    quote!(crate::classes::#id)
}

// The key of a function in the body of the class `class`, whose signature
// the class's module holds. Each accessor of a property has its own.
pub(super) fn method_key(class: &str, name: &str, role: Role) -> String {
    match role {
        Role::Setter => format!("{class}.{name}.setter"),
        Role::Deleter => format!("{class}.{name}.deleter"),
        _ => format!("{class}.{name}"),
    }
}

// The key of the copy of a method that objects of the class `concrete` run,
// given its key in the class `owner` that defines it.
pub(super) fn copy_key(key: String, owner: usize, concrete: usize) -> String {
    if concrete == owner {
        key
    } else {
        format!("{key}@{concrete}")
    }
}

// The name of a function without the class its copy is for.
pub(super) fn original(key: &str) -> &str {
    key.split('@').next().unwrap_or(key)
}

// Emit the module that holds the struct of each class.
pub(super) fn define(program: &Program, classes: &Classes, shared: &Shared) -> Result<TokenStream> {
    if classes.entries.is_empty() {
        return Ok(TokenStream::new());
    }
    let mut items = TokenStream::new();
    for (index, class) in classes.entries.iter().enumerate() {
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
        let raises = !classes.exceptions(index).is_empty();
        let grouped = classes.is_group(index);
        let release = release(&attributes, extra, raises, grouped);
        let extra = extra.then(|| quote!(pub(crate) extra: rt::Extra,));
        let raisable = raises.then(|| quote!(pub(crate) raisable: rt::Raisable,));
        let group = grouped.then(|| quote!(pub(crate) group: rt::GroupState,));
        let finalizer = hook(classes, shared, index, Dunder::Del);
        let texts = texts(classes, shared, index)?;
        let equality = equality(classes, shared, index);
        let truth = truth(classes, shared, index)?;
        let conversion = conversion(program, classes, shared, index)?;
        let iteration = iteration(classes, shared, index);
        let reversal = reversal(classes, shared, index);
        let merge = containers::merge_hook(shared, class.module, index);
        let callable = callable(classes, shared, index);
        let derive = derive(classes, shared, index)?;
        let finalize = finalizer.map(|sig| {
            let finalize = run(sig, shared, None);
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
        let name = class.statement.name.as_str();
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
    let name = class.statement.name.as_str();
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
            Base::External(_) | Base::Unknown => {}
        }
    }
    descriptions
}

// Emit the `derive` hook for a subclass of `BaseExceptionGroup` that overrides
// `derive`.
fn derive(classes: &Classes, shared: &Shared, index: usize) -> Result<TokenStream> {
    if !classes.is_group(index) {
        return Ok(TokenStream::new());
    }
    let Lookup::Function {
        owner,
        role: Role::Method,
        ..
    } = classes.lookup(index, "derive")
    else {
        return Ok(TokenStream::new());
    };
    let owner_class = &classes.entries[owner];
    let key = copy_key(
        method_key(&owner_class.statement.name, "derive", Role::Method),
        owner,
        index,
    );
    let Some(sig) = shared.signatures[owner_class.module].get(&key) else {
        return Ok(TokenStream::new());
    };
    if sig.params.len() != 2 {
        return Ok(TokenStream::new());
    }
    let other = format_ident!("exceptions");
    let (arg, _) = expr::unbox(quote!(#other), sig.params[1])?;
    let call = run(sig, shared, Some(&other));
    let converted = match sig.returns {
        RustType::Exception => quote!(Ok(Some(#call?))),
        RustType::Object(class) if class.exception => {
            quote!(Ok(Some(rt::Exception::from(#call?))))
        }
        returns => {
            let boxed = expr::boxed((quote!(#call?), returns));
            quote! {
                let derived = rt::Exception::try_from(#boxed).map_err(|_| {
                    rt::Exception::type_error("derive must return an instance of BaseExceptionGroup")
                })?;
                Ok(Some(derived))
            }
        }
    };
    Ok(quote! {
        fn derive(object: &rt::Object<Self>, #other: Value) -> rt::Result<Option<rt::Exception>> {
            let #other = &#arg;
            #converted
        }
    })
}

// The copy of the method `name` that the runtime calls for objects of the
// class at `index`.
fn hook<'a>(
    classes: &Classes,
    shared: &'a Shared,
    index: usize,
    name: Dunder,
) -> Option<&'a Signature> {
    let defining = classes.method_owner(index, name)?;
    let owner = &classes.entries[defining];
    let key = method_key(&owner.key, name.into(), Role::Method);
    shared.signatures[owner.module].get(&copy_key(key, defining, index))
}

// Call a method that takes the object, and another value if `other` names one.
// Both names are of references.
fn run(sig: &Signature, shared: &Shared, other: Option<&Ident>) -> TokenStream {
    let id = shared.path(sig.module, &sig.id());
    let object = format_ident!("object");
    let arguments = iter::once(&object).chain(other).zip(&sig.borrowed);
    let arguments = arguments.map(|(name, borrowed)| {
        if *borrowed {
            quote!(#name)
        } else {
            quote!(#name.clone())
        }
    });
    quote!(#id(#(#arguments),*))
}

// Emit the `__call__` of the class at `index` as a function that takes the
// object first, when code calls its objects through functions.
fn callable(classes: &Classes, shared: &Shared, index: usize) -> Option<TokenStream> {
    if !shared.called.contains(&index) {
        return None;
    }
    let (defining, _) = classes.defined(index, Dunder::Call)?;
    let owner = &classes.entries[defining];
    let key = method_key(&owner.key, CALL, Role::Method);
    let global = (owner.module, stored::value_key(&key));
    // A class that the gate rejects stores no function.
    let (slot, _) = shared.globals.get(&global)?;
    let path = shared.path(owner.module, &format_ident!("G{slot}"));
    Some(quote! {
        fn callable(_: &rt::Object<Self>) -> Option<rt::Function> {
            Some(rt::Global::get(&#path))
        }
    })
}

// Emit the conversions to text that the class at `index` defines or inherits.
fn texts(classes: &Classes, shared: &Shared, index: usize) -> Result<TokenStream> {
    let methods = [(Dunder::Repr, quote!(repr)), (Dunder::Str, quote!(to_str))];
    let methods = methods.into_iter().filter_map(|(name, id)| {
        let sig = hook(classes, shared, index, name)?;
        let mut text = run(sig, shared, None);
        if sig.returns != RustType::String {
            let value = expr::boxed((quote!(#text?), sig.returns));
            let label: &str = name.into();
            text = quote!(rt::object::text(#value, #label));
        }
        Some(quote! {
            fn #id(object: &rt::Object<Self>) -> rt::Result<Option<String>> {
                #text.map(Some)
            }
        })
    });
    let methods: TokenStream = methods.collect();
    let format = format_method(classes, shared, index)?;
    Ok(quote!(#methods #format))
}

// Emit the `__format__` that the runtime calls with the spec for an object of
// the class at `index`, when the class defines one.
fn format_method(classes: &Classes, shared: &Shared, index: usize) -> Result<TokenStream> {
    let Some(sig) = hook(classes, shared, index, Dunder::Format) else {
        return Ok(TokenStream::new());
    };
    let id = shared.path(sig.module, &sig.id());
    let object = if sig.borrowed[0] {
        quote!(object)
    } else {
        quote!(object.clone())
    };
    let (declared, borrowed) = (sig.params[1], sig.borrowed[1]);
    let text = (quote!(spec.to_owned()), RustType::String);
    let Some(spec) = expr::convert(text, declared) else {
        // ty rejects a parameter that does not take a `str`.
        if shared.rejected() {
            return Ok(TokenStream::new());
        }
        return Err(anyhow!("internal error: `__format__` takes {declared}"));
    };
    let spec = if borrowed { quote!(&#spec) } else { spec };
    Ok(quote! {
        fn format(object: &rt::Object<Self>, spec: &str) -> rt::Result<Option<String>> {
            #id(#object, #spec).map(Some)
        }
    })
}

// Emit the comparison and the hash that the class at `index` defines or
// inherits.
fn equality(classes: &Classes, shared: &Shared, index: usize) -> TokenStream {
    let comparison = |name: Dunder, id: Ident| {
        hook(classes, shared, index, name).map(|sig| {
            let mut equal = run(sig, shared, Some(&format_ident!("other")));
            match sig.returns {
                RustType::Bool => equal = quote!(#equal.map(Some)),
                // The method never returns.
                RustType::None => equal = quote!(#equal.map(|()| None)),
                _ => {}
            }
            quote! {
                fn #id(object: &rt::Object<Self>, other: &Value) -> rt::Result<Option<bool>> {
                    #equal
                }
            }
        })
    };
    let equals = comparison(Dunder::Eq, format_ident!("equals"));
    let not_equals = comparison(Dunder::Ne, format_ident!("not_equals"));
    let compares = (equals.is_some() || not_equals.is_some()).then(|| {
        quote!(
            const COMPARES: bool = true;
        )
    });
    let order = ordering(classes, shared, index);
    let hash = if classes.unhashable(index) {
        Some(quote! {
            fn hash(_: &rt::Object<Self>) -> rt::Result<Option<PyInt>> {
                Err(rt::object::unhashable(Self::CLASS))
            }
        })
    } else {
        hook(classes, shared, index, Dunder::Hash).map(|sig| {
            let mut hash = run(sig, shared, None);
            if sig.returns == RustType::Int {
                hash = quote!(#hash.map(Some));
            } else {
                let value = expr::boxed((quote!(#hash?), sig.returns));
                hash = quote!(rt::object::hashed(&#value).map(Some));
            }
            quote! {
                fn hash(object: &rt::Object<Self>) -> rt::Result<Option<PyInt>> {
                    #hash
                }
            }
        })
    };
    quote!(#compares #equals #not_equals #order #hash)
}

// Emit the truth and the length that the runtime calls for an object of the
// class at `index`, when the class defines `__bool__` or `__len__`. Without
// them the runtime answers that objects are true.
fn truth(classes: &Classes, shared: &Shared, index: usize) -> Result<TokenStream> {
    let bool_test = hook(classes, shared, index, Dunder::Bool).map(|sig| {
        let call = run(sig, shared, None);
        quote! {
            fn truth(object: &rt::Object<Self>) -> rt::Result<bool> {
                #call
            }
        }
    });
    let length = integer(classes, shared, index, Dunder::Len)?.map(|length| {
        quote! {
            fn length(object: &rt::Object<Self>) -> rt::Result<Option<PyInt>> {
                rt::object::sized(#length).map(Some)
            }
        }
    });
    Ok(quote!(#bool_test #length))
}

// Emit the numbers that the runtime reads for an object that it converts, as
// `bytes` does an item and a call of a held `int` or `float` does its argument.
fn conversion(
    program: &Program,
    classes: &Classes,
    shared: &Shared,
    index: usize,
) -> Result<TokenStream> {
    let mut hooks = TokenStream::new();
    for (dunder, id) in [(Dunder::Index, quote!(index)), (Dunder::Int, quote!(int))] {
        if let Some(value) = integer(classes, shared, index, dunder)? {
            hooks.extend(quote! {
                fn #id(object: &rt::Object<Self>) -> rt::Result<Option<PyInt>> {
                    Ok(Some(#value))
                }
            });
        }
    }
    if let Some(value) = number(classes, shared, index, Dunder::Float, RustType::Number)? {
        hooks.extend(quote! {
            fn float(object: &rt::Object<Self>) -> rt::Result<Option<PyNumber>> {
                rt::object::float_result(#value).map(Some)
            }
        });
    }
    for (dunder, id) in [
        (Dunder::Floor, quote!(floor)),
        (Dunder::Ceil, quote!(ceil)),
        (Dunder::Trunc, quote!(trunc)),
    ] {
        if let Some(value) = returned(classes, shared, index, dunder) {
            hooks.extend(quote! {
                fn #id(object: &rt::Object<Self>) -> rt::Result<Option<Value>> {
                    Ok(Some(#value))
                }
            });
        }
    }
    let model = &program.modules[classes.entries[index].module].model;
    let db = model.db();
    let python = model.program_file().program(db).python_version(db);
    // `int` uses `__trunc__` last, until Python 3.14.
    let lacks = |dunder| classes.defined(index, dunder).is_none();
    if python < PythonVersion::PY314
        && lacks(Dunder::Int)
        && lacks(Dunder::Index)
        && !lacks(Dunder::Trunc)
    {
        hooks.extend(quote! {
            fn int(object: &rt::Object<Self>) -> rt::Result<Option<PyInt>> {
                Self::trunc(object)?.map(|value| value.index()).transpose()
            }
        });
    }
    Ok(hooks)
}

// Emit the value that the class's `dunder` returns for `object`, boxed, as the
// runtime takes it from a rounding function of `math`.
fn returned(
    classes: &Classes,
    shared: &Shared,
    index: usize,
    dunder: Dunder,
) -> Option<TokenStream> {
    let sig = hook(classes, shared, index, dunder)?;
    let call = run(sig, shared, None);
    Some(expr::boxed((quote!(#call?), sig.returns)))
}

// Emit the integer that the class's `dunder` returns for `object`. It converts
// as a direct call does, so a method that returns `True` gives 1, as `int`
// does.
fn integer(
    classes: &Classes,
    shared: &Shared,
    index: usize,
    dunder: Dunder,
) -> Result<Option<TokenStream>> {
    number(classes, shared, index, dunder, RustType::Int)
}

// Emit what the class's `dunder` returns for `object` as a number of type `ty`.
fn number(
    classes: &Classes,
    shared: &Shared,
    index: usize,
    dunder: Dunder,
    ty: RustType,
) -> Result<Option<TokenStream>> {
    let Some(sig) = hook(classes, shared, index, dunder) else {
        return Ok(None);
    };
    let call = run(sig, shared, None);
    let Some(value) = expr::convert((quote!(#call?), sig.returns), ty) else {
        // The gate rejects a method that returns another type.
        if shared.rejected() {
            return Ok(None);
        }
        return Err(anyhow!(
            "internal error: `{dunder}` returns {}",
            sig.returns
        ));
    };
    Ok(Some(value))
}

// Emit the iterators and the item that the runtime takes from an object of the
// class at `index`, when the class defines `__iter__`, `__await__` or `__next__`. An iterator
// that is an object steps through its own `__next__`.
fn iteration(classes: &Classes, shared: &Shared, index: usize) -> TokenStream {
    let iter = hook(classes, shared, index, Dunder::Iter).map(|sig| {
        let iterator = iterator(sig, &run(sig, shared, None));
        quote! {
            fn iter(object: &rt::Object<Self>) -> rt::Result<Option<rt::Generator>> {
                #iterator
            }
        }
    });
    let next = hook(classes, shared, index, Dunder::Next).map(|sig| {
        let call = run(sig, shared, None);
        let item = expr::boxed((quote!(#call?), sig.returns));
        quote! {
            fn next(object: &rt::Object<Self>) -> rt::Result<Option<Value>> {
                Ok(Some(#item))
            }
        }
    });
    let waits = hook(classes, shared, index, Dunder::Await).map(|sig| {
        let iterator = iterator(sig, &run(sig, shared, None));
        quote! {
            fn waits(object: &rt::Object<Self>) -> rt::Result<Option<rt::Generator>> {
                #iterator
            }
        }
    });
    let asynchronous = async_iteration(classes, shared, index);
    quote!(#iter #next #waits #asynchronous)
}

// Emit the asynchronous iterator that the runtime takes from an object of the
// class at `index`, and the coroutine that gives its next item.
fn async_iteration(classes: &Classes, shared: &Shared, index: usize) -> TokenStream {
    let aiter = hook(classes, shared, index, Dunder::AIter).map(|sig| {
        let call = run(sig, shared, None);
        let iterator = expr::boxed((quote!(#call?), sig.returns));
        quote! {
            fn aiter(object: &rt::Object<Self>) -> rt::Result<Option<Value>> {
                Ok(Some(#iterator))
            }
        }
    });
    let anext = hook(classes, shared, index, Dunder::ANext).and_then(|sig| {
        // The gate rejects one that is not `async`.
        let coroutine = sig.coroutine.as_ref()?;
        let id = shared.path(sig.module, &sig.id());
        let name = &coroutine.name;
        let object = coroutines::pass(&quote!(object), sig.borrowed[0]);
        let result = expr::boxed((quote!(result), sig.returns));
        Some(quote! {
            fn anext(object: &rt::Object<Self>) -> rt::Result<Option<Value>> {
                let object = object.clone();
                let coroutine = rt::Coroutine::new(#name, move |yields| async move {
                    let result = #id(&yields, #object).await?;
                    Ok(#result)
                });
                Ok(Some(coroutine.into()))
            }
        })
    });
    quote!(#aiter #anext)
}

// Emit the generator of an iterator method's call `call`, where a method that
// returns an object steps through the object's own `__next__`.
fn iterator(sig: &Signature, call: &TokenStream) -> TokenStream {
    if sig.returns == RustType::Generator {
        quote!(#call.map(Some))
    } else {
        let object = expr::boxed((quote!(iterator), sig.returns));
        quote!(#call.map(|iterator| Some(rt::object::stepping(#object))))
    }
}

// Emit the methods that `reversed` takes from an object of the class at
// `index`: its `__reversed__`, and its `__getitem__`, which reads the items of
// a sequence. A class with `__getitem__` is subscriptable.
fn reversal(classes: &Classes, shared: &Shared, index: usize) -> TokenStream {
    let reversed = hook(classes, shared, index, Dunder::Reversed).map(|sig| {
        let iterator = iterator(sig, &run(sig, shared, None));
        quote! {
            fn reversed(object: &rt::Object<Self>) -> rt::Result<Option<rt::Generator>> {
                #iterator
            }
        }
    });
    let subscript = hook(classes, shared, index, Dunder::GetItem);
    let item = subscript.map(|sig| {
        let key = sig
            .params
            .get(1)
            .and_then(|&param| expr::convert((quote!(index), RustType::Int), param));
        let body = if let Some(key) = key {
            let call = run(sig, shared, Some(&format_ident!("key")));
            let item = expr::boxed((quote!(#call?), sig.returns));
            let bind = if sig.borrowed.get(1) == Some(&true) {
                quote!(let key = &(#key);)
            } else {
                quote!(let key = #key;)
            };
            quote!(#bind Ok(Some(#item)))
        } else {
            // The gate rejects a `__getitem__` that takes another type.
            let mismatch = expr::mismatch();
            quote!(let _ = index; #mismatch)
        };
        quote! {
            fn item(object: &rt::Object<Self>, index: PyInt) -> rt::Result<Option<Value>> {
                #body
            }
        }
    });
    let subscriptable = subscript.map(|_| {
        quote!(
            const SUBSCRIPTABLE: bool = true;
        )
    });
    quote!(#reversed #item #subscriptable)
}

// Emit the method that the runtime calls for an ordering operator on an object
// of the class at `index`, which answers `None` for an operator the class does
// not define.
fn ordering(classes: &Classes, shared: &Shared, index: usize) -> Option<TokenStream> {
    let methods = [
        (Dunder::Lt, quote!(Lt)),
        (Dunder::Le, quote!(Le)),
        (Dunder::Gt, quote!(Gt)),
        (Dunder::Ge, quote!(Ge)),
    ];
    if methods
        .iter()
        .all(|(name, _)| hook(classes, shared, index, *name).is_none())
    {
        return None;
    }
    let mut arms = Vec::new();
    for (name, operator) in methods {
        let body = match hook(classes, shared, index, name) {
            // The gate admits an object into a container only when the
            // parameter takes every object of its family, so any other
            // parameter is never called from the runtime.
            Some(sig) if sig.params.get(1).is_some_and(|&ty| takes_objects(ty)) => {
                let (other, _) = expr::unbox(quote!(other.clone()), sig.params[1])
                    .expect("the gate admits only objects and values as an ordering operand");
                let call = run(sig, shared, Some(&format_ident!("other")));
                // A method that can return `NotImplemented` already answers an
                // `Option`.
                let returned = match sig.returns {
                    RustType::Bool => quote!(#call.map(Some)),
                    RustType::None => quote!(#call.map(|()| None)),
                    _ => call,
                };
                quote! {{
                    let other = &#other;
                    #returned
                }}
            }
            Some(_) | None => quote!(Ok(None)),
        };
        arms.push(quote!(rt::Order::#operator => #body,));
    }
    Some(quote! {
        fn order(object: &rt::Object<Self>, other: &Value, op: rt::Order) -> rt::Result<Option<bool>> {
            match op {
                #(#arms)*
            }
        }
    })
}

// Report whether a parameter takes an object, an exception or any value, which is what the
// runtime passes for the other operand.
fn takes_objects(ty: RustType) -> bool {
    match ty {
        RustType::Value | RustType::Union(_) | RustType::Object(_) | RustType::Exception => true,
        RustType::Optional(inner) => takes_objects(*inner),
        _ => false,
    }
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

// The variant that holds the objects whose own class is `class`.
fn variant(class: usize) -> Ident {
    format_ident!("V{class}")
}

// Report whether a value of type `ty` can hold objects, so that dropping it
// can recurse or run a `__del__`.
pub(super) fn nests(ty: RustType) -> bool {
    match ty {
        RustType::Optional(inner) => nests(*inner),
        RustType::String | RustType::None => false,
        ty => !ty.is_numeric(),
    }
}

// The check that a class the code names is bound, if it needs one.
pub(super) enum ClassGuard {
    Declared(Option<TokenStream>),
    // The class is in a rejected program, which reported it.
    Undeclared,
}

impl Emitter<'_, '_> {
    // The class of the program that `expr` is an instance of, or that it
    // names when the flag is set.
    pub(super) fn class_of(&self, expr: &Expr) -> Result<Option<(usize, bool)>> {
        let ty = expr
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(expr.start())))?;
        // A value of a union with `Self` has the class that `rust_type` gives it,
        // also in a copy of the method for a subclass, which other members of
        // the union may not inherit from.
        let ty = aliases::expand(self.model.db(), ty);
        let enclosing = match ty {
            Type::Union(_) => self.defining.or(self.class),
            _ => self.class,
        };
        Ok(self.classes.exact(&self.model, ty, enclosing))
    }

    // Report whether `name` stands in the class that it names.
    pub(super) fn enclosed(&self, name: &ExprName) -> bool {
        self.class_body.is_none() && self.names_class(self.defining, name)
    }

    // Report whether `name` means the class that the class body being
    // emitted defines, which is not bound yet.
    pub(super) fn unbound(&self, name: &ExprName) -> bool {
        self.names_class(self.class_body, name)
    }

    fn names_class(&self, class: Option<usize>, name: &ExprName) -> bool {
        class.is_some_and(|class| {
            let class = &self.classes.entries[class];
            class.module == self.module
                && class.statement.name.as_str() == name.id.as_str()
                && class.statement.range().contains_range(name.range())
        })
    }

    // A class that did not declare, or whose name a rejected statement binds,
    // is in a rejected program, which reported it. Go on with ty's type.
    pub(super) fn undeclared_class(&self, node: &impl Ranged, inferred: RustType) -> Result<Typed> {
        if self.shared.rejected() || !self.poisoned.is_empty() {
            return Ok((quote!(unreachable!()), inferred));
        }
        bail!("{}: undeclared class", self.location(node.start()))
    }

    // Find the check for the class `expr` names. `cls` always holds a class.
    pub(super) fn class_guard(&mut self, expr: &Expr, verb: &str) -> Result<ClassGuard> {
        if let Expr::Subscript(subscript) = expr {
            let guard = self.class_guard(&subscript.value, verb)?;
            let arguments = self.check_bound(&subscript.slice)?;
            return Ok(match guard {
                ClassGuard::Declared(guard) if !arguments.is_empty() => {
                    ClassGuard::Declared(Some(quote!(#guard #arguments)))
                }
                guard => guard,
            });
        }
        if matches!(expr.inferred_type(&self.model), Some(Type::SubclassOf(_))) {
            return Ok(ClassGuard::Declared(None));
        }
        let Some((class, true)) = self.class_of(expr)? else {
            bail!("{}: not a class", self.location(expr.start()));
        };
        let class = &self.classes.entries[class];
        let declared = &self.shared.signatures;
        let name = class.key.as_str();
        let known = match declared.get(class.module) {
            Some(functions) => functions.contains_key(name),
            None => self.functions.contains_key(name),
        };
        if !known && self.shared.rejected() {
            return Ok(ClassGuard::Undeclared);
        }
        if matches!(class.scope, Scope::Function)
            && let Expr::Name(name) = expr
        {
            if self.poisoned.contains(name.id.as_str()) {
                return Ok(ClassGuard::Undeclared);
            }
            if self.locals.contains_key(name.id.as_str())
                || self.comprehension_variable(name.id.as_str()).is_some()
            {
                return Err(Unsupported::operation(
                    name,
                    format!("{verb} `{}` where a local variable shadows it", name.id),
                ));
            }
            let own = self.function.as_deref().is_some_and(|enclosing| {
                class.key == format!("{enclosing}.<locals>.{}", class.statement.name)
            });
            if own && !self.bound.contains(name.id.as_str()) {
                return Err(calls::unrun(name, verb));
            }
            return Ok(ClassGuard::Declared(None));
        }
        // The type gives the class that an alias names, so only the alias itself
        // needs a check.
        match expr {
            Expr::Name(name) if self.program.reads_alias_name(self.module, name) => {
                if self.poisoned.contains(name.id.as_str()) {
                    return Ok(ClassGuard::Undeclared);
                }
                return Ok(ClassGuard::Declared(self.guard(name)?));
            }
            Expr::Attribute(attr) => {
                let owner = self.program.module_of(self.module, &attr.value);
                if owner.is_some_and(|owner| self.program.names_alias(owner, &attr.attr)) {
                    return Ok(ClassGuard::Declared(Some(self.attribute_checks(attr)?)));
                }
            }
            _ => {}
        }
        let found = match expr {
            Expr::Name(name) => self.named_function(name, name, verb)?,
            Expr::Attribute(attr) => self.module_attribute_function(attr, attr, verb)?,
            _ => None,
        };
        Ok(found.map_or(ClassGuard::Undeclared, |(_, guard)| {
            ClassGuard::Declared(guard)
        }))
    }

    // The signature of the function `name` in the body of the class `owner`,
    // in the copy for objects of the class `concrete`.
    pub(super) fn method_signature(
        &mut self,
        owner: usize,
        concrete: usize,
        name: &str,
        role: Role,
    ) -> Option<Signature> {
        let class = &self.classes.entries[owner];
        let key = method_key(&class.key, name, role);
        let key = copy_key(key, owner, concrete);
        let sig = if class.module == self.module {
            self.functions.get(&key).cloned()
        } else {
            self.shared.signatures[class.module].get(&key).cloned()
        }?;
        // A copy that no code has called yet is not emitted.
        let copy = (class.module, key);
        if owner != concrete && !self.shared.inherited.contains(&copy) {
            Rc::make_mut(&mut self.shared.inherited).insert(copy);
            self.shared.retry = true;
        }
        Some(sig)
    }

    // The method `name` of each class that an object of `receivers` can have, or
    // `None` when a class does not have it or decorates it.
    pub(super) fn receiver_targets(
        &mut self,
        receivers: Receivers,
        name: &str,
    ) -> Option<Vec<Callee>> {
        let targets = match receivers {
            Receivers::Class(class) => self.targets(class, name, |concrete| concrete),
            Receivers::Union(union) => self.union_targets(union, name),
        }?;
        let decorated = |target: &Callee| {
            matches!(
                self.classes.lookup(target.class, name),
                Lookup::Function { owner, role, .. }
                    if self.classes.is_dynamic_method(owner, role, name)
            )
        };
        (!targets.iter().any(decorated)).then_some(targets)
    }

    // The function that `name` names on each class that an object of `class`
    // can have, for a call of the attribute `name` of `from` or its
    // subclasses.
    fn targets(
        &mut self,
        class: &'static Class,
        name: &str,
        lookup: impl Fn(usize) -> usize,
    ) -> Option<Vec<Callee>> {
        let classes: Vec<_> = if class.extended {
            self.program.classes.family(class.index).collect()
        } else {
            vec![class.index]
        };
        classes
            .into_iter()
            .map(|concrete| {
                let Lookup::Function { owner, role, .. } =
                    self.classes.lookup(lookup(concrete), name)
                else {
                    return None;
                };
                let sig = self.method_signature(owner, concrete, name, role)?;
                let passed = if role == Role::Method {
                    Passed::Bound
                } else {
                    Passed::Unused
                };
                Some(Callee {
                    class: concrete,
                    sig,
                    passed,
                })
            })
            .collect()
    }

    // Emit `emit` for the class of `object`, given the receivers and the handle.
    pub(super) fn dispatch(
        &mut self,
        at: TextSize,
        object: &TokenStream,
        receivers: Receivers,
        emit: impl FnMut(&mut Self, usize, TokenStream) -> Result<Typed>,
    ) -> Result<Typed> {
        match receivers {
            Receivers::Class(class) => self.dispatch_class(at, object, class, emit),
            Receivers::Union(union) => self.dispatch_union(at, object, union, emit),
        }
    }

    // Emit `emit` for each class of the families of the members of `union`,
    // testing the object's class in index order. A value of none of them
    // raises a type error.
    fn dispatch_union(
        &mut self,
        at: TextSize,
        object: &TokenStream,
        union: &'static Union,
        mut emit: impl FnMut(&mut Self, usize, TokenStream) -> Result<Typed>,
    ) -> Result<Typed> {
        let mut arms = Vec::new();
        for index in self.program.classes.concrete(Receivers::Union(union)) {
            arms.push((index, emit(self, index, quote!(object))?));
        }
        let ty = arms
            .iter()
            .map(|(_, (_, ty))| *ty)
            .reduce(RustType::join)
            .expect("a union has members");
        let mut chain = TokenStream::new();
        for (index, value) in arms {
            let binding = if mentions(&value.0, "object") {
                quote!(object)
            } else {
                quote!(_)
            };
            let class = format_ident!("C{index}");
            let value = stmt::ungroup(self.converted(value, ty, at)?);
            chain.extend(quote! {
                if let Some(#binding) = tagged.downcast::<rt::Object<crate::classes::#class>>() {
                    #value
                } else
            });
        }
        let mismatch = expr::mismatch();
        Ok((quote!({ let tagged = &#object; #chain #mismatch }), ty))
    }

    // Emit `emit` for the class of `object`, given the class and the handle.
    fn dispatch_class(
        &mut self,
        at: TextSize,
        object: &TokenStream,
        class: &'static Class,
        mut emit: impl FnMut(&mut Self, usize, TokenStream) -> Result<Typed>,
    ) -> Result<Typed> {
        if !class.extended {
            return emit(self, class.index, object.clone());
        }
        let family = format_ident!("E{}", class.index);
        let mut arms = Vec::new();
        // Two overrides can have results that share no single type but the one
        // that the class itself gives, so the join starts there.
        let mut ty = None;
        for concrete in self.program.classes.family(class.index).collect::<Vec<_>>() {
            let value = emit(self, concrete, quote!(object))?;
            if concrete == class.index {
                ty = Some(value.1);
            }
            arms.push((variant(concrete), value));
        }
        let ty = arms
            .iter()
            .map(|(_, (_, ty))| *ty)
            .fold(ty.expect("a class is in its own family"), RustType::join);
        let arms = arms
            .into_iter()
            .map(|(variant, value)| {
                let binding = if mentions(&value.0, "object") {
                    quote!(object)
                } else {
                    quote!(_)
                };
                let value = stmt::ungroup(self.converted(value, ty, at)?);
                Ok(quote!(crate::classes::#family::#variant(#binding) => #value,))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok((quote!((match &#object { #(#arms)* })), ty))
    }

    // Emit a call that builds an object or calls a method the program
    // defines, or return `None` for any other call.
    pub(super) fn class_call(
        &mut self,
        call: &ExprCall,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let called = self.called_class(call, inferred)?;
        let inferred = self.result_type(inferred);
        called
            .map(|value| calls::specialized(value, inferred))
            .transpose()
    }

    fn called_class(&mut self, call: &ExprCall, inferred: RustType) -> Result<Option<Typed>> {
        if let Expr::Attribute(attr) = call.func.as_ref()
            && analysis::is_super(&self.model, &attr.value)
        {
            return self.super_call(call, attr, inferred);
        }
        if let Some(called) = self.initialize_exception(call)? {
            return Ok(Some(called));
        }
        if self.union_of(&call.func).is_some() {
            return self.called_object(call, inferred).map(Some);
        }
        if let Some((_, false)) = self.class_of(&call.func)? {
            return self.called_object(call, inferred).map(Some);
        }
        if let Some((class, true)) = self.class_of(&call.func)? {
            let ClassGuard::Declared(guard) = self.class_guard(&call.func, "calling")? else {
                return self.undeclared_class(call, inferred).map(Some);
            };
            let object = self.construct(call, class, inferred)?;
            return Ok(Some(imports::guarded(guard, object)));
        }
        let Expr::Attribute(attr) = call.func.as_ref() else {
            return Ok(None);
        };
        if let Some(classes) = self.held_classes(&attr.value) {
            return self.call_through_class(call, attr, &classes, inferred);
        }
        if let Some(union) = self.union_of(&attr.value) {
            return self.called_union_method(call, attr, union, inferred);
        }
        let Some((class, on_class)) = self.class_of(&attr.value)? else {
            return Ok(None);
        };
        let name = self.classes.mangled(self.defining, &attr.attr);
        let dunder = name.parse::<Dunder>().ok();
        let text = dunder.filter(|dunder| dunder.converts_to_text());
        let role = match self.classes.lookup(class, &name) {
            Lookup::Function { role, .. } => Some(role),
            // What `object` or a built-in exception defines.
            Lookup::Instance if dunder == Some(Dunder::Init) => None,
            Lookup::Instance | Lookup::Exception(_) if text.is_some() => None,
            Lookup::Exception(_) if !on_class && analysis::exceptions::is_group_method(&name) => {
                return self
                    .group_method(attr, &call.arguments.args, inferred)
                    .map(Some);
            }
            _ if self.held_function(call) => return Ok(None),
            _ => None,
        };
        if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(&attr.value, "reading")? else {
                return self.undeclared_class(call, inferred).map(Some);
            };
            return self
                .unbound_call(call, guard, class, &name, inferred)
                .map(Some);
        }
        if let Some(text) = text {
            let (value, class) = self.object(&attr.value)?;
            return self.text_call(call, &value, class, text).map(Some);
        }
        let Some(role) = role else {
            return self.undeclared_class(call, inferred).map(Some);
        };
        if self.classes.is_metaclass(class) {
            return self.called_metaclass_method(call, attr, class, &name, inferred);
        }
        let (value, class) = self.object(&attr.value)?;
        if self.decorated(class, &name) {
            let selector = Selector::Object(Receivers::Class(class));
            let object = (attr.value.as_ref(), (value, selector));
            return self.call_decorated(call, &name, object, inferred).map(Some);
        }
        let Some(mut targets) = self.targets(class, &name, |concrete| concrete) else {
            return self.undeclared_class(call, inferred).map(Some);
        };
        let label = original(&targets[0].sig.name).to_owned();
        if class.extended {
            let selector = Selector::Object(Receivers::Class(class));
            let object = (attr.value.as_ref(), (value, selector));
            return self
                .invoke_dispatched(call, &label, object, &targets)
                .map(Some);
        }
        let sig = targets.remove(0).sig;
        if role == Role::Method {
            let receiver = Receiver::Object(&attr.value, (value, RustType::Object(class)));
            return self.invoke_on(call, sig, &label, &receiver).map(Some);
        }
        let effects = (!self.stable(&attr.value)).then(|| quote!(#value;));
        let called = self.invoke(call, sig, &label)?;
        Ok(Some(imports::guarded(effects, called)))
    }

    fn called_metaclass_method(
        &mut self,
        call: &ExprCall,
        attr: &ExprAttribute,
        class: usize,
        name: &str,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let (value, _) = self.borrowed(&attr.value)?;
        let Lookup::Function { owner, role, .. } = self.classes.lookup(class, name) else {
            return self.undeclared_class(call, inferred).map(Some);
        };
        let Some(sig) = self.method_signature(owner, class, name, role) else {
            return self.undeclared_class(call, inferred).map(Some);
        };
        let label = original(&sig.name).to_owned();
        if role == Role::Method {
            let receiver = Receiver::This((value, RustType::Class));
            return self.invoke_on(call, sig, &label, &receiver).map(Some);
        }
        self.invoke(call, sig, &label).map(Some)
    }

    // Call the method `attr` of an object of one of a union's classes. Return
    // `None` if a class lacks it.
    fn called_union_method(
        &mut self,
        call: &ExprCall,
        attr: &ExprAttribute,
        union: &'static Union,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let name = self.classes.mangled(self.defining, &attr.attr);
        let concrete = self.program.classes.concrete(Receivers::Union(union));
        // A decorated method or a function held in an attribute is called
        // as a value, which the class of each member decides.
        let tagged = concrete.iter().any(|&class| {
            matches!(
                self.classes.lookup(class, &name),
                Lookup::Function { owner, role, .. }
                    if self.classes.is_dynamic_method(owner, role, &name)
            ) || matches!(
                self.classes.lookup(class, &name),
                Lookup::Instance | Lookup::Value { .. }
            )
        });
        if tagged {
            let (value, receivers) = self.object_receivers(&attr.value)?;
            let object = (attr.value.as_ref(), (value, Selector::Object(receivers)));
            return self.call_decorated(call, &name, object, inferred).map(Some);
        }
        let methods = concrete
            .iter()
            .all(|&class| matches!(self.classes.lookup(class, &name), Lookup::Function { .. }));
        if !methods {
            if analysis::exceptions::is_group_method(&name)
                && concrete.iter().all(|&class| self.classes.is_group(class))
            {
                return self
                    .group_method(attr, &call.arguments.args, inferred)
                    .map(Some);
            }
            return Ok(None);
        }
        self.union_call(call, attr, union, inferred).map(Some)
    }

    // Call the method `attr` of an object of one of a union's classes. Each
    // class's method is found by the same rules as for one class, and the call
    // runs the method of the class that the object has.
    fn union_call(
        &mut self,
        call: &ExprCall,
        attr: &ExprAttribute,
        union: &'static Union,
        inferred: RustType,
    ) -> Result<Typed> {
        let name = self.classes.mangled(self.defining, &attr.attr);
        let Some(targets) = self.union_targets(union, &name) else {
            return self.undeclared_class(call, inferred);
        };
        let label = original(&targets[0].sig.name).to_owned();
        let (value, receivers) = self.object_receivers(&attr.value)?;
        let object = (attr.value.as_ref(), (value, Selector::Object(receivers)));
        self.invoke_dispatched(call, &label, object, &targets)
    }

    // The method `name` of each class of `union`, once per class and in index
    // order, or `None` when a class does not have it.
    fn union_targets(&mut self, union: &'static Union, name: &str) -> Option<Vec<Callee>> {
        let mut targets = Vec::new();
        for member in &union.members {
            targets.extend(self.targets(member, name, |concrete| concrete)?);
        }
        targets.sort_by_key(|target| target.class);
        targets.dedup_by_key(|target| target.class);
        Some(targets)
    }

    // Call the `__call__` of the object that `call` calls, which takes the
    // arguments of the call as a method takes them.
    fn called_object(&mut self, call: &ExprCall, inferred: RustType) -> Result<Typed> {
        if let Some(union) = self.union_of(&call.func) {
            let Some(targets) = self.union_targets(union, CALL) else {
                return self.undeclared_class(call, inferred);
            };
            let label = original(&targets[0].sig.name).to_owned();
            let (value, receivers) = self.object_receivers(&call.func)?;
            let object = (call.func.as_ref(), (value, Selector::Object(receivers)));
            return self.invoke_dispatched(call, &label, object, &targets);
        }
        let (value, class) = self.object(&call.func)?;
        let Some(mut targets) = self.targets(class, CALL, |concrete| concrete) else {
            return self.undeclared_class(call, inferred);
        };
        let label = original(&targets[0].sig.name).to_owned();
        if class.extended {
            let selector = Selector::Object(Receivers::Class(class));
            let object = (call.func.as_ref(), (value, selector));
            return self.invoke_dispatched(call, &label, object, &targets);
        }
        let sig = targets.remove(0).sig;
        let receiver = Receiver::Object(&call.func, (value, RustType::Object(class)));
        self.invoke_on(call, sig, &label, &receiver)
    }

    // Report whether an object of `class` can have a decorated or runtime-replaced method `name`.
    fn decorated(&self, class: &'static Class, name: &str) -> bool {
        self.program.classes.family(class.index).any(|class| {
            matches!(
                self.classes.lookup(class, name),
                Lookup::Function { owner, role, .. }
                    if self.classes.is_dynamic_method(owner, role, name)
            )
        })
    }

    // Read the function that an object holds in its attribute `name`, as an
    // `Option` that is empty for a class that defines a method instead. Return
    // `None` when every class defines a method.
    fn read_held(
        &mut self,
        node: &impl Ranged,
        object: &TokenStream,
        selector: Selector,
        name: &str,
    ) -> Result<Option<TokenStream>> {
        let holds = |lookup| matches!(lookup, Lookup::Instance | Lookup::Value { .. });
        let concrete = match selector {
            Selector::Object(receivers) => self.program.classes.concrete(receivers),
            Selector::Class(classes) => classes.to_vec(),
        };
        if !concrete
            .into_iter()
            .any(|class| holds(self.classes.lookup(class, name)))
        {
            return Ok(None);
        }
        let ty = RustType::Function.optional();
        let (held, _) =
            self.select(node.start(), object, selector, |scope, concrete, object| {
                if !holds(scope.classes.lookup(concrete, name)) {
                    return Ok((quote!(None), ty));
                }
                if let Selector::Class(_) = selector {
                    let function = RustType::Function;
                    let (read, _) =
                        scope.read_class(node, concrete, name, function, Consumption::Typed)?;
                    return Ok((quote!(Some(#read)), ty));
                }
                let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                let receiver = (&object, class);
                let function = RustType::Function;
                let (read, _) =
                    scope.read_member(node, receiver, name, function, Consumption::Typed)?;
                Ok((quote!(Some(#read)), ty))
            })?;
        Ok(Some(held))
    }

    // Call the method `name` of an object, which some of its classes decorate
    // or hold as a function. Each class calls its own, and a method of a
    // class that takes no object is called with the arguments alone.
    pub(super) fn call_decorated(
        &mut self,
        call: &ExprCall,
        name: &str,
        (object, (value, selector)): (&Expr, (TokenStream, Selector)),
        inferred: RustType,
    ) -> Result<Typed> {
        let mut statements = Sequence::default();
        let object = self.hold_code(&mut statements, "object", object, value);
        // Python reads the attribute before it evaluates the arguments, which can
        // store another function in it.
        if let Some(held) = self.read_held(call, &object, selector, name)? {
            statements.bind("held", held);
        }
        let passing = match self.passing(call)? {
            stored::Passing::Values { values, names } => {
                let held = values.into_iter().enumerate();
                let held = held.map(|(i, value)| statements.bind(&format!("a{i}"), value));
                let values = held.collect();
                stored::Passing::Values { values, names }
            }
            stored::Passing::Merged(merged) => {
                statements.run(quote!(let mut rest = rt::arguments::Arguments::new(#name);));
                statements.run(merged.into_iter().collect());
                stored::Passing::Merged(Vec::new())
            }
        };
        let at = call.start();
        let called = self.select(at, &object, selector, |scope, concrete, object| match scope
            .classes
            .lookup(concrete, name)
        {
            Lookup::Function { owner, role, .. }
                if scope.classes.is_dynamic_method(owner, role, name) =>
            {
                let (function, _) = scope.class_value(owner, name, RustType::Function);
                // Reading a function through its class binds no object.
                let object = matches!(selector, Selector::Object(_)).then(|| {
                    let ty = scope.program.classes.exact(concrete);
                    expr::boxed((quote!(#object.clone()), ty))
                });
                let callee = quote!(rt::Global::get(&#function));
                Ok((passing.call(&callee, object), RustType::Value))
            }
            Lookup::Function { owner, role, .. } => {
                let Some(sig) = scope.method_signature(owner, concrete, name, role) else {
                    return scope.undeclared_class(call, inferred);
                };
                let object = (role == Role::Method).then_some((object, concrete));
                scope.call_tagged(sig, object, &passing, at)
            }
            Lookup::Instance | Lookup::Value { .. } => {
                let callee = quote!(rt::object::present(held.as_ref())?);
                Ok((passing.call(&callee, None), RustType::Value))
            }
            _ => scope.undeclared_class(call, inferred),
        })?;
        let (code, ty) = expr::checked(expr::boxed(called), inferred)?;
        Ok((statements.value(code), ty))
    }

    #[allow(clippy::too_many_arguments)]
    fn metaclass_method_call(
        &mut self,
        call: &ExprCall,
        class: usize,
        meta: usize,
        owner: usize,
        role: Role,
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        if self.classes.is_dynamic_method(owner, role, name) {
            let passing = self.passing(call)?;
            let (function, _) = self.class_value(owner, name, RustType::Function);
            let cls = expr::boxed((class_values::program_class(class), RustType::Class));
            let code = passing.bound_in_place(&quote!(rt::Global::get(&#function)), cls, name);
            return expr::checked(code, inferred);
        }
        let Some(sig) = self.method_signature(owner, meta, name, role) else {
            return self.undeclared_class(call, inferred);
        };
        let receiver = if role == Role::Method {
            Receiver::This((class_values::program_class(class), RustType::Class))
        } else {
            Receiver::None
        };
        let label = original(&sig.name).to_owned();
        self.invoke_on(call, sig, &label, &receiver)
    }

    // Call a function that a class names, such as `Class.method(object)`,
    // after `guard`.
    pub(super) fn unbound_call(
        &mut self,
        call: &ExprCall,
        guard: Option<TokenStream>,
        class: usize,
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        let dunder = name.parse::<Dunder>().ok();
        let called = match self.classes.lookup(class, name) {
            Lookup::Function { owner, role, .. }
                if self.classes.is_dynamic_method(owner, role, name) =>
            {
                let passing = self.passing(call)?;
                let (function, _) = self.class_value(owner, name, RustType::Function);
                let code = passing.evaluated(&quote!(rt::Global::get(&#function)));
                expr::checked(code, inferred)?
            }
            Lookup::Function {
                owner,
                role: Role::Method,
                ..
            } => {
                let Some(object) = call.arguments.args.first() else {
                    return Err(without_object(call));
                };
                if object.is_starred_expr() {
                    return Err(without_object(call));
                }
                let (value, own) = self.object(object)?;
                // `Self` of a class method names an object of the class that
                // defines it, and `cls` can be a class that inherits from that.
                let own = RustType::Object(own);
                let base = self.program.classes.object(owner);
                let narrows = expr::casts(own, base);
                let value = if narrows {
                    quote!((#value).clone())
                } else {
                    value
                };
                let (value, RustType::Object(own)) = expr::cast((value, own), base)? else {
                    unreachable!("an object stays one")
                };
                let Some(targets) = self.targets(own, name, |_| class) else {
                    return self.undeclared_class(call, inferred);
                };
                let label = original(&targets[0].sig.name).to_owned();
                if let [target] = targets.as_slice()
                    && !narrows
                {
                    return Ok(imports::guarded(
                        guard,
                        self.invoke(call, target.sig.clone(), &label)?,
                    ));
                }
                // The object is the first argument of the call, not a receiver.
                let mut targets = targets;
                for target in &mut targets {
                    target.passed = Passed::Explicit;
                }
                let selector = Selector::Object(Receivers::Class(own));
                let object = (object, (value, selector));
                self.invoke_dispatched(call, &label, object, &targets)?
            }
            Lookup::Function { owner, role, .. } => {
                let Some(sig) = self.method_signature(owner, class, name, role) else {
                    return self.undeclared_class(call, inferred);
                };
                let label = original(&sig.name).to_owned();
                self.invoke(call, sig, &label)?
            }
            Lookup::Exception(builtin) if dunder == Some(Dunder::Init) => {
                self.initialize_first(call, builtin)?
            }
            Lookup::Instance if dunder == Some(Dunder::Init) => match call.arguments.args.first() {
                Some(object) if !object.is_starred_expr() => {
                    let held = self.hold(object)?;
                    let called = self.initialize_object(call, 1, inferred)?;
                    imports::guarded(held, called)
                }
                _ => return Err(without_object(call)),
            },
            Lookup::Instance
                if let Some((meta, Lookup::Function { owner, role, .. })) =
                    self.classes.lookup_metaclass(class, name) =>
            {
                self.metaclass_method_call(call, class, meta, owner, role, name, inferred)?
            }
            Lookup::Instance | Lookup::Exception(_)
                if let Some(text) = dunder.filter(|dunder| dunder.converts_to_text()) =>
            {
                match call.arguments.args.as_ref() {
                    [object]
                        if !object.is_starred_expr()
                            && matches!(self.ty(object)?, RustType::Object(_)) =>
                    {
                        let (value, own) = self.object(object)?;
                        self.dispatch(
                            call.start(),
                            &value,
                            Receivers::Class(own),
                            |_, _, object| Ok(default_text(&object, text)),
                        )?
                    }
                    _ => return Err(without_object(call)),
                }
            }
            _ => return self.undeclared_class(call, inferred),
        };
        Ok(imports::guarded(guard, called))
    }

    // Call the `__str__` or `__repr__` of an object of `class`.
    fn text_call(
        &mut self,
        call: &ExprCall,
        receiver: &TokenStream,
        class: &'static Class,
        name: Dunder,
    ) -> Result<Typed> {
        self.dispatch(
            call.start(),
            receiver,
            Receivers::Class(class),
            |scope, concrete, object| {
                let Lookup::Function { owner, .. } = scope.classes.lookup(concrete, name.into())
                else {
                    return Ok(default_text(&object, name));
                };
                let sig = scope.method_signature(owner, concrete, name.into(), Role::Method);
                let Some(sig) = sig else {
                    return scope.undeclared_class(call, RustType::String);
                };
                scope.accessor(call.start(), sig, &object, concrete, Vec::new())
            },
        )
    }

    // The object that the method being emitted runs for, which `super()`
    // reads from the first parameter.
    fn this(&mut self, node: &impl Ranged, owned: bool) -> Result<Typed> {
        let class = self.class.expect("a method has a class");
        let object = if self.classes.is_metaclass(class) {
            RustType::Class
        } else {
            self.program.classes.exact(class)
        };
        self.first_parameter(node.range(), owned)
            .filter(|(_, ty)| *ty == object)
            .ok_or_else(|| {
                Unsupported::operation(
                    node,
                    "`super()` after the method rebinds its first parameter",
                )
            })
    }

    // Call `object.__init__`, which does nothing but reject any argument after
    // the `leading` ones.
    fn initialize_object(
        &mut self,
        call: &ExprCall,
        leading: usize,
        inferred: RustType,
    ) -> Result<Typed> {
        let done = (quote!(()), RustType::None);
        if call.arguments.args.len() == leading && call.arguments.keywords.is_empty() {
            return Ok(done);
        }
        match self.pass_nothing(call, "object.__init__", leading)? {
            Some(checks) => Ok(imports::guarded(Some(checks), done)),
            None => self.undeclared_class(call, inferred),
        }
    }

    // Call a function that `super()` finds in a base class.
    fn super_call(
        &mut self,
        call: &ExprCall,
        attr: &ExprAttribute,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let (Some(class), Some(defining)) = (self.class, self.defining) else {
            bail!("{}: super() outside a class", self.location(call.start()));
        };
        let name = self.classes.mangled(self.defining, &attr.attr);
        let dunder = name.parse::<Dunder>().ok();
        let called = match self.classes.lookup_after(class, defining, &name) {
            Lookup::Function { owner, role, .. }
                if self.classes.is_dynamic_method(owner, role, &name) =>
            {
                let object = expr::boxed(self.this(attr, true)?);
                let passing = self.passing(call)?;
                let (function, _) = self.class_value(owner, &name, RustType::Function);
                let callee = quote!(rt::Global::get(&#function));
                let code = passing.bound_in_place(&callee, object, name.as_str());
                expr::checked(code, inferred)
            }
            Lookup::Function { owner, role, .. } => {
                let Some(sig) = self.method_signature(owner, class, &name, role) else {
                    return self.undeclared_class(call, inferred).map(Some);
                };
                let receiver = if role == Role::Method {
                    let owned = !sig.borrowed[0];
                    Receiver::This(self.this(attr, owned)?)
                } else {
                    Receiver::None
                };
                let label = original(&sig.name).to_owned();
                self.invoke_super(call, sig, &label, &receiver, class != defining)
            }
            Lookup::Exception(builtin) if dunder == Some(Dunder::Init) => {
                let object = self.this(attr, false)?;
                self.initialize(&object, builtin, &call.arguments.args)
            }
            Lookup::Instance
                if self.classes.is_metaclass(class) && dunder == Some(Dunder::Call) =>
            {
                let (cls, _) = self.this(attr, false)?;
                let passing = self.passing(call)?;
                expr::checked(passing.evaluated_type(&cls), inferred)
            }
            Lookup::Instance if self.classes.is_metaclass(class) && dunder == Some(Dunder::New) => {
                let mut effects = TokenStream::new();
                for arg in &call.arguments.args {
                    let (val, _) = self.expr(arg)?;
                    effects.extend(quote!(let _ = #val;));
                }
                for kw in &call.arguments.keywords {
                    let (val, _) = self.expr(&kw.value)?;
                    effects.extend(quote!(let _ = #val;));
                }
                let created = (quote!({ #effects rt::Class::creating()? }), RustType::Class);
                let code = self.converted(created, inferred, call.start())?;
                Ok((code, inferred))
            }
            Lookup::Instance
                if self.classes.is_metaclass(class) && dunder == Some(Dunder::Init) =>
            {
                let mut effects = TokenStream::new();
                for arg in &call.arguments.args {
                    let (val, _) = self.expr(arg)?;
                    effects.extend(quote!(let _ = #val;));
                }
                for kw in &call.arguments.keywords {
                    let (val, _) = self.expr(&kw.value)?;
                    effects.extend(quote!(let _ = #val;));
                }
                Ok((quote!({ #effects }), RustType::None))
            }
            Lookup::Instance if dunder == Some(Dunder::Init) => {
                self.initialize_object(call, 0, inferred)
            }
            Lookup::Instance | Lookup::Exception(_) if dunder == Some(Dunder::InitSubclass) => {
                self.end_init_subclass(call, inferred)
            }
            Lookup::Instance | Lookup::Exception(_)
                if let Some(text) = dunder.filter(|dunder| dunder.converts_to_text()) =>
            {
                let (object, _) = self.this(attr, false)?;
                Ok(default_text(&object, text))
            }
            Lookup::Exception(_) if analysis::exceptions::is_group_method(&name) => {
                let (object, _) = self.this(attr, true)?;
                self.super_group_method(attr, &object, &call.arguments.args, inferred)
            }
            _ if self.held_function(call) => return Ok(None),
            _ => self.undeclared_class(call, inferred),
        };
        called.map(Some)
    }

    // Report whether a call calls a value that is a function.
    fn held_function(&self, call: &ExprCall) -> bool {
        matches!(self.ty(call.func.as_ref()), Ok(RustType::Function))
    }

    // An override can return a narrower type than the method it replaces, and
    // a copied method calls the override directly. Give the value the type
    // that ty saw where the method was defined.
    pub(super) fn widened(&self, value: Typed, inferred: RustType, at: TextSize) -> Result<Typed> {
        let narrower = value.1 != inferred
            && (inferred == RustType::Iterable || inferred.join(value.1) == inferred);
        if self.class == self.defining || !narrower {
            return Ok(value);
        }
        let none = value.1 == RustType::None;
        let mut code = self.converted(value, inferred, at)?;
        // A `None` alone does not tell Rust its type.
        if none && matches!(inferred, RustType::Optional(_)) {
            code = quote!(<#inferred>::from(#code));
        }
        Ok((code, inferred))
    }

    // Read an attribute that `super()` finds in a base class.
    fn super_member(
        &mut self,
        attr: &ExprAttribute,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let (Some(class), Some(defining)) = (self.class, self.defining) else {
            bail!("{}: super() outside a class", self.location(attr.start()));
        };
        let name = self.classes.mangled(self.defining, &attr.attr);
        match self.classes.lookup_after(class, defining, &name) {
            Lookup::Value { owner, .. } => {
                self.read_class_value(owner, &name, narrowed, consumption)
            }
            Lookup::Property { owner } => {
                let Some(sig) = self.method_signature(owner, class, &name, Role::Getter) else {
                    return self.undeclared_class(attr, narrowed);
                };
                let (object, _) = self.this(attr, false)?;
                self.accessor(attr.start(), sig, &object, class, Vec::new())
            }
            Lookup::Descriptor(desc) => {
                if self.class_parameter.is_some() {
                    self.read_descriptor_class(attr, class, &name, desc, narrowed, consumption)
                } else {
                    let (object, _) = self.this(attr, false)?;
                    let RustType::Object(exact) = self.program.classes.exact(class) else {
                        unreachable!("a class has objects");
                    };
                    self.read_descriptor_instance(
                        attr,
                        (&object, exact),
                        &name,
                        desc,
                        narrowed,
                        consumption,
                    )
                }
            }
            _ => self.undeclared_class(attr, narrowed),
        }
    }

    // The statement that holds the value of `expr` until the end of a call, if
    // evaluating it has any effect.
    fn hold(&mut self, expr: &Expr) -> Result<Option<TokenStream>> {
        if self.stable(expr) {
            return Ok(None);
        }
        let (value, _) = self.expr(expr)?;
        Ok(Some(quote!(let object = #value;)))
    }

    pub(super) fn construct(
        &mut self,
        call: &ExprCall,
        class: usize,
        inferred: RustType,
    ) -> Result<Typed> {
        if let Some(meta) = self.classes.metaclass(class)
            && let Lookup::Function { owner, role, .. } =
                self.classes.lookup(meta, Dunder::Call.into())
        {
            self.call_later([class], call);
            let Some(sig) = self.method_signature(owner, meta, Dunder::Call.into(), role) else {
                return self.undeclared_class(call, inferred);
            };
            let label = self.classes.entries[class].statement.name.to_string();
            let receiver = Receiver::This((class_values::program_class(class), RustType::Class));
            let called = self.invoke_on(call, sig, &label, &receiver)?;
            return if called.1 == inferred {
                Ok(called)
            } else {
                expr::checked(expr::boxed(called), inferred)
            };
        }
        if self.classes.entries[class].enumeration.is_some() {
            return self.member_by_value(call, class);
        }
        let (owner, role) = match self.classes.lookup(class, Dunder::Init.into()) {
            Lookup::Function { owner, role, .. } => (owner, role),
            Lookup::Instance if call.arguments.is_empty() => {
                return Ok((new(class), self.program.classes.exact(class)));
            }
            Lookup::Instance => {
                let name = self.classes.entries[class].statement.name.as_str();
                let Some(checks) = self.pass_nothing(call, name, 0)? else {
                    return self.undeclared_class(call, inferred);
                };
                let object = (new(class), self.program.classes.exact(class));
                return Ok(imports::guarded(Some(checks), object));
            }
            Lookup::Exception(builtin) => {
                return self.instantiate(class, builtin, &call.arguments.args);
            }
            _ => return self.undeclared_class(call, inferred),
        };
        let Some(sig) = self.method_signature(owner, class, Dunder::Init.into(), role) else {
            return self.undeclared_class(call, inferred);
        };
        let label = self.classes.entries[class].statement.name.to_string();
        self.invoke_on(call, sig, &label, &Receiver::New(class))
    }

    // The object or union of objects that `expr` evaluates to, borrowed. An
    // expression of a union type holds a tagged value, which a value stored as
    // one of its classes is tagged into, cloning the handle of a stored place.
    pub(super) fn object_receivers(&mut self, expr: &Expr) -> Result<(TokenStream, Receivers)> {
        let union = self.union_of(expr);
        match (self.borrowed(expr)?, union) {
            ((code, ty), Some(union)) => {
                let tagged = match ty {
                    ty if ty.is_tagged() => code,
                    RustType::Optional(inner) => {
                        expr::boxed((quote!(#code.clone().unwrap()), *inner))
                    }
                    _ => expr::boxed((quote!(#code.clone()), ty)),
                };
                Ok((tagged, Receivers::Union(union)))
            }
            ((value, RustType::Object(class)), None) => Ok((value, Receivers::Class(class))),
            ((value, RustType::Union(union)), None) => Ok((value, Receivers::Union(union))),
            _ => bail!("{}: expected an object", self.location(expr.start())),
        }
    }

    // An object whose attributes or methods the code uses. A local that
    // holds `None` too gives a reference, which spares a copy of the handle.
    pub(super) fn object(&mut self, expr: &Expr) -> Result<(TokenStream, &'static Class)> {
        let narrowed = self.ty(expr)?;
        if let Expr::Name(name) = expr
            && let Some((place, storage @ RustType::Optional(&RustType::Object(class)))) =
                self.stored(name)
            && !expr::casts(storage, narrowed)
            && matches!(narrowed, RustType::Object(_))
        {
            return Ok((quote!(#place.as_ref().unwrap()), class));
        }
        match self.borrowed(expr)? {
            (value, RustType::Object(class)) => Ok((value, class)),
            _ => bail!("{}: expected an object", self.location(expr.start())),
        }
    }

    // The storage of an attribute of the instances of `class`, widened to
    // also hold `ty`, with the field that holds it.
    pub(super) fn attribute_storage(
        &mut self,
        class: usize,
        name: &str,
        ty: RustType,
    ) -> (Ident, RustType) {
        let home = self.classes.home(class, name);
        let shared = &mut *self.shared;
        let count = shared.attributes.len();
        let key = (home, name.to_owned());
        let stored = shared.attributes.get(&key).copied();
        let (slot, storage) = stored.unwrap_or((count, ty));
        let joined = storage.join(ty);
        if stored != Some((slot, joined)) {
            shared.retry |= stored.is_some();
            Rc::make_mut(&mut shared.attributes).insert(key, (slot, joined));
        }
        (format_ident!("a{slot}"), joined)
    }

    // The path and storage of the value that the body of `class` gives
    // `name`, widened to also hold `ty`.
    pub(super) fn class_value(&mut self, class: usize, name: &str, ty: RustType) -> Typed {
        let class = &self.classes.entries[class];
        let key = format!("{}.{name}", class.key);
        let (path, _) = self.global(class.module, &key, ty);
        let storage = self.widen_global(class.module, &key, ty);
        (path, storage)
    }

    // Report whether the instances of every subclass of `class` alone hold
    // the attribute `name`, which one field then stores.
    fn uniform(&self, class: &'static Class, name: &str) -> bool {
        let home = self.classes.home(class.index, name);
        !class.extended
            || self.program.classes.family(class.index).all(|class| {
                self.classes.declares(class, name)
                    && matches!(self.classes.lookup(class, name), Lookup::Instance)
                    && self.classes.home(class, name) == home
            })
    }

    // Read the attribute `name` that a class pattern tests from an instance of
    // `class` at `receiver`. Only some of the subclasses may have it.
    pub(super) fn pattern_attribute(
        &mut self,
        node: &impl Ranged,
        receiver: &TokenStream,
        class: &'static Class,
        name: &str,
    ) -> Result<Typed> {
        let builtin = |class| matches!(self.classes.lookup(class, name), Lookup::Exception(_));
        if self.program.classes.family(class.index).all(builtin) {
            return exceptions::inherited(&(receiver.clone(), RustType::Object(class)), name);
        }
        if !self.uniform(class, name) {
            return self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                        unreachable!("a class has objects");
                    };
                    scope.pattern_attribute(node, &object, class, name)
                },
            );
        }
        let ty = class_patterns::attribute_type(self.program, self.classes, class.index, name);
        let Some(ty) = ty else {
            // Only other subclasses of the pattern's class set the attribute.
            let missing = quote!(rt::Exception::raised(
                rt::ExceptionKind::AttributeError,
                None
            ));
            return Ok((expr::raised(&missing, RustType::Value), RustType::Value));
        };
        let scope = self.program.classes.scope(Some(class.index));
        let environment = self.model.program_environment();
        let ty = rust_type::to_rust_type(self.model.db(), &environment, scope, ty)?;
        self.read_member(node, (receiver, class), name, ty, Consumption::Tagged)
    }

    // Read the attribute `name` of an instance of `class` at `receiver`.
    pub(super) fn read_member(
        &mut self,
        node: &impl Ranged,
        (receiver, class): (&TokenStream, &'static Class),
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        if !self.uniform(class, name) {
            let read = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                        unreachable!("a class has objects");
                    };
                    scope.read_member(node, (&object, class), name, narrowed, Consumption::Tagged)
                },
            )?;
            return narrow(read, narrowed, consumption);
        }
        let stored = match self.classes.lookup(class.index, name) {
            Lookup::Instance if !self.classes.declares(class.index, name) => {
                self.read_undeclared((receiver, class), name)
            }
            Lookup::Instance => {
                let (id, storage) = self.attribute_storage(class.index, name, narrowed);
                let code = if class.extended {
                    quote!(({ let object = &#receiver; object.#id().get(object.class(), #name)? }))
                } else {
                    let description = description(class.index);
                    quote!(#receiver.#id.get(&#description, #name)?)
                };
                (code, storage)
            }
            Lookup::Value { owner, instance } => {
                if !instance {
                    return self.read_class_value(owner, name, narrowed, consumption);
                }
                let (_, storage) = self.class_value(owner, name, narrowed);
                let (id, storage) = self.attribute_storage(class.index, name, storage);
                let (path, _) = self.class_value(owner, name, storage);
                (quote!(#receiver.#id.or_class(&#path)), storage)
            }
            Lookup::Property { owner } => {
                let sig = self.method_signature(owner, class.index, name, Role::Getter);
                let Some(sig) = sig else {
                    return self.undeclared_class(node, narrowed);
                };
                self.accessor(node.start(), sig, receiver, class.index, Vec::new())?
            }
            Lookup::Descriptor(desc) => {
                return self.read_descriptor_instance(
                    node,
                    (receiver, class),
                    name,
                    desc,
                    narrowed,
                    consumption,
                );
            }
            Lookup::Function { owner, role, .. } if reads_as_value(role) => {
                let Some(item) = self.method_item(node, owner, class.index, name, role)? else {
                    return self.undeclared_class(node, narrowed);
                };
                if matches!(role, Role::Method | Role::Decorated) {
                    let object = (quote!(#receiver.clone()), RustType::Object(class));
                    let object = self.converted(object, RustType::Value, node.start())?;
                    (quote!(#item.bind(#object)), RustType::Function)
                } else {
                    (quote!({ let _ = &#receiver; #item }), RustType::Function)
                }
            }
            _ => return self.undeclared_class(node, narrowed),
        };
        narrow(stored, narrowed, consumption)
    }

    // The union that the object of `expr` is one of, when its type is a union
    // of classes.
    pub(super) fn union_of(&self, expr: &Expr) -> Option<&'static Union> {
        match self.ty(expr) {
            Ok(RustType::Union(union)) => Some(union),
            _ => None,
        }
    }

    // Read the attribute `name` of an object that one of several classes
    // defines, each with its own attribute.
    fn read_union(
        &mut self,
        node: &impl Ranged,
        union: &'static Union,
        receiver: &TokenStream,
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let read = self.dispatch(
            node.start(),
            receiver,
            Receivers::Union(union),
            |scope, concrete, object| {
                let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                // A built-in exception class defines the attribute for its subclasses.
                if let Lookup::Exception(_) = scope.classes.lookup(concrete, name) {
                    let exception = (object, RustType::Object(class));
                    let read = exceptions::inherited(&exception, name)?;
                    return Ok(read);
                }
                scope.read_member(node, (&object, class), name, narrowed, Consumption::Tagged)
            },
        )?;
        narrow(read, narrowed, consumption)
    }

    // Read the value that the body of the class `owner` gives `name`.
    pub(super) fn read_class_value(
        &mut self,
        owner: usize,
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let (path, storage) = self.class_value(owner, name, narrowed);
        let read = (quote!(rt::Global::get(&#path)), storage);
        narrow(read, narrowed, consumption)
    }

    // Read the attribute `name` of the class at `class` itself.
    pub(super) fn read_class(
        &mut self,
        node: &impl Ranged,
        class: usize,
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        match self.classes.lookup(class, name) {
            Lookup::Value { owner, .. } => {
                self.read_class_value(owner, name, narrowed, consumption)
            }
            Lookup::Descriptor(desc) => {
                self.read_descriptor_class(node, class, name, desc, narrowed, consumption)
            }
            Lookup::Function { owner, role, .. } if reads_as_value(role) => {
                let Some(item) = self.method_item(node, owner, class, name, role)? else {
                    return self.undeclared_class(node, narrowed);
                };
                narrow((item, RustType::Function), narrowed, consumption)
            }
            Lookup::Instance
                if let Some((meta, meta_lookup)) = self.classes.lookup_metaclass(class, name) =>
            {
                match meta_lookup {
                    Lookup::Value { owner, .. } => {
                        self.read_class_value(owner, name, narrowed, consumption)
                    }
                    Lookup::Descriptor(desc) => {
                        self.read_descriptor_class(node, meta, name, desc, narrowed, consumption)
                    }
                    Lookup::Function { owner, role, .. } if reads_as_value(role) => {
                        let Some(item) = self.method_item(node, owner, meta, name, role)? else {
                            return self.undeclared_class(node, narrowed);
                        };
                        let value = if matches!(role, Role::Method | Role::Decorated) {
                            let cls = class_values::program_class(class);
                            quote!(#item.bind(rt::Value::Class(#cls)))
                        } else {
                            item
                        };
                        narrow((value, RustType::Function), narrowed, consumption)
                    }
                    _ => self.undeclared_class(node, narrowed),
                }
            }
            _ => self.undeclared_class(node, narrowed),
        }
    }

    // Read a user-defined descriptor through an instance, respecting Python's
    // descriptor protocol: data descriptors with `__get__` override instance
    // storage; non-data descriptors (and data descriptors without `__get__`)
    // yield to a set instance attribute.
    fn read_descriptor_instance(
        &mut self,
        node: &impl Ranged,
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
    fn read_descriptor_class(
        &mut self,
        node: &impl Ranged,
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
    pub(super) fn write_descriptor(
        &mut self,
        node: &impl Ranged,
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
    pub(super) fn delete_descriptor(
        &mut self,
        node: &impl Ranged,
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

    // Call an accessor of a property with the instance at `receiver`.
    pub(super) fn accessor(
        &mut self,
        at: TextSize,
        sig: Signature,
        receiver: &TokenStream,
        class: usize,
        mut values: Vec<Typed>,
    ) -> Result<Typed> {
        let object = if sig.borrowed[0] {
            receiver.clone()
        } else {
            quote!(#receiver.clone())
        };
        let object = (object, self.program.classes.exact(class));
        // A call that gives no argument for a parameter passes its default.
        for index in values.len() + 1..sig.params.len() {
            values.push(match sig.kind(index) {
                Some(Kind::Variadic) => (quote!(PyTuple::new(Vec::new())), RustType::Tuple),
                Some(Kind::Keywords) => (quote!(PyDict::new()), RustType::Dict),
                _ => self.fallback(&sig, index, at)?,
            });
        }
        let arguments: Vec<_> = iter::once(object)
            .chain(values)
            .map(|value| Some((at, value)))
            .collect();
        let count = arguments.len();
        if sig.params.len() != count {
            bail!("{}: accessor with other parameters", self.location(at));
        }
        self.call_copy(sig, arguments, &vec![true; count], &vec![None; count])
    }

    // Read an attribute of an object or a class, or return `None` when
    // `attr` reads neither.
    pub(super) fn member(
        &mut self,
        attr: &ExprAttribute,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Option<Typed>> {
        if attr.ctx.is_load() && matches!(consumption, Consumption::Typed) {
            self.check_attribute(attr)?;
        }
        if analysis::is_super(&self.model, &attr.value) {
            return self.super_member(attr, narrowed, consumption).map(Some);
        }
        if let Some(classes) = self.held_classes(&attr.value) {
            let class = self.inspected(&attr.value)?;
            let name = self.classes.mangled(self.defining, &attr.attr);
            return self
                .read_through_class(attr, (&class, &classes), &name, narrowed, consumption)
                .map(Some);
        }
        if let Some((exception, attribute)) = self.exception_attribute(attr)? {
            let read = exceptions::read(&exception, attribute);
            return narrow(read, narrowed, consumption).map(Some);
        }
        if let Some(union) = self.union_of(&attr.value) {
            let name = self.classes.mangled(self.defining, &attr.attr);
            let (receiver, _) = self.object_receivers(&attr.value)?;
            return self
                .read_union(attr, union, &receiver, &name, narrowed, consumption)
                .map(Some);
        }
        let Some((class, on_class)) = self.class_of(&attr.value)? else {
            return Ok(None);
        };
        let name = self.classes.mangled(self.defining, &attr.attr);
        if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(&attr.value, "reading")? else {
                return self.undeclared_class(attr, narrowed).map(Some);
            };
            let read = self.read_class(attr, class, &name, narrowed, consumption)?;
            return Ok(Some(imports::guarded(guard, read)));
        }
        let (receiver, class) = self.object(&attr.value)?;
        if !class.extended
            && let Lookup::Value {
                instance: false, ..
            } = self.classes.lookup(class.index, &name)
        {
            let effects = (!self.stable(&attr.value)).then(|| quote!(#receiver;));
            let read = self.read_class(attr, class.index, &name, narrowed, consumption)?;
            return Ok(Some(imports::guarded(effects, read)));
        }
        self.read_member(attr, (&receiver, class), &name, narrowed, consumption)
            .map(Some)
    }

    // Reject a value that no attribute can store.
    pub(super) fn storable(node: &impl Ranged, ty: RustType) -> Result<()> {
        if matches!(ty, RustType::Callable(_) | RustType::Iterable) {
            return Err(Unsupported::planned(
                node,
                "storing a borrowed function or an `Iterable` in an attribute",
            ));
        }
        Ok(())
    }

    // Set the attribute `name` of an instance of `class` at `receiver`.
    fn write_member(
        &mut self,
        node: &impl Ranged,
        (receiver, class): (&TokenStream, &'static Class),
        name: &str,
        value: Typed,
    ) -> Result<()> {
        Self::storable(node, value.1)?;
        if let Lookup::Descriptor(_) = self.classes.lookup(class.index, name) {
            let (code, _) = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let Lookup::Descriptor(desc) = scope.classes.lookup(concrete, name) else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    scope.write_descriptor(node, &object, concrete, name, desc, value.clone())
                },
            )?;
            let code = stmt::ungroup(code);
            self.push(quote!(#code;));
            return Ok(());
        }
        if let Lookup::Property { .. } = self.classes.lookup(class.index, name) {
            let (code, _) = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let Lookup::Property { owner } = scope.classes.lookup(concrete, name) else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    let sig = scope.method_signature(owner, concrete, name, Role::Setter);
                    let Some(sig) = sig else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    let general = scope.classes.lookup(class.index, name);
                    let general = match general {
                        Lookup::Property { owner } => {
                            scope.method_signature(owner, class.index, name, Role::Setter)
                        }
                        _ => None,
                    };
                    let general = general.map_or(RustType::None, |sig| sig.params[1]);
                    let value = dispatch::override_argument(&sig, 1, value.clone(), general, node)?;
                    scope.accessor(node.start(), sig, &object, concrete, vec![value])
                },
            )?;
            let code = stmt::ungroup(code);
            self.push(quote!(#code;));
            return Ok(());
        }
        // An instance's own value hides the one its class has.
        for class in self.program.classes.family(class.index).collect::<Vec<_>>() {
            match self.classes.lookup(class, name) {
                Lookup::Value { owner, .. } => {
                    self.class_value(owner, name, value.1);
                }
                Lookup::Instance => {}
                _ => {
                    self.undeclared_class(node, RustType::None)?;
                    return Ok(());
                }
            }
        }
        let (id, storage) = self.attribute_storage(class.index, name, value.1);
        let value = stmt::ungroup(self.converted(value, storage, node.start())?);
        let place = field(receiver, class, &id);
        self.push(quote!(#place.set(#value);));
        Ok(())
    }

    // Set the attribute `name` of an object of one of several classes. The
    // value is evaluated once, before the class of the object is tested.
    fn write_union(
        &mut self,
        node: &ExprAttribute,
        receiver: &TokenStream,
        union: &'static Union,
        name: &str,
        value: Typed,
    ) -> Result<()> {
        Self::storable(node, value.1)?;
        let ty = value.1;
        let (code, _) = self.dispatch(
            node.start(),
            receiver,
            Receivers::Union(union),
            |scope, concrete, object| {
                let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                let block = scope.capture(|scope| {
                    let written = (quote!(written.clone()), ty);
                    // Another member of the union defines the attribute itself.
                    if let Lookup::Exception(_) = scope.classes.lookup(concrete, name)
                        && let Some(attribute) = Attribute::named(name)
                    {
                        let exception = (object, RustType::Object(class));
                        return scope.write_exception(node, &exception, attribute, written);
                    }
                    scope.write_member(node, (&object, class), name, written)
                })?;
                Ok((quote!({ #block }), RustType::None))
            },
        )?;
        let (value, _) = value;
        let code = stmt::ungroup(code);
        self.push(quote!({ let written = #value; #code; }));
        Ok(())
    }

    // Set the attribute `name` of the class at `class` itself.
    pub(super) fn write_class(
        &mut self,
        node: &impl Ranged,
        class: usize,
        name: &str,
        value: Typed,
    ) -> Result<()> {
        Self::storable(node, value.1)?;
        let (owner, storage_hint) = match self.classes.lookup(class, name) {
            Lookup::Value { owner, .. } | Lookup::Descriptor(Descriptor { owner, .. }) => {
                (owner, value.1)
            }
            Lookup::Function { owner, role, .. }
                if self.classes.is_dynamic_method(owner, role, name) =>
            {
                (owner, RustType::Function)
            }
            _ => {
                self.undeclared_class(node, RustType::None)?;
                return Ok(());
            }
        };
        let (path, storage) = self.class_value(owner, name, storage_hint);
        let value = stmt::ungroup(self.converted(value, storage, node.start())?);
        self.push(quote!(rt::Global::store(&#path, #value);));
        Ok(())
    }

    // What an attribute target sets, unless its class did not declare.
    fn target(&mut self, attr: &ExprAttribute) -> Result<Option<Target>> {
        if let Some(classes) = self.held_classes(&attr.value) {
            return Ok(Some(Target::Held(self.inspected(&attr.value)?, classes)));
        }
        if let Some((exception, attribute)) = self.exception_attribute(attr)? {
            return Ok(Some(Target::Exception(exception, attribute)));
        }
        if let Some(union) = self.union_of(&attr.value) {
            let (receiver, _) = self.object_receivers(&attr.value)?;
            return Ok(Some(Target::Union(receiver, union)));
        }
        let Some((class, on_class)) = self.class_of(&attr.value)? else {
            bail!(
                "{}: unsupported assignment target",
                self.location(attr.start())
            );
        };
        if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(&attr.value, "reading")? else {
                return Ok(None);
            };
            self.push(quote!(#guard));
            return Ok(Some(Target::Class(class)));
        }
        let (receiver, class) = self.object(&attr.value)?;
        Ok(Some(Target::Object(receiver, class)))
    }

    fn write(&mut self, attr: &ExprAttribute, target: &Target, value: Typed) -> Result<()> {
        let name = self.classes.mangled(self.defining, &attr.attr);
        match target {
            Target::Class(class) => self.write_class(attr, *class, &name, value),
            Target::Held(class, classes) => {
                self.write_through_class(attr, (class, classes), &name, value)
            }
            Target::Object(object, class) => self.write_member(attr, (object, class), &name, value),
            Target::Union(object, union) => self.write_union(attr, object, union, &name, value),
            Target::Exception(exception, attribute) => {
                self.write_exception(attr, exception, *attribute, value)
            }
        }
    }

    // Assign `value`, which the code before has evaluated, to an attribute.
    pub(super) fn set_attribute(
        &mut self,
        attr: &ExprAttribute,
        value: TokenStream,
        source: Source,
    ) -> Result<()> {
        let value = match source {
            Source::Typed(ty) => (value, ty),
            Source::Boxed => expr::unbox(value, self.ty(attr)?)?,
        };
        let Some(target) = self.target(attr)? else {
            return Ok(());
        };
        self.write(attr, &target, value)
    }

    // Python evaluates the object once, reads the attribute, then evaluates
    // the right side.
    pub(super) fn augment_attribute(
        &mut self,
        assign: &StmtAugAssign,
        attr: &ExprAttribute,
    ) -> Result<()> {
        let block = self.capture(|scope| {
            let Some(target) = scope.target(attr)? else {
                return Ok(());
            };
            let name = scope.classes.mangled(scope.defining, &attr.attr);
            let narrowed = scope.ty(attr)?;
            scope.check_attribute(attr)?;
            let (target, left) = match target {
                Target::Class(class) => {
                    let left =
                        scope.read_class(attr, class, &name, narrowed, Consumption::Typed)?;
                    (Target::Class(class), left)
                }
                Target::Held(class, classes) => {
                    let place = scope.bind_target(&attr.value, class);
                    let left = scope.read_through_class(
                        attr,
                        (&place, &classes),
                        &name,
                        narrowed,
                        Consumption::Typed,
                    )?;
                    (Target::Held(place, classes), left)
                }
                Target::Exception((object, ty), attribute) => {
                    let exception = (scope.bind_target(&attr.value, object), ty);
                    let read = exceptions::read(&exception, attribute);
                    let left = narrow(read, narrowed, Consumption::Typed)?;
                    (Target::Exception(exception, attribute), left)
                }
                Target::Object(object, class) => {
                    let place = scope.bind_target(&attr.value, object);
                    let receiver = (&place, class);
                    let left =
                        scope.read_member(attr, receiver, &name, narrowed, Consumption::Typed)?;
                    (Target::Object(place, class), left)
                }
                Target::Union(object, union) => {
                    let place = scope.bind_target(&attr.value, object);
                    let left = scope.read_union(
                        attr,
                        union,
                        &place,
                        &name,
                        narrowed,
                        Consumption::Typed,
                    )?;
                    (Target::Union(place, union), left)
                }
            };
            let (value, ty) = scope.augmented(assign, left)?;
            let value = stmt::ungroup(value);
            scope.push(quote!(let value = #value;));
            scope.write(attr, &target, (quote!(value), ty))
        })?;
        self.push(quote!({ #block }));
        Ok(())
    }

    // Bind the object that `expr` gives, which `code` reads, so that the right
    // side cannot change what the target is.
    fn bind_target(&mut self, expr: &Expr, code: TokenStream) -> TokenStream {
        let object = if self.stable(expr) {
            quote!(#code.clone())
        } else {
            code
        };
        let object = Operations::owned(object);
        self.push(quote!(let target = #object;));
        quote!(target)
    }

    pub(super) fn delete_attribute(&mut self, attr: &ExprAttribute) -> Result<()> {
        let Some(target) = self.target(attr)? else {
            return Ok(());
        };
        let name = self.classes.mangled(self.defining, &attr.attr);
        match target {
            Target::Object(receiver, class) => self.delete_member(attr, &receiver, class, &name),
            Target::Union(receiver, union) => self.delete_union(attr, &receiver, union, &name),
            _ => Err(Unsupported::operation(
                attr,
                format!("deleting the class attribute `{name}`"),
            )),
        }
    }

    // Delete the attribute `name` of an object of one of several classes.
    fn delete_union(
        &mut self,
        node: &ExprAttribute,
        receiver: &TokenStream,
        union: &'static Union,
        name: &str,
    ) -> Result<()> {
        let (code, _) = self.dispatch(
            node.start(),
            receiver,
            Receivers::Union(union),
            |scope, concrete, object| {
                let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                let block =
                    scope.capture(|scope| scope.delete_member(node, &object, class, name))?;
                Ok((quote!({ #block }), RustType::None))
            },
        )?;
        self.push(quote!(#code;));
        Ok(())
    }

    // Delete the attribute `name` of an object of `class` at `receiver`.
    fn delete_member(
        &mut self,
        node: &ExprAttribute,
        receiver: &TokenStream,
        class: &'static Class,
        name: &str,
    ) -> Result<()> {
        if let Lookup::Descriptor(_) = self.classes.lookup(class.index, name) {
            let (code, _) = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let Lookup::Descriptor(desc) = scope.classes.lookup(concrete, name) else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    scope.delete_descriptor(node, &object, concrete, name, desc)
                },
            )?;
            let code = stmt::ungroup(code);
            self.push(quote!(#code;));
            return Ok(());
        }
        if let Lookup::Property { .. } = self.classes.lookup(class.index, name) {
            let (code, _) = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let Lookup::Property { owner } = scope.classes.lookup(concrete, name) else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    let sig = scope.method_signature(owner, concrete, name, Role::Deleter);
                    let Some(sig) = sig else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    scope.accessor(node.start(), sig, &object, concrete, Vec::new())
                },
            )?;
            let code = stmt::ungroup(code);
            self.push(quote!(#code;));
            return Ok(());
        }
        let ty = self.ty(node).unwrap_or(RustType::None);
        let (id, _) = self.attribute_storage(class.index, name, ty);
        self.push(if class.extended {
            quote!({ let object = &#receiver; object.#id().delete(object.class(), #name)?; })
        } else {
            let description = description(class.index);
            quote!(#receiver.#id.delete(&#description, #name)?;)
        });
        Ok(())
    }

    // Report whether an operand can only be an object of the program's
    // classes, an exception, or `None`.
    fn only_objects(&self, operand: &Operand) -> Result<bool> {
        let Operand::Expr(expr) = operand else {
            return Ok(self.operand_type(operand)?.is_object_or_none());
        };
        let Some(ty) = expr.inferred_type(&self.model) else {
            return Ok(false);
        };
        let classes = self.program.classes.scope(self.defining.or(self.class));
        let environment = self.model.program_environment();
        Ok(rust_type::holds_only_objects(
            self.model.db(),
            &environment,
            classes,
            ty,
        ))
    }

    // Emit an identity test where an operand is an object, or return `None`
    // when neither can be one.
    pub(super) fn identity(
        &mut self,
        left: &Operand,
        right: &Operand,
    ) -> Result<Option<TokenStream>> {
        let none = |operand: &Operand| matches!(operand, Operand::Expr(Expr::NoneLiteral(_)));
        let (l, r) = (self.operand_type(left)?, self.operand_type(right)?);
        let objects = self.only_objects(left)? || self.only_objects(right)?;
        if none(left) || none(right) || !objects {
            return Ok(None);
        }
        if comparisons::same_object(l, left, r, right) {
            let ((a, _), (b, _)) = (self.borrowed_operand(left)?, self.borrowed_operand(right)?);
            return Ok(Some(quote!(#a.is(&#b))));
        }
        let (a, b) = (self.tagged_operand(left)?, self.tagged_operand(right)?);
        Ok(Some(quote!(#a.is(&#b))))
    }

    // Read a name in a class body that the body binds, or return `None` for
    // any other name. Only the body's own code sees its names, so a lambda
    // or comprehension in it reads past them.
    pub(super) fn class_name(&mut self, name: &ExprName) -> Result<Option<Typed>> {
        let Some(class) = self.class_body else {
            return Ok(None);
        };
        let key = self.classes.mangled(Some(class), &name.id);
        let member = self.classes.entries[class]
            .members
            .iter()
            .filter(|member| member.name == key)
            .min_by_key(|member| matches!(member.kind, MemberKind::Declaration));
        let Some(member) = member else {
            return Ok(None);
        };
        // Until the class statement ends, the name holds what `field` returned.
        let described = self.classes.entries[class]
            .dataclass
            .as_ref()
            .is_some_and(|dataclass| {
                let mut fields = dataclass.fields.iter();
                fields.any(|field| field.name == key && field.call.is_some())
            });
        if described
            || !matches!(member.kind, MemberKind::Value(value) if value.end() <= name.start())
            || !self.lambda_parameters.is_empty()
            || !self.comprehensions.is_empty()
        {
            return Err(Unsupported::operation(
                name,
                format!(
                    "reading `{}` where the class body that also binds it cannot give its value",
                    name.id
                ),
            ));
        }
        let narrowed = self.ty(name)?;
        self.read_class(name, class, &key, narrowed, Consumption::Typed)
            .map(Some)
    }

    // Run a class statement: bind what its body binds, in order, then its
    // name.
    pub(super) fn class_definition(&mut self, class: &StmtClassDef) -> Result<()> {
        let index = self.classes.defined_by(&self.model, class);
        // Record each rejection and go on, so one run reports them all.
        if let Err(error) = self.check_markers(&class.decorator_list) {
            self.rejected.push(error.downcast()?);
        }
        self.check_library_names(index)?;
        for base in class.bases() {
            if generic_base(&self.model, base) {
                let checks = self.check_bound(base)?;
                self.push(checks);
            } else if let Some((_, true)) = self.class_of(base)?
                && let ClassGuard::Declared(Some(guard)) = self.class_guard(base, "reading")?
            {
                self.push(guard);
            }
        }
        let outer = self.class_body.replace(index);
        let inherits = self.inherits_init_subclass(index);
        let mut bound = Vec::new();
        let body = self.capture(|scope| {
            scope.in_class(index, index, |scope| {
                for stmt in &class.body {
                    match scope.class_statement(index, stmt) {
                        Ok(value) => bound.extend(value),
                        Err(error) => scope.rejected.push(error.downcast()?),
                    }
                    if let Stmt::AnnAssign(assign) = stmt
                        && !scope.gated(stmt)
                        && let Err(error) = scope.check_annotation(&assign.annotation)
                    {
                        scope.rejected.push(error.downcast()?);
                    }
                }
                scope.set_names(index, &bound, inherits)
            })
        });
        self.class_body = outer;
        self.init_subclass(class, body?)?;
        self.metaclass_hooks(class, index, &bound)?;
        self.store_field_defaults(index)?;
        if self.returns.is_some() {
            self.bound.insert(class.name.to_string());
        } else {
            self.bind_import(&class.name);
        }
        Ok(())
    }

    // Run a statement of a class body, and return the value that it binds.
    fn class_statement<'c>(&mut self, class: usize, stmt: &'c Stmt) -> Result<Option<Bound<'c>>> {
        if self.gated(stmt) || analysis::unreachable(&self.model, stmt.range()) {
            return Ok(None);
        }
        if self.member_statement(class, stmt)? {
            return Ok(None);
        }
        let field = self.field_statement(class, stmt)?;
        if matches!(field, Some(Given::Other)) {
            return Ok(None);
        }
        let (target, value) = match stmt {
            Stmt::FunctionDef(def) if decorators::overload(&self.model, def) => {
                return self.function_definition(def).map(|()| None);
            }
            Stmt::FunctionDef(def) => {
                self.check_markers(&def.decorator_list)?;
                let (name, role) = self.classes.role_of(class, def);
                let owner = &self.classes.entries[class].key;
                let key = method_key(owner, &name, role);
                if role == Role::Decorated {
                    return self
                        .decorated_method(class, def, &name, &key)
                        .map(|()| None);
                }
                self.store_defaults(def, &key)?;
                return self
                    .store_method_value(class, def, &name, role)
                    .map(|()| None);
            }
            Stmt::Assign(assign) if let [target] = assign.targets.as_slice() => {
                (target, assign.value.as_ref())
            }
            Stmt::AnnAssign(assign) => match &assign.value {
                Some(value) => match field {
                    Some(Given::Value(value)) => (assign.target.as_ref(), value),
                    _ => (assign.target.as_ref(), value.as_ref()),
                },
                None => return Ok(None),
            },
            Stmt::Pass(_) => return Ok(None),
            Stmt::Expr(s) if s.value.is_string_literal_expr() => return Ok(None),
            _ => bail!("{}: unsupported statement", self.location(stmt.start())),
        };
        let Expr::Name(name) = target else {
            bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            );
        };
        let key = self.classes.mangled(Some(class), &name.id);
        if key == "__slots__" {
            return Ok(None);
        }
        let value = match stmt {
            Stmt::AnnAssign(assign) => self.annotated(value, &assign.annotation)?,
            _ => self.expr(value)?,
        };
        let ty = value.1;
        self.write_class(name, class, &key, value)?;
        Ok(Some(Bound { name, key, ty }))
    }

    // Run the `def` of the decorated method `name` of `class`, which stores
    // what its decorators return in the class.
    fn decorated_method(
        &mut self,
        class: usize,
        def: &StmtFunctionDef,
        name: &str,
        key: &str,
    ) -> Result<()> {
        let mut copies = Vec::new();
        for concrete in self.program.classes.family(class).collect::<Vec<_>>() {
            // An undeclared method is rejected, and its rejection is reported.
            let Some(sig) = self.method_signature(class, concrete, name, Role::Decorated) else {
                return Ok(());
            };
            stored::check_storable(&sig, &def.name)?;
            copies.push((concrete, sig));
        }
        let RustType::Object(object) = self.program.classes.object(class) else {
            unreachable!("a class has objects");
        };
        self.check_unnamed(&def.name, RustType::Function)?;
        let value = self.decorate(def, key, |scope| {
            scope.stored_method(object, copies, def.name.start())
        })?;
        let (value, _) = expr::checked(value, RustType::Function)?;
        let (path, _) = self.class_value(class, name, RustType::Function);
        self.push(quote!(rt::Global::store(&#path, #value);));
        Ok(())
    }

    // Store the values that code reads a method of `class` as, when the body of
    // the class runs its `def`. Reads set the flag, and the program emits again.
    fn store_method_value(
        &mut self,
        class: usize,
        def: &StmtFunctionDef,
        name: &str,
        role: Role,
    ) -> Result<()> {
        let Some(own) = self.method_signature(class, class, name, role) else {
            return Ok(());
        };
        let replaced = self.classes.is_replaced_method(class, name);
        let called = name == CALL && self.shared.called.contains(&class);
        if !own.stored && !called && !replaced {
            return Ok(());
        }
        let owner = &self.classes.entries[class].key;
        let key = method_key(owner, name, role);
        let at = def.name.start();
        if replaced {
            let mut copies = Vec::new();
            for concrete in self.program.classes.family(class).collect::<Vec<_>>() {
                let Some(sig) = self.method_signature(class, concrete, name, role) else {
                    return Ok(());
                };
                stored::check_storable(&sig, &def.name)?;
                copies.push((concrete, sig));
            }
            let RustType::Object(object) = self.program.classes.object(class) else {
                unreachable!("a class has objects");
            };
            let value = self.stored_method(object, copies, at)?;
            let (path, _) = self.class_value(class, name, RustType::Function);
            self.push(quote!(rt::Global::store(&#path, #value);));
            return Ok(());
        }
        let mut values = Vec::new();
        match role {
            Role::Method => {
                let mut copies = Vec::new();
                for concrete in self.program.classes.family(class).collect::<Vec<_>>() {
                    // An undeclared method is rejected, and its rejection is reported.
                    let Some(sig) = self.method_signature(class, concrete, name, role) else {
                        return Ok(());
                    };
                    stored::check_storable(&sig, &def.name)?;
                    copies.push((concrete, sig));
                }
                let RustType::Object(object) = self.program.classes.object(class) else {
                    unreachable!("a class has objects");
                };
                values.push((key, self.stored_method(object, copies, at)?));
            }
            Role::Static => {
                stored::check_storable(&own, &def.name)?;
                values.push((key, self.stored_function(own, &def.name)?));
            }
            _ => {
                for concrete in self.program.classes.family(class).collect::<Vec<_>>() {
                    let Some(sig) = self.method_signature(class, concrete, name, role) else {
                        return Ok(());
                    };
                    stored::check_storable(&sig, &def.name)?;
                    let value = self.stored_class_method(sig, &def.name)?;
                    values.push((copy_key(key.clone(), class, concrete), value));
                }
            }
        }
        for (key, value) in values {
            let (path, _) = self.global(self.module, &stored::value_key(&key), RustType::Function);
            self.push(quote!(rt::Global::store(&#path, #value);));
        }
        Ok(())
    }

    // The value that code reads the method `name` of `owner` as, for objects of
    // the class `concrete`, which the body of `owner` stores. Return `None`
    // when the method is not declared.
    fn method_item(
        &mut self,
        node: &impl Ranged,
        owner: usize,
        concrete: usize,
        name: &str,
        role: Role,
    ) -> Result<Option<TokenStream>> {
        // The class holds what the decorators returned or what runtime
        // replacement stored.
        if self.classes.is_dynamic_method(owner, role, name) {
            let (path, _) = self.class_value(owner, name, RustType::Function);
            return Ok(Some(quote!(rt::Global::get(&#path))));
        }
        let module = self.classes.entries[owner].module;
        let key = method_key(&self.classes.entries[owner].key, name, role);
        let Some(sig) = self.method_signature(owner, owner, name, role) else {
            return Ok(None);
        };
        if decorators::overloaded_method(
            &self.program.modules[module].model,
            self.classes.entries[owner].statement,
            name,
        ) {
            return Err(Unsupported::operation(
                node,
                "an overloaded method as a value",
            ));
        }
        stored::check_storable(&sig, node)?;
        if !sig.stored {
            self.update_signature(module, &key, |sig| sig.stored = true);
        }
        let key = if role == Role::Class {
            copy_key(key, owner, concrete)
        } else {
            key
        };
        let (path, _) = self.global(module, &stored::value_key(&key), RustType::Function);
        Ok(Some(quote!(rt::Global::get(&#path))))
    }

    // Emit code from the body of the class `defining` with `Self` as the class
    // `concrete`, which inherits it.
    pub(super) fn in_class<T>(
        &mut self,
        defining: usize,
        concrete: usize,
        emit: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let outer = (
            self.class.replace(concrete),
            self.defining.replace(defining),
        );
        let result = emit(self);
        (self.class, self.defining) = outer;
        result
    }

    // Emit the copies of a method that code calls for subclasses of the
    // class `owner` that defines it.
    pub(super) fn inherited(
        &mut self,
        owner: usize,
        def: &StmtFunctionDef,
        key: &str,
    ) -> Result<TokenStream> {
        let mut items = TokenStream::new();
        for concrete in self.program.classes.family(owner).collect::<Vec<_>>() {
            let key = copy_key(key.to_owned(), owner, concrete);
            let called = self.shared.inherited.contains(&(self.module, key.clone()));
            if concrete == owner || !called {
                continue;
            }
            let copy = self.in_class(owner, concrete, |scope| {
                module::emit_functions(scope, def, &key, &HashMap::new())
            });
            match copy {
                Ok(copy) => items.extend(copy),
                // ty checks the body only for the class that defines it.
                Err(error) if error.is::<Mismatch>() && !self.shared.rejected() => {
                    self.returns = None;
                    self.function = None;
                    self.finish_scope(0);
                    let class = &self.classes.entries[concrete].statement.name;
                    self.rejected.push(Unsupported {
                        range: def.name.range(),
                        code: "unsupported-operation",
                        construct: syntax::Unsupported::new(
                            format!(
                                "inheriting `{}` in class `{class}`, which overrides what the \
                                 method uses with other types,",
                                def.name
                            ),
                            false,
                        ),
                    });
                }
                Err(error) => return Err(error),
            }
        }
        Ok(items)
    }

    // The functions to declare and emit for the class that `class` defines,
    // each with its key.
    pub(super) fn methods<'c>(
        &self,
        index: usize,
        class: &'c StmtClassDef,
    ) -> Vec<(&'c StmtFunctionDef, String, Role)> {
        class
            .body
            .iter()
            .filter(|stmt| !analysis::unreachable(&self.model, stmt.range()))
            .filter_map(Stmt::as_function_def_stmt)
            .filter(|def| !decorators::overload(&self.model, def))
            .map(|def| {
                let (name, role) = self.classes.role_of(index, def);
                (
                    def,
                    method_key(&self.classes.entries[index].key, &name, role),
                    role,
                )
            })
            .collect()
    }

    // Free a local whose value `del` drops, when a `__del__` could run then:
    // Rust otherwise drops it only at the end of the function.
    pub(super) fn release_deleted(&mut self, name: &str) {
        if self.classes.finalizes()
            && let Some(local) = self.locals.get(name)
            && !local.cell()
            && nests(local.ty)
        {
            self.cells.insert(name.to_owned());
            self.retry = true;
        }
    }
}

// What an assignment to an attribute sets it on.
enum Target {
    Class(usize),
    // A class that a value holds, one of these.
    Held(TokenStream, Vec<usize>),
    Object(TokenStream, &'static Class),
    // An object of one of several classes, which each define the attribute.
    Union(TokenStream, &'static Union),
    // The exception, with the attribute that a built-in class defines.
    Exception(Typed, Attribute),
}

// Report whether code can read a method of `role` as a value.
pub(super) fn reads_as_value(role: Role) -> bool {
    matches!(
        role,
        Role::Method | Role::Static | Role::Class | Role::Decorated
    )
}

// The place of the field `id` of an object of `class`.
fn field(receiver: &TokenStream, class: &'static Class, id: &Ident) -> TokenStream {
    if class.extended {
        quote!(#receiver.#id())
    } else {
        quote!(#receiver.#id)
    }
}

// Report whether `code` uses the identifier `name`.
fn mentions(code: &TokenStream, name: &str) -> bool {
    identifiers(code).contains(name)
}

// Call the `__str__` or `__repr__` that a class without its own inherits from
// a built-in class.
fn default_text(object: &TokenStream, dunder: Dunder) -> Typed {
    let text = if dunder == Dunder::Repr {
        quote!(#object.default_repr()?)
    } else {
        quote!(#object.default_str()?)
    };
    (text, RustType::String)
}

// A new object without attributes.
pub(super) fn new(class: usize) -> TokenStream {
    let class = path(class);
    Operations::owned(quote!(rt::Object::new(#class::default())))
}

// Read an attribute's value at the type ty gives it, where the storage also
// holds the values of other specializations and subclasses.
pub(super) fn narrow(
    (code, storage): Typed,
    narrowed: RustType,
    consumption: Consumption,
) -> Result<Typed> {
    if storage.join(narrowed) == narrowed || matches!(consumption, Consumption::Tagged) {
        return Ok((code, storage));
    }
    let value = match (storage, narrowed) {
        (RustType::Optional(_), RustType::None) => {
            (quote!(rt::object::absent(#code)?), RustType::None)
        }
        (RustType::Optional(_), RustType::Optional(_)) => (code, storage),
        (RustType::Optional(inner), _) => (quote!(rt::object::present(#code)?), *inner),
        (RustType::Value | RustType::Union(_), _) => expr::unbox(code, narrowed)?,
        _ => (code, storage),
    };
    expr::cast(value, narrowed)
}

fn without_object(call: &ExprCall) -> anyhow::Error {
    Unsupported::operation(
        call,
        "calling a method of a class without the object as the first positional argument",
    )
}
