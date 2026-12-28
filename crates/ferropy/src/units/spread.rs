use std::mem;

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

/// Take why each unit falls back, once [`fall_back`] has marked the units,
/// leaving out the reasons that lie only in a function's decorators. The
/// code that uses such a function names its decorator as the reason.
pub(super) fn undecorated(
    units: &mut [Unit],
    spreads: impl Fn(Kind) -> bool,
) -> Vec<Option<(Reason, TextRange)>> {
    let own: Vec<_> = units
        .iter()
        .map(|unit| {
            let decorators = unit.function.map_or(&[][..], |def| &def.decorator_list);
            let outside = |range: TextRange| {
                !decorators
                    .iter()
                    .any(|decorator| decorator.range().contains_range(range))
            };
            let (_, range) = unit.fallback.as_ref()?;
            if outside(*range) {
                return None;
            }
            let first = |ranges: &[TextRange]| ranges.iter().copied().find(|&range| outside(range));
            Some(
                dependency(units, unit, &spreads, outside)
                    .or_else(|| first(&unit.errors).map(|error| (Reason::Rejected, error)))
                    .or_else(|| {
                        first(&unit.failures).map(|failure| (failed(unit, failure), failure))
                    }),
            )
        })
        .collect();
    // The units whose first reason lies in their decorators.
    let decorated: Vec<_> = own.iter().map(Option::is_some).collect();
    let mut fallbacks: Vec<_> = units
        .iter_mut()
        .zip(own)
        .map(|(unit, own)| own.unwrap_or_else(|| unit.fallback.take()))
        .collect();
    for (unit, fallback) in units.iter().zip(&mut fallbacks) {
        let Some((reason, range)) = fallback else {
            continue;
        };
        if let Reason::Depends(kind, name) = reason
            && unit
                .references
                .iter()
                .any(|reference| reference.range == *range && decorated[reference.target])
        {
            *reason = Reason::Decorated(*kind, mem::take(name));
        }
    }
    fallbacks
}

// The first reference of `unit` in a range that `within` accepts, of a kind
// that `spreads` accepts, to a unit that falls back.
fn dependency(
    units: &[Unit],
    unit: &Unit,
    spreads: &impl Fn(Kind) -> bool,
    within: impl Fn(TextRange) -> bool,
) -> Option<(Reason, TextRange)> {
    let reference = unit.references.iter().find(|reference| {
        spreads(reference.kind)
            && within(reference.range)
            && units[reference.target].fallback.is_some()
    })?;
    let (kind, name) = (reference.kind, reference.name.clone());
    let reason = match &reference.star {
        Some(import) => Reason::Star(kind, name, import.clone()),
        None => Reason::Depends(kind, name),
    };
    Some((reason, reference.range))
}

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
            let found = dependency(units, unit, spreads, |_| true);
            if found.is_some() {
                units[index].fallback = found;
                changed = true;
            }
        }
    }
}
