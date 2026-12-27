//! Reject a module-level `__getattr__`. `CPython` calls it for a missing module
//! attribute, and native code never does.

use ruff_db::parsed::ParsedModuleRef;
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::SemanticModel;

use crate::{analysis, diagnostics::Report, syntax::Unsupported};

/// Report each statement that binds `__getattr__` in the module.
pub(super) fn check(model: &SemanticModel, parsed: &ParsedModuleRef, report: &mut Report) {
    let db = model.db();
    for definition in analysis::global_definitions(model, "__getattr__") {
        let kind = definition.kind(db);
        let target = kind.target_range(parsed);
        let declares = matches!(kind, DefinitionKind::AnnotatedAssignment(assignment)
            if assignment.value(parsed).is_none());
        if !declares && !analysis::unreachable(model, target) {
            let message = Unsupported::new("a module-level `__getattr__`", false).message();
            report.add(model.file(), target, "unsupported-syntax", message);
        }
    }
}
