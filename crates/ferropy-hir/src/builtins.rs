//! Pure static tables and typed identifiers for Python built-ins and their
//! methods, shared by semantic analysis, validation, and Rust code generation.

use strum::{Display, EnumString, IntoStaticStr};

use crate::rust_type::RustType;

/// A Python built-in function, type, or constant that the transpiler handles
/// by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, EnumString, IntoStaticStr)]
#[allow(missing_docs)]
pub enum Builtin {
    #[strum(serialize = "abs")]
    Abs,
    #[strum(serialize = "aiter")]
    AIter,
    #[strum(serialize = "all")]
    All,
    #[strum(serialize = "anext")]
    ANext,
    #[strum(serialize = "any")]
    Any,
    #[strum(serialize = "ascii")]
    Ascii,
    #[strum(serialize = "bin")]
    Bin,
    #[strum(serialize = "bool")]
    Bool,
    #[strum(serialize = "bytearray")]
    ByteArray,
    #[strum(serialize = "bytes")]
    Bytes,
    #[strum(serialize = "callable")]
    Callable,
    #[strum(serialize = "chr")]
    Chr,
    #[strum(serialize = "classmethod")]
    ClassMethod,
    #[strum(serialize = "complex")]
    Complex,
    #[strum(serialize = "delattr")]
    DelAttr,
    #[strum(serialize = "dict")]
    Dict,
    #[strum(serialize = "dir")]
    Dir,
    #[strum(serialize = "divmod")]
    DivMod,
    #[strum(serialize = "enumerate")]
    Enumerate,
    #[strum(serialize = "filter")]
    Filter,
    #[strum(serialize = "float")]
    Float,
    #[strum(serialize = "format")]
    Format,
    #[strum(serialize = "frozenset")]
    FrozenSet,
    #[strum(serialize = "getattr")]
    GetAttr,
    #[strum(serialize = "hasattr")]
    HasAttr,
    #[strum(serialize = "hash")]
    Hash,
    #[strum(serialize = "hex")]
    Hex,
    #[strum(serialize = "id")]
    Id,
    #[strum(serialize = "__import__")]
    Import,
    #[strum(serialize = "input")]
    Input,
    #[strum(serialize = "int")]
    Int,
    #[strum(serialize = "isinstance")]
    IsInstance,
    #[strum(serialize = "issubclass")]
    IsSubclass,
    #[strum(serialize = "iter")]
    Iter,
    #[strum(serialize = "len")]
    Len,
    #[strum(serialize = "list")]
    List,
    #[strum(serialize = "map")]
    Map,
    #[strum(serialize = "max")]
    Max,
    #[strum(serialize = "min")]
    Min,
    #[strum(serialize = "next")]
    Next,
    #[strum(serialize = "NotImplemented")]
    NotImplemented,
    #[strum(serialize = "object")]
    Object,
    #[strum(serialize = "oct")]
    Oct,
    #[strum(serialize = "open")]
    Open,
    #[strum(serialize = "ord")]
    Ord,
    #[strum(serialize = "pow")]
    Pow,
    #[strum(serialize = "print")]
    Print,
    #[strum(serialize = "property")]
    Property,
    #[strum(serialize = "range")]
    Range,
    #[strum(serialize = "repr")]
    Repr,
    #[strum(serialize = "reversed")]
    Reversed,
    #[strum(serialize = "round")]
    Round,
    #[strum(serialize = "set")]
    Set,
    #[strum(serialize = "setattr")]
    SetAttr,
    #[strum(serialize = "slice")]
    Slice,
    #[strum(serialize = "sorted")]
    Sorted,
    #[strum(serialize = "staticmethod")]
    StaticMethod,
    #[strum(serialize = "StopIteration")]
    StopIteration,
    #[strum(serialize = "str")]
    Str,
    #[strum(serialize = "sum")]
    Sum,
    #[strum(serialize = "super")]
    Super,
    #[strum(serialize = "tuple")]
    Tuple,
    #[strum(serialize = "type")]
    Type,
    #[strum(serialize = "zip")]
    Zip,
}

impl Builtin {
    /// Python name of this built-in (e.g. `"print"`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    /// Report whether this built-in returns a lazy iterator over its inputs.
    #[must_use]
    pub const fn is_lazy(self) -> bool {
        matches!(
            self,
            Self::Enumerate | Self::Zip | Self::Map | Self::Filter | Self::Reversed
        )
    }

    /// Report whether this built-in keeps a generator or range lazily
    /// (`iter`, `next`, or a lazy iterator constructor).
    #[must_use]
    pub const fn takes_lazily(self) -> bool {
        matches!(self, Self::Iter | Self::Next) || self.is_lazy()
    }

    /// Report whether this built-in orders its items (`min`, `max`, `sorted`).
    #[must_use]
    pub const fn is_ordering(self) -> bool {
        matches!(self, Self::Min | Self::Max | Self::Sorted)
    }

    /// Report whether this built-in consumes an iterable argument eagerly.
    #[must_use]
    pub const fn consumes_iterable(self) -> bool {
        matches!(
            self,
            Self::Set
                | Self::FrozenSet
                | Self::Dict
                | Self::List
                | Self::Tuple
                | Self::Any
                | Self::All
                | Self::Bytes
        )
    }

    /// Report whether the emitter spreads starred arguments into this built-in.
    #[must_use]
    pub const fn spreads_starred(self) -> bool {
        matches!(self, Self::Zip | Self::Map | Self::Print)
    }
}

/// Supported Python `str` methods handled by the native emitter.
pub const STR_METHODS: &[&str] = &[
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
#[must_use]
pub fn is_bytes_class_method_name(name: &str) -> bool {
    matches!(name, "fromhex" | "maketrans")
}

/// Report whether `name` is a class method provided by `str`.
#[must_use]
pub fn is_str_class_method_name(name: &str) -> bool {
    name == "maketrans"
}

/// Report whether `name` is a class method provided by `dict`.
#[must_use]
pub fn is_dict_class_method_name(name: &str) -> bool {
    name == "fromkeys"
}

/// Report whether the emitter handles `name` as a `bytes` method (including
/// `str.encode`) on a receiver of type `receiver`.
#[must_use]
pub fn bytes_method(receiver: RustType, name: &str) -> bool {
    receiver == RustType::Bytes || (receiver, name) == (RustType::String, "encode")
}

/// Report whether the emitter handles `name` as a `str` method on a receiver
/// of type `receiver`.
#[must_use]
pub fn str_method(receiver: RustType, name: &str) -> bool {
    receiver == RustType::String && STR_METHODS.contains(&name)
}

/// Report whether `name` on a set receiver takes any number of iterables.
#[must_use]
pub fn set_variadic(receiver: RustType, name: &str) -> bool {
    match name {
        "union" | "difference" | "intersection" => receiver.is_set(),
        "update" | "difference_update" | "intersection_update" => receiver == RustType::Set,
        _ => false,
    }
}

/// Report whether `name` on a set receiver consumes iterable arguments.
#[must_use]
pub fn set_consumes_iterable(receiver: RustType, name: &str) -> bool {
    set_variadic(receiver, name)
        || (receiver.is_set()
            && matches!(
                name,
                "symmetric_difference"
                    | "issubset"
                    | "issuperset"
                    | "isdisjoint"
                    | "symmetric_difference_update"
            ))
}

/// The parameters that a call can name of `bytes`, `pow` or `round` (for
/// `None`), or of a method of `receiver`. `ty` reports the names that only
/// take a positional argument.
#[must_use]
pub fn method_parameters(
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
