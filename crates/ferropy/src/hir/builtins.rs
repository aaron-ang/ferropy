//! Pure static tables for built-in type methods and their parameter names,
//! shared by semantic validation and Rust code generation.

use crate::rust_type::RustType;

pub(crate) const STR_METHODS: &[&str] = &[
    "find",
    "rfind",
    "index",
    "rindex",
    "count",
    "startswith",
    "endswith",
    "split",
    "rsplit",
    "splitlines",
    "partition",
    "rpartition",
    "strip",
    "lstrip",
    "rstrip",
    "join",
    "removeprefix",
    "removesuffix",
    "replace",
    "center",
    "ljust",
    "rjust",
    "zfill",
    "expandtabs",
    "upper",
    "lower",
    "casefold",
    "capitalize",
    "title",
    "swapcase",
    "islower",
    "isupper",
    "istitle",
    "isalpha",
    "isdecimal",
    "isdigit",
    "isnumeric",
    "isalnum",
    "isascii",
    "isspace",
    "isprintable",
    "isidentifier",
    "translate",
    "maketrans",
];

/// Report whether `name` is a class method provided by `bytes`.
pub(crate) fn is_bytes_class_method_name(name: &str) -> bool {
    matches!(name, "fromhex" | "maketrans")
}

/// Report whether `name` is a class method provided by `str`.
pub(crate) fn is_str_class_method_name(name: &str) -> bool {
    name == "maketrans"
}

/// Report whether `name` is a class method provided by `dict`.
pub(crate) fn is_dict_class_method_name(name: &str) -> bool {
    name == "fromkeys"
}

/// Report whether the emitter handles `name` as a `bytes` method (including
/// `str.encode`) on a receiver of type `receiver`.
pub(crate) fn bytes_method(receiver: RustType, name: &str) -> bool {
    receiver == RustType::Bytes || (receiver, name) == (RustType::String, "encode")
}

/// Report whether the emitter handles `name` as a `str` method on a receiver
/// of type `receiver`.
pub(crate) fn str_method(receiver: RustType, name: &str) -> bool {
    receiver == RustType::String && STR_METHODS.contains(&name)
}

/// Report whether `name` on a set receiver takes any number of iterables.
pub(crate) fn set_variadic(receiver: RustType, name: &str) -> bool {
    match name {
        "union" | "difference" | "intersection" => receiver.is_set(),
        "update" | "difference_update" | "intersection_update" => receiver == RustType::Set,
        _ => false,
    }
}

/// The parameters that a call can name of `bytes`, `pow` or `round` (for
/// `None`), or of a method of `receiver`. `ty` reports the names that only
/// take a positional argument.
pub(crate) fn method_parameters(
    receiver: Option<RustType>,
    method: &str,
) -> Option<&'static [&'static str]> {
    Some(match (receiver, method) {
        (None, "bytes") => &["source", "encoding", "errors"],
        (None, "pow") => &["base", "exp", "mod"],
        (None, "round") => &["number", "ndigits"],
        (Some(RustType::Bytes), "decode") | (Some(RustType::String), "encode") => {
            &["encoding", "errors"]
        }
        (Some(RustType::Bytes | RustType::String), "split" | "rsplit") => &["sep", "maxsplit"],
        (Some(RustType::Bytes | RustType::String), "splitlines") => &["keepends"],
        (Some(RustType::Bytes | RustType::String), "expandtabs") => &["tabsize"],
        (Some(RustType::Bytes), "hex") => &["sep", "bytes_per_sep"],
        (Some(RustType::Bytes), "translate") => &["table", "delete"],
        (Some(RustType::Bytes | RustType::String), "replace") => &["old", "new", "count"],
        (
            Some(RustType::String),
            "find" | "rfind" | "index" | "rindex" | "count" | "startswith" | "endswith"
            | "partition" | "rpartition" | "strip" | "lstrip" | "rstrip" | "join" | "removeprefix"
            | "removesuffix",
        ) => &[],
        _ => return None,
    })
}
