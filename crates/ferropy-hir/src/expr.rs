//! Frontend-independent expression and pattern literal vocabulary.

/// Conversion flag on an f-string interpolation field (`!s`, `!r`, `!a`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirConversion {
    None,
    Str,
    Repr,
    Ascii,
}

/// Singleton literal in a `match` pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HirSingleton {
    None,
    True,
    False,
}

/// Lowered Python numeric literal value.
#[derive(Clone, Debug, PartialEq)]
pub enum HirNumber {
    Int { value: Option<i64>, text: String },
    Float(f64),
    Complex { real: f64, imag: f64 },
}
