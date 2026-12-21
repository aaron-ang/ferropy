use petgraph::{
    algo,
    graphmap::DiGraphMap,
    visit::{self, DfsEvent},
};
use ruff_text_size::TextRange;

use super::Program;
use crate::diagnostics::Report;
use crate::syntax::Unsupported;

#[derive(Default)]
pub(super) struct Graph {
    imports: DiGraphMap<usize, ()>,
    eager: DiGraphMap<usize, TextRange>,
}

impl Graph {
    pub(super) fn module(&mut self, module: usize) {
        self.imports.add_node(module);
        self.eager.add_node(module);
    }

    pub(super) fn import(&mut self, source: usize, target: usize) {
        self.imports.add_edge(source, target, ());
    }

    pub(super) fn eager_import(&mut self, source: usize, target: usize, range: TextRange) {
        if !self.eager.contains_edge(source, target) {
            self.eager.add_edge(source, target, range);
        }
    }

    pub(super) fn analyze(self, program: &mut Program) {
        for component in algo::kosaraju_scc(&self.imports) {
            if component.len() > 1 || self.imports.contains_edge(component[0], component[0]) {
                for module in component {
                    program.modules[module].cyclic = true;
                }
            }
        }

        // Deferred imports affect initialization but cannot make an eager cycle safe.
        let mut stack = Vec::new();
        visit::depth_first_search(&self.eager, 0..program.modules.len(), |event| match event {
            DfsEvent::Discover(module, _) => stack.push(module),
            DfsEvent::Finish(_, _) => {
                stack.pop();
            }
            DfsEvent::BackEdge(source, target) => {
                let start = stack.iter().position(|&module| module == target).unwrap();
                let path = stack[start..]
                    .iter()
                    .chain([&target])
                    .map(|&index| format!("`{}`", program.modules[index].name))
                    .collect::<Vec<_>>();
                let construct = format!("import cycle ({})", path.join(" -> "));
                program
                    .cycles
                    .push((source, self.eager[(source, target)], construct));
            }
            _ => {}
        });
    }
}

impl Program<'_> {
    /// Report each first-party import cycle once, at the import that
    /// closes it.
    pub(crate) fn check_cycles(&self, report: &mut Report) {
        for (module, range, construct) in &self.cycles {
            report.add(
                self.modules[*module].model.file(),
                *range,
                "import-cycle",
                Unsupported::new(construct.clone(), false).message(),
            );
        }
    }
}
