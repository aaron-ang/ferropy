//! Check classes that inherit from `enum.Enum`.

use ruff_python_ast::{Expr, StmtClassDef, visitor::Visitor};
use ruff_text_size::Ranged;

use super::{Validator, dataclasses::ClassCells};
use crate::{
    analysis::{
        aliases::InferredType,
        enums::{ATTRIBUTES, Enumeration},
    },
    syntax::Unsupported,
};

impl<'a, 'db> Validator<'a, 'db> {
    // The enumeration that `expr` gives the class of.
    pub(super) fn enumeration(&self, expr: &Expr) -> Option<&'a Enumeration<'a, 'db>> {
        let ty = expr.inferred_type(self.model)?;
        let (class, true) = self.classes.exact(self.model, ty, self.class)? else {
            return None;
        };
        self.classes.entries[class].enumeration.as_ref()
    }

    // Visit the class of an enumeration where the code uses its members.
    pub(super) fn visit_enumeration(&mut self, class: &'a Expr) {
        if self.named_class(class).is_none() {
            self.visit_expr(class);
        }
    }

    pub(super) fn check_enumeration(&mut self, index: usize, class: &StmtClassDef) {
        let classes = self.classes;
        let entry = &classes.entries[index];
        let name = class.name.range();
        if classes.line(index)[1..]
            .iter()
            .any(|&base| classes.entries[base].enumeration.is_some())
        {
            let construct = "class that inherits from an enum of the program";
            self.unsupported(name, &Unsupported::new(construct, true));
        }
        let Some(enumeration) = &entry.enumeration else {
            return;
        };
        for (range, construct) in &enumeration.problems {
            self.unsupported(*range, construct);
        }
        if entry.dataclass.is_some() {
            self.unsupported(name, &Unsupported::new("dataclass that is an enum", true));
        }
        // `Enum` keeps code from changing some attributes only.
        if !entry.assignments.is_empty() || !entry.reflections.is_empty() {
            let construct = "enum whose attributes the program sets or deletes";
            self.unsupported(name, &Unsupported::new(construct, true));
        }
        let mut cells = ClassCells {
            model: self.model,
            found: None,
        };
        cells.visit_body(&class.body);
        if let Some(range) = cells.found {
            let construct = "`super` or `__class__` in an enum";
            self.unsupported(range, &Unsupported::new(construct, true));
        }
    }

    // The construct that keeps the emitter from accessing the attribute `name`
    // of the enumeration `class` or of one of its members.
    pub(super) fn enum_attribute_error(
        &self,
        class: usize,
        on_class: bool,
        name: &str,
    ) -> Option<Unsupported> {
        let enumeration = self.classes.entries[class].enumeration.as_ref()?;
        if on_class {
            return None;
        }
        // Python 3.11 has no such attribute.
        if enumeration.has(name) {
            let construct = format!("reading the enum member `{name}` through another member");
            return Some(Unsupported::new(construct, false));
        }
        let known = ATTRIBUTES.contains(&name)
            || self.classes.member(class, name).is_some()
            || self.classes.generates(class, name);
        (!known).then(|| Unsupported::new(format!("attribute `{name}` of an enum member"), true))
    }
}
