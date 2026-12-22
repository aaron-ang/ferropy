use ruff_text_size::{Ranged as _, TextSize};

use super::Report;
use crate::analysis::effects::{self, Cause, Effect, Origin};
use crate::program::Program;
use crate::units::{Mode, Placement};

pub(crate) fn report(program: &Program<'_>, report: &mut Report, placements: &[Placement<'_>]) {
    let analysis = effects::analyze(program);
    for placement in placements {
        if matches!(placement.mode, Mode::Native) {
            continue;
        }
        let module = placement.module;
        let namespace = &program.modules[module].name;
        let qualify = |name: String| {
            if namespace == "__main__" {
                name
            } else {
                format!("{namespace}.{name}")
            }
        };
        let subject = match (placement.function, placement.class) {
            (Some(function), Some(class)) => {
                format!(
                    "the body of `{}`",
                    qualify(format!("{}.{}", class.name, function.name))
                )
            }
            (Some(function), None) => {
                format!("the body of `{}`", qualify(function.name.to_string()))
            }
            (None, _) => format!("initialization of `{}`", program.modules[module].name),
        };
        let origins = match placement.function {
            Some(function) => analysis.function(module, function),
            None => Some(analysis.module(module)),
        };
        let Some(origins) = origins else {
            if let Some(function) = placement.function {
                report.note(
                    program.modules[module].model.file(),
                    function.name.range(),
                    None,
                    "execution-effects",
                    format!("Execution effects of {subject} are unproven; single-threaded Rust execution is not established"),
                );
            }
            continue;
        };
        let Some(witness) = origins
            .iter()
            .filter(|origin| matches!(origin.effect, Effect::Thread | Effect::Unknown))
            .min_by_key(|origin| priority(origin))
        else {
            continue;
        };
        let descriptions: Vec<_> = [
            Effect::Thread,
            Effect::Process,
            Effect::Suspend,
            Effect::Unknown,
        ]
        .into_iter()
        .filter(|effect| origins.iter().any(|origin| origin.effect == *effect))
        .map(description)
        .collect();
        let reason = if witness.effect == Effect::Unknown {
            format!(" ({})", explanation(witness.cause))
        } else {
            String::new()
        };
        report.note(
            program.modules[witness.module].model.file(),
            witness.range,
            None,
            "execution-effects",
            format!(
                "Execution effects of {subject}: {}{reason}; single-threaded Rust execution is not established",
                descriptions.join(", "),
            ),
        );
    }
}

fn priority(origin: &Origin) -> (u8, u8, usize, TextSize) {
    let effect = u8::from(origin.effect != Effect::Thread);
    let cause = match origin.cause {
        Cause::OpaqueCall => 0,
        Cause::Protocol => 1,
        Cause::Attribute => 2,
        Cause::DynamicBinding => 3,
        Cause::Lifetime => 4,
        Cause::Import => 5,
        Cause::Unsupported => 6,
        Cause::Primitive(_) => 7,
    };
    (effect, cause, origin.module, origin.range.start())
}

fn description(effect: Effect) -> &'static str {
    match effect {
        Effect::Thread => "may start threads",
        Effect::Process => "may start processes",
        Effect::Suspend => "may suspend",
        Effect::Unknown => "has unproven calls or cleanup",
    }
}

fn explanation(cause: Cause) -> &'static str {
    match cause {
        Cause::Primitive(_) => "runtime primitive",
        Cause::OpaqueCall => "unresolved call",
        Cause::DynamicBinding => "unresolved binding",
        Cause::Attribute => "attribute or descriptor dispatch",
        Cause::Protocol => "implicit protocol dispatch",
        Cause::Lifetime => "destruction or deferred cleanup",
        Cause::Import => "import initialization",
        Cause::Unsupported => "unknown execution behavior",
    }
}
