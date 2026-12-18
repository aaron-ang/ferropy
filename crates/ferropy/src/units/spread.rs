//! Decide which units need the interpreter, and why.

use ruff_text_size::{Ranged, TextRange};

use super::{Kind, Reason, Unit};

/// Mark the units with errors, and the units that depend on them through a
/// reference of a kind that `spreads` accepts.
pub(super) fn fall_back(units: &mut [Unit], spreads: impl Fn(Kind) -> bool) {
    // An error on a reference to another unit, such as a call whose result
    // has no type, may only repeat that the other unit falls back, so such
    // errors seed last. Any other error seeds a fallback now.
    for unit in units.iter_mut() {
        let unexplained = |error: &&TextRange| {
            !unit
                .references
                .iter()
                .any(|reference| spreads(reference.kind) && error.contains_range(reference.range))
        };
        let error = unit.errors.iter().find(unexplained);
        let failure = unit.failures.iter().find(unexplained);
        unit.fallback = match (error, failure) {
            (Some(&error), _) => Some((Reason::Rejected, error)),
            (None, Some(&failure)) => Some((failed(unit, failure), failure)),
            (None, None) => None,
        };
    }
    // Then mark the rest one at a time, so each unit an earlier one explains
    // names its dependency.
    loop {
        spread(units, &spreads);
        let Some(unit) = units.iter_mut().find(|unit| {
            unit.fallback.is_none() && !(unit.errors.is_empty() && unit.failures.is_empty())
        }) else {
            break;
        };
        unit.fallback = Some(match unit.errors.first() {
            Some(&error) => (Reason::Rejected, error),
            None => (failed(unit, unit.failures[0]), unit.failures[0]),
        });
    }
}

// The emitter records a function whose signature failed at its name.
fn failed(unit: &Unit, failure: TextRange) -> Reason {
    if unit.function.is_some_and(|def| def.name.range() == failure) {
        Reason::Signature
    } else {
        Reason::Failed
    }
}

// Make each unit that depends on one that falls back fall back too, until
// no more do.
fn spread(units: &mut [Unit], spreads: &impl Fn(Kind) -> bool) {
    let mut changed = true;
    while changed {
        changed = false;
        for index in 0..units.len() {
            let unit = &units[index];
            if unit.fallback.is_some() {
                continue;
            }
            let found = unit
                .references
                .iter()
                .find(|reference| {
                    spreads(reference.kind) && units[reference.target].fallback.is_some()
                })
                .map(|reference| {
                    let (kind, name) = (reference.kind, reference.name.clone());
                    let reason = match &reference.star {
                        Some(import) => Reason::Star(kind, name, import.clone()),
                        None => Reason::Depends(kind, name),
                    };
                    (reason, reference.range)
                });
            if found.is_some() {
                units[index].fallback = found;
                changed = true;
            }
        }
    }
}
