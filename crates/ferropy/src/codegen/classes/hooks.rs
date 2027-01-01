//! Emit `rt::Instance` trait hooks for special methods on user classes.

use std::iter;

use anyhow::{Result, anyhow};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{CALL, copy_key, method_key};
use crate::{
    analysis::{
        classes::{Classes, Lookup, Role},
        dunder::Dunder,
    },
    codegen::{Shared, Signature, coroutines, expr, stored},
    hir::ops::HirPythonVersion,
    program::Program,
    rust_type::RustType,
};

// Emit the `derive` hook for a subclass of `BaseExceptionGroup` that overrides
// `derive`.
pub(super) fn derive(classes: &Classes, shared: &Shared, index: usize) -> Result<TokenStream> {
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
pub(super) fn hook<'a>(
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
pub(super) fn run(sig: &Signature, shared: &Shared, other: Option<&Ident>) -> TokenStream {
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
pub(super) fn callable(classes: &Classes, shared: &Shared, index: usize) -> Option<TokenStream> {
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
pub(super) fn texts(classes: &Classes, shared: &Shared, index: usize) -> Result<TokenStream> {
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
pub(super) fn equality(classes: &Classes, shared: &Shared, index: usize) -> TokenStream {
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
pub(super) fn truth(classes: &Classes, shared: &Shared, index: usize) -> Result<TokenStream> {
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
pub(super) fn conversion(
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
    let python = HirPythonVersion::from(model.program_file().program(db).python_version(db));
    // `int` uses `__trunc__` last, until Python 3.14.
    let lacks = |dunder| classes.defined(index, dunder).is_none();
    if python < HirPythonVersion::PY314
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
pub(super) fn iteration(classes: &Classes, shared: &Shared, index: usize) -> TokenStream {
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
pub(super) fn reversal(classes: &Classes, shared: &Shared, index: usize) -> TokenStream {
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
