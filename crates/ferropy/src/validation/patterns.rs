//! Check class patterns.

use std::collections::HashSet;

use ruff_python_ast::{MatchCase, PatternMatchClass, PatternOrKeyword, visitor};
use ruff_text_size::Ranged;
use ty_python_semantic::types::Type;

use super::{Validator, classes};
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        class_patterns,
        classes::Lookup,
        exceptions::{self, Attribute},
    },
    syntax::{self, Unsupported},
};

impl<'a> Validator<'a, '_> {
    pub(super) fn class_pattern(&mut self, pattern: &'a PatternMatchClass) {
        if analysis::never(self.model, &pattern.cls) {
            return;
        }
        let builtin = self.program.builtin_source(self.module, &pattern.cls);
        let (module, class) = builtin.unwrap_or((self.module, &pattern.cls));
        let model = &self.program.modules[module].model;
        if analysis::builtin_class(model, class).is_some() {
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
        } else if let Some(line) = exceptions::builtin_line(model, class) {
            if let Some(planned) = exceptions::missing(line[0]) {
                let construct = format!("class pattern for `{}`", line[0]);
                self.unsupported(pattern.cls.range(), &Unsupported::new(construct, planned));
            }
            for pattern in pattern.arguments.iter_positionals() {
                let construct = "positional pattern for a built-in exception";
                self.unsupported(pattern.range(), &Unsupported::new(construct, false));
            }
            for (name, pattern) in class_patterns::keywords(pattern) {
                let available = match Attribute::named(&name) {
                    Some(Attribute::Args) => true,
                    Some(Attribute::Code) => line.contains(&"SystemExit"),
                    Some(Attribute::Message | Attribute::Exceptions) => {
                        exceptions::is_group(line[0])
                    }
                    Some(Attribute::Cause | Attribute::Value) | None => false,
                };
                if !available {
                    self.unsupported(pattern.range(), &classes::builtin_attribute(&name));
                }
            }
        } else if builtin.is_some() {
            for item in &pattern.arguments.items {
                let construct = "arguments in a pattern of `object` or `type`";
                self.unsupported(item.pattern().range(), &Unsupported::new(construct, false));
            }
        } else if self.typed && !self.reads_alias(&pattern.cls) {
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
        if syntax::special_name(name) || name.starts_with("__") {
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
        let builtin = |class| matches!(self.classes.lookup(class, name), Lookup::Exception(_));
        if family().any(builtin) {
            return Attribute::named(name)
                .is_none()
                .then(|| classes::builtin_attribute(name));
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
