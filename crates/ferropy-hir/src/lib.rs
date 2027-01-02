//! Frontend-independent HIR vocabulary shared by semantic analysis,
//! validation, and Rust code generation.
//!
//! This crate intentionally has no `ty_*` or `ruff_*` dependencies so Cargo
//! enforces that pure HIR types stay decoupled from the Python frontend.

pub mod body;
pub mod builtins;
pub mod decl;
pub mod dunder;
pub mod expr;
pub mod frontend;
pub mod handles;
pub mod library;
pub mod metadata;
pub mod ops;
pub mod ownership;
pub mod query;
pub mod rust_type;
pub mod span;
pub mod syntax;
pub mod unwind;

/// The kind of crate to generate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Crate {
    /// A program whose `main` runs the entry module as `__main__`.
    #[default]
    Binary,
    /// A library that Rust code calls as Python code imports the module.
    ///
    /// The entry module is named after its file, so `__main__` blocks do not
    /// run. The root exports the top-level functions that a literal
    /// `__all__` lists, or without one each function not starting with `_`,
    /// plus `__import__`. Each export runs the module's code first, once.
    /// Module state belongs to the first calling thread. Other threads get a
    /// `RuntimeError`, even after that thread exits. Import cycles are
    /// rejected, because a library resets a module whose code raised.
    Library,
    /// A library whose module also has C ABI functions that read the exports'
    /// defaults. It is a [`Crate::Library`] in every other respect.
    CLibrary,
}

impl Crate {
    /// Report whether this is a library, which Rust or C code calls.
    #[must_use]
    pub fn is_library(self) -> bool {
        matches!(self, Self::Library | Self::CLibrary)
    }
}

/// A Python construct the emitter does not translate.
#[derive(Debug)]
pub struct Unsupported {
    construct: String,
    planned: bool,
}

impl Unsupported {
    /// Build a rejection for `construct`, noting whether a milestone plans it.
    pub fn new(construct: impl Into<String>, planned: bool) -> Self {
        Self {
            construct: construct.into(),
            planned,
        }
    }

    /// Format the user-facing rejection message.
    #[must_use]
    pub fn message(&self) -> String {
        let yet = if self.planned { " yet" } else { "" };
        format!("{} is not supported{yet}", self.construct)
    }
}

/// Report whether Python gives the attribute `name` a meaning of its own.
#[must_use]
pub fn special_name(name: &str) -> bool {
    name.len() > 4 && name.starts_with("__") && name.ends_with("__")
}
