//! Semantic queries isolated from `codegen/`, returning plain data and plan
//! types so emitters do not depend directly on `ty_*` internals.

pub(crate) mod builtins;
