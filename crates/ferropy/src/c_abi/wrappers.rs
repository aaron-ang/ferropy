use std::collections::HashSet;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};
use syn::ext::IdentExt;

use super::signatures::{Function, Scalar, Type};

pub(super) fn function(function: &Function, strings: bool) -> TokenStream {
    let name = Ident::new(&function.export.symbol, Span::call_site());
    let inner = Ident::new_raw(&function.export.name, Span::call_site());
    let mut signature = TokenStream::new();
    let mut conversions = TokenStream::new();
    let mut values = Vec::new();
    for parameter in parameters(function) {
        let argument = argument(parameter);
        signature.extend(argument.signature);
        conversions.extend(argument.conversion);
        values.push(argument.value);
    }
    let text_argument = if function
        .parameters
        .iter()
        .any(|ty| ty.scalar == Scalar::Str)
    {
        quote!(#[doc = " A `str` argument that the caller gives needs `length` readable bytes, or a null pointer when `length` is zero."])
    } else {
        TokenStream::new()
    };
    let storage = function.returns.storage();
    let value = function.returns.value();
    let call = quote!(super::#inner(#(#values),*).map_err(Failure::Python));
    let call = match (function.returns.scalar, function.returns.optional) {
        (Scalar::Bool | Scalar::Str, _) => call,
        (Scalar::Float, false) => quote!(#call.and_then(self::float)),
        (Scalar::Int, false) => quote!(#call.and_then(self::integer)),
        (Scalar::Float, true) => quote!(#call.and_then(|value| self::present(value, self::float))),
        (Scalar::Int, true) => quote!(#call.and_then(|value| self::present(value, self::integer))),
    };
    let (result, output) = if function.returns.optional {
        (
            quote!(has_result: *mut bool, result: *mut #storage),
            quote!(self::OptionalOutput(has_result, result)),
        )
    } else {
        (quote!(result: *mut #storage), quote!(result))
    };
    let discard = strings.then(|| quote!(self::discard();));
    let doc = format!(
        " Call the selected Python function `{}`.",
        function.export.name
    );
    let doc = format!(
        "{doc} {}",
        function
            .export
            .doc
            .lines()
            .take_while(|line| !line.trim().is_empty())
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ")
    )
    .replace("*/", "* /")
    .replace("/*", "/ *");
    quote! {
        #[doc = #doc]
        ///
        /// # Safety
        ///
        /// Non-null result and error pointers must address writable, aligned
        /// storage. Error buffer/capacity fields must be initialized. A
        /// nonzero capacity requires a buffer with that many writable bytes.
        /// Result, descriptor and buffer regions must not overlap one another.
        #text_argument
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn #name(
            #signature
            #result,
            error: *mut AbiError,
        ) -> u32 {
            #discard
            unsafe {
                self::invoke(#output, error, || -> Result<#value, Failure> {
                    #conversions
                    #call
                })
            }
        }
    }
}

/// The C parameters of one argument, the code that converts them, and the
/// expression that passes the converted value to the Python function.
struct Argument {
    signature: TokenStream,
    conversion: TokenStream,
    value: TokenStream,
}

fn argument(parameter: Parameter) -> Argument {
    match parameter {
        Parameter::Scalar {
            name,
            ty,
            flag,
            given,
        } => {
            let c_type = ty.scalar.value();
            let value = match ty.scalar {
                Scalar::Float => quote!(super::rt::PyNumber::Float(#name)),
                Scalar::Int => quote!(super::rt::PyNumber::Int(super::rt::PyInt::from(#name))),
                Scalar::Bool | Scalar::Str => quote!(#name),
            };
            let value = match &flag {
                Some(flag) => quote!(#flag.then(|| #value)),
                None => value,
            };
            let mut signature = flags(given.as_ref(), flag.as_ref());
            signature.extend(quote!(#name: #c_type,));
            Argument {
                signature,
                conversion: TokenStream::new(),
                value: with_default(given.as_ref(), value),
            }
        }
        Parameter::Text {
            python,
            pointer,
            length,
            value,
            flag,
            given,
        } => {
            let mut signature = flags(given.as_ref(), flag.as_ref());
            signature.extend(quote!(#pointer: *const ::std::ffi::c_char, #length: usize,));
            let text = quote!(unsafe { self::text(#python, #pointer, #length) }?);
            let text = match &flag {
                Some(flag) => quote!(if #flag { Some(#text) } else { None }),
                None => text,
            };
            match given {
                Some(given) => {
                    let flag = &given.flag;
                    let default = &given.default;
                    let text = quote!(if #flag { Some(#text) } else { None });
                    Argument {
                        signature,
                        conversion: quote!(let #value = #text;),
                        value: quote! {
                            match #value {
                                Some(present) => present,
                                None => super::m0::#default().map_err(Failure::Python)?,
                            }
                        },
                    }
                }
                None => Argument {
                    signature,
                    conversion: quote!(let #value = #text;),
                    value: quote!(#value),
                },
            }
        }
    }
}

/// The C parameters before a value, in order.
fn flags(given: Option<&Given>, flag: Option<&Ident>) -> TokenStream {
    let flags = given.map(|given| &given.flag).into_iter().chain(flag);
    quote!(#(#flags: bool,)*)
}

/// The value the caller gives, or else the default. Reading a default runs the
/// module's code, so this is part of the call, after every conversion.
fn with_default(given: Option<&Given>, value: TokenStream) -> TokenStream {
    match given {
        Some(given) => {
            let flag = &given.flag;
            let default = &given.default;
            quote! {
                if #flag {
                    #value
                } else {
                    super::m0::#default().map_err(Failure::Python)?
                }
            }
        }
        None => value,
    }
}

pub(super) fn take_string(module: &str) -> TokenStream {
    let name = Ident::new(&format!("ferropy_{module}_take_string"), Span::call_site());
    quote! {
        /// Copies the kept string into `result`, without running Python.
        ///
        /// The string stays kept until it is taken, or until this thread calls
        /// another exported function. Taking it when it fits drops it.
        ///
        /// # Safety
        ///
        /// `result` and `error` follow the rules of the other functions. A
        /// result buffer that is too small receives nothing and keeps the string.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn #name(
            result: *mut AbiString,
            error: *mut AbiError,
        ) -> u32 {
            unsafe { self::invoke(result, error, || self::take()) }
        }
    }
}

/// A parameter after naming. A `str` argument is two C parameters, and an
/// optional one has a flag before its value. A parameter with a default has
/// a flag that says whether the caller gave it, before the others.
enum Parameter {
    Scalar {
        name: Ident,
        ty: Type,
        flag: Option<Ident>,
        given: Option<Given>,
    },
    Text {
        python: String,
        pointer: Ident,
        length: Ident,
        value: Ident,
        flag: Option<Ident>,
        given: Option<Given>,
    },
}

/// The flag that says the caller gave a parameter, and the function that
/// reads its default when the caller did not.
struct Given {
    flag: Ident,
    default: Ident,
}

trait AbiTokens {
    fn value(self) -> TokenStream;
    fn storage(self) -> TokenStream;
}

impl AbiTokens for Scalar {
    /// The Rust type of a value the Python function accepts or produces.
    fn value(self) -> TokenStream {
        match self {
            Self::Float => quote!(f64),
            Self::Bool => quote!(bool),
            Self::Int => quote!(i64),
            Self::Str => quote!(String),
        }
    }

    /// The Rust type behind the result pointer.
    fn storage(self) -> TokenStream {
        match self {
            Self::Str => quote!(AbiString),
            scalar => scalar.value(),
        }
    }
}

impl AbiTokens for Type {
    /// The Rust type of the value the Python function produces.
    fn value(self) -> TokenStream {
        let value = self.scalar.value();
        if self.optional {
            quote!(Option<#value>)
        } else {
            value
        }
    }

    /// The Rust type behind the result pointer, which an optional result also has.
    fn storage(self) -> TokenStream {
        self.scalar.storage()
    }
}

fn parameters(function: &Function) -> Vec<Parameter> {
    let mut taken = HashSet::from(["result".to_owned(), "error".to_owned()]);
    if function.returns.optional {
        taken.insert("has_result".to_owned());
    }
    // Values take their names first, so a flag never displaces a parameter's own name.
    let values: Vec<_> = function
        .export
        .non_variadic_params()
        .zip(&function.parameters)
        .enumerate()
        .map(|(index, (parameter, &ty))| {
            let python = parameter.name.clone();
            let base = c_base(&python, index);
            let name = unique(&mut taken, &base);
            match ty.scalar {
                Scalar::Str => {
                    let length = unique(&mut taken, &format!("{base}_length"));
                    (python, name, Some(length), ty)
                }
                _ => (python, name, None, ty),
            }
        })
        .collect();
    values
        .into_iter()
        .enumerate()
        .map(|(index, (python, name, length, ty))| {
            let given = function.given[index].then(|| Given {
                flag: unique(&mut taken, &format!("given_{}", name.unraw())),
                default: format_ident!("default_{}_{index}", function.export.position),
            });
            let flag = ty
                .optional
                .then(|| unique(&mut taken, &format!("has_{}", name.unraw())));
            match length {
                Some(length) => Parameter::Text {
                    python,
                    pointer: name,
                    length,
                    // `c_base` never yields `__`, so this local cannot shadow a C name.
                    value: format_ident!("__value{index}"),
                    flag,
                    given,
                },
                None => Parameter::Scalar {
                    name,
                    ty,
                    flag,
                    given,
                },
            }
        })
        .collect()
}

/// The C-visible base name of a Python parameter, before uniqueness.
fn c_base(original: &str, index: usize) -> String {
    // C reserves leading underscores; cbindgen uses trailing underscores to escape keywords.
    let mut base = original.trim_matches('_').to_owned();
    while base.contains("__") {
        base = base.replace("__", "_");
    }
    if matches!(
        base.as_str(),
        "self"
            | "Self"
            | "super"
            | "crate"
            | "restrict"
            | "and_eq"
            | "bitand"
            | "bitor"
            | "compl"
            | "not_eq"
            | "or_eq"
            | "xor"
            | "xor_eq"
            | "asm"
            | "typeof"
            | "typeof_unqual"
            | "concept"
            | "requires"
            | "constinit"
            | "co_await"
            | "co_return"
            | "co_yield"
            | "int64_t"
            | "size_t"
            // GCC defines these as macros unless a strict `-std` is set.
            | "unix"
            | "linux"
            // Macros of the C library and of `windows.h`.
            | "complex"
            | "errno"
            | "noreturn"
            | "stdin"
            | "stdout"
            | "stderr"
            | "small"
            | "near"
            | "far"
            | "interface"
            | "hyper"
            | "cdecl"
            | "pascal"
    ) {
        base.push('2');
    }
    if !base.starts_with(|c: char| c.is_ascii_alphabetic())
        || !base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        base = format!("parameter{index}");
    }
    if base.chars().any(|c| c.is_ascii_uppercase()) {
        base.insert_str(0, "py_");
    }
    base
}

/// Reserves the first free spelling of `base`, adding a numeric suffix when needed.
fn unique(taken: &mut HashSet<String>, base: &str) -> Ident {
    let mut name = base.to_owned();
    let mut suffix = 2;
    while !taken.insert(name.clone()) {
        name = format!("{base}{suffix}");
        suffix += 1;
    }
    format_ident!("r#{}", name)
}
