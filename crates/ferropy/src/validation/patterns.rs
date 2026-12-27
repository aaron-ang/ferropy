//! Check class patterns.

use std::collections::HashSet;

use ruff_python_ast::{MatchCase, PatternMatchClass, PatternOrKeyword, visitor};
use ruff_text_size::Ranged;
use ty_python_semantic::{HasType, types::Type};

use super::{Validator, classes};
use crate::{
    analysis::{self, class_patterns, classes::Lookup},
    syntax::Unsupported,
};

impl<'a> Validator<'a, '_> {
    pub(super) fn class_pattern(&mut self, pattern: &'a PatternMatchClass) {
        if analysis::never(self.model, &pattern.cls) {
            return;
        }
        if analysis::builtin_class(self.model, &pattern.cls).is_some() {
            for item in &pattern.arguments.items {
                if let PatternOrKeyword::Keyword(keyword) = item {
                    let construct = format!(
                        "attribute `{}` in a pattern of a built-in class",
                        keyword.attr
                    );
                    self.unsupported(keyword.range(), &Unsupported::new(construct, true));
                }
            }
        } else if let Some(class) = self.named_class(&pattern.cls) {
            match class_patterns::attributes(self.classes, class, pattern) {
                Ok(attributes) => {
                    let mut read = HashSet::new();
                    for (name, pattern) in attributes {
                        if let Some(unsupported) = self.pattern_attribute(class, &name) {
                            self.unsupported(pattern.range(), &unsupported);
                        } else if read.contains(&name) {
                            let construct =
                                format!("class pattern that tests the attribute `{name}` twice");
                            self.unsupported(pattern.range(), &Unsupported::new(construct, false));
                        }
                        read.insert(name);
                    }
                }
                Err(unsupported) => self.unsupported(pattern.range(), &unsupported),
            }
        } else if self.typed {
            self.add(
                &*pattern.cls,
                "unsupported-class",
                "is not a class that a class pattern supports",
            );
        }
        visitor::walk_pattern_arguments(self, &pattern.arguments);
    }

    // The construct that keeps a pattern of `class` from reading `name`.
    fn pattern_attribute(&self, class: usize, name: &str) -> Option<Unsupported> {
        // Python does not mangle the names in a pattern.
        if classes::special(name) || name.starts_with("__") {
            let construct = format!("attribute `{name}` in a class pattern");
            return Some(Unsupported::new(construct, false));
        }
        let family = || self.program.classes.family(class);
        let method = family().any(|class| {
            matches!(
                self.classes.lookup(class, name),
                Lookup::Function { .. } | Lookup::Other
            ) || self.binds_function(class, name)
        });
        if method {
            let construct = format!("method `{name}` in a class pattern");
            return Some(Unsupported::new(construct, true));
        }
        let known = |class| {
            class_patterns::attribute_type(self.program, self.classes, class, name).is_some()
        };
        (!family().any(known)).then(|| {
            let construct = format!("attribute `{name}`, which nothing sets, in a class pattern");
            Unsupported::new(construct, false)
        })
    }

    // Reject a case that ty can take to match every object of a class although
    // an object may lack an attribute that the pattern reads.
    pub(super) fn covering_pattern(&mut self, case: &MatchCase) {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let passes = case.guard.as_deref().is_none_or(|guard| {
            guard
                .inferred_type(self.model)
                .is_none_or(|ty| ty.is_assignable_to(db, &environment, Type::AlwaysTruthy))
        });
        if !passes {
            return;
        }
        let unproven = class_patterns::unproven(
            self.program,
            self.classes,
            self.model,
            self.class,
            &case.pattern,
        );
        for (range, name) in unproven {
            let construct = format!(
                "class pattern without a guard that reads `{name}`, which an object may lack,"
            );
            self.unsupported(range, &Unsupported::new(construct, false));
        }
    }
}
