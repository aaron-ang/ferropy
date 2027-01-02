//! HIR-level ownership CFG lowering and liveness analysis re-exported from `ferropy-hir`.

#[allow(unused_imports)]
pub(crate) use ferropy_hir::ownership::{BlockLiveness, HirOwnership, StmtLiveness};

#[cfg(test)]
mod tests;
