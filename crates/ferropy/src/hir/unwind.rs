//! Unwind analysis re-exported from `ferropy-hir`.

#[allow(unused_imports)]
pub(crate) use ferropy_hir::unwind::{BlockExits, ExitKind, ExitTarget, HirUnwind, LoopUnwind};

#[cfg(test)]
mod tests;
