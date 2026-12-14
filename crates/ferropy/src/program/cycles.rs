//! Separate possible re-entry from cycles made entirely of eager imports.

use std::collections::HashSet;

use ruff_text_size::TextRange;

use super::Program;

#[derive(Default)]
pub(super) struct Graph {
    // The reverse of every edge traversed by the loader, including packages.
    pub(super) importers: Vec<Vec<usize>>,
    pub(super) finished: Vec<usize>,
    // Only explicit, module-level imports participate in rejection.
    pub(super) eager: Vec<Vec<(usize, TextRange)>>,
}

impl Graph {
    pub(super) fn analyze(self, program: &mut Program) {
        // Kosaraju's second pass. The loader has already visited the forward
        // graph in depth-first order. Walking backwards in reverse finish
        // order finds every member, including overlapping cycles.
        let mut seen = vec![false; program.modules.len()];
        for root in self.finished.into_iter().rev() {
            if seen[root] {
                continue;
            }
            let mut pending = vec![root];
            seen[root] = true;
            while let Some(module) = pending.pop() {
                for &parent in &self.importers[module] {
                    if !seen[parent] {
                        seen[parent] = true;
                        program.modules[root].cyclic = true;
                        program.modules[parent].cyclic = true;
                        pending.push(parent);
                    }
                }
            }
        }

        // A deferred edge can discover a module before its eager importer.
        // Check the eager graph independently so that discovery order cannot
        // hide a second, entirely eager path around the same cycle.
        let mut visited = vec![false; program.modules.len()];
        let mut stack = Vec::new();
        for root in 0..program.modules.len() {
            if !visited[root] {
                program.check_eager(root, &self.eager, &mut visited, &mut stack);
            }
        }
    }
}

impl Program<'_> {
    fn check_eager(
        &mut self,
        module: usize,
        edges: &[Vec<(usize, TextRange)>],
        visited: &mut [bool],
        stack: &mut Vec<usize>,
    ) {
        visited[module] = true;
        stack.push(module);
        let mut targets = HashSet::new();
        for &(target, range) in &edges[module] {
            if !targets.insert(target) {
                continue;
            }
            if !visited[target] {
                self.check_eager(target, edges, visited, stack);
            } else if let Some(start) = stack.iter().position(|&open| open == target) {
                let path = stack[start..]
                    .iter()
                    .chain([&target])
                    .map(|&index| format!("`{}`", self.modules[index].name))
                    .collect::<Vec<_>>();
                let construct = format!("import cycle ({})", path.join(" -> "));
                self.cycles.push((module, range, construct));
            }
        }
        stack.pop();
    }
}
