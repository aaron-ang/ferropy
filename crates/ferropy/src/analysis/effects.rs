mod context;
mod graph;
mod lower;
mod model;
mod resolve;
mod summaries;

pub(crate) use model::{Cause, Effect, Origin};

use std::collections::HashMap;

use ruff_python_ast::StmtFunctionDef;
use ruff_text_size::{Ranged as _, TextRange};

use self::model::{Argument, Callback, Invocation, Phase, ResultKind, Summary, Value, Values};
use crate::program::Program;

pub(crate) struct Analysis {
    modules: Vec<Vec<Origin>>,
    functions: HashMap<(usize, TextRange), Vec<Origin>>,
}
impl Analysis {
    pub(crate) fn module(&self, module: usize) -> &[Origin] {
        &self.modules[module]
    }
    pub(crate) fn function(&self, module: usize, function: &StmtFunctionDef) -> Option<&[Origin]> {
        self.functions
            .get(&(module, function.range()))
            .map(Vec::as_slice)
    }
}

pub(crate) fn analyze(program: &Program<'_>) -> Analysis {
    graph::analyze(program)
}

#[cfg(test)]
mod tests;
