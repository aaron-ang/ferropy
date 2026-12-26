//! The "Did you mean" hint that `CPython`'s traceback adds to a `NameError`.
//!
//! The candidates come from [`Missing`], which the compiler fills in, and
//! the search follows each release's rules over whatever candidates it gets.

mod builtins;

use crate::{Python, strings, suggestions};

use self::builtins::BUILTINS;

/// A module-level name as the hint sees it when the error is raised.
#[derive(Debug)]
pub enum Name {
    /// A name assumed bound whenever code can raise.
    Bound(&'static str),
    /// A name whose binding the function reports at the time of the error.
    Checked(&'static str, fn() -> bool),
}

impl Name {
    fn bound(&self) -> Option<&'static str> {
        match *self {
            Self::Bound(name) => Some(name),
            Self::Checked(name, bound) => bound().then_some(name),
        }
    }
}

/// A name read before anything bound it, with the names its frame offers
/// as suggestions.
#[derive(Debug)]
pub struct Missing {
    /// The name the code read.
    pub name: &'static str,
    /// The local names of the frame that read it, in the order the hint
    /// searches them on the target release.
    pub locals: &'static [&'static str],
    /// The names of the frame's module, in the order its namespace holds them.
    pub globals: &'static [Name],
    /// Whether the frame's `self` has an attribute called `name`.
    pub self_attribute: bool,
    /// Whether `name` names a standard library module.
    pub standard_library: bool,
}

impl Missing {
    /// The text the traceback appends to the error's message on `python`,
    /// which is empty when it suggests nothing.
    #[must_use]
    pub fn hint(&self, python: Python) -> String {
        let globals: Vec<&str> = self.globals.iter().filter_map(Name::bound).collect();
        let builtins: Vec<&str> = BUILTINS
            .iter()
            .filter(|(_, since)| *since <= python)
            .map(|(name, _)| *name)
            .collect();
        hint(
            self.name,
            &Candidates {
                locals: self.locals,
                globals: &globals,
                builtins: &builtins,
                self_attribute: self.self_attribute,
                standard_library: self.standard_library,
            },
            python,
        )
    }
}

/// The names a hint may suggest, from whichever source supplies them.
struct Candidates<'a> {
    locals: &'a [&'a str],
    globals: &'a [&'a str],
    builtins: &'a [&'a str],
    self_attribute: bool,
    standard_library: bool,
}

fn hint(name: &str, candidates: &Candidates, python: Python) -> String {
    if python < Python::V3_12 {
        return suggest(name, candidates, python).map_or_else(String::new, |suggestion| {
            format!(". Did you mean: '{suggestion}'?")
        });
    }
    let suggestion = suggest(name, candidates, python);
    let mut hint = match &suggestion {
        Some(suggestion) if python >= Python::V3_15 && !suggestion.is_ascii() => {
            let quoted = format!("'{suggestion}'");
            format!(". Did you mean: {quoted} ({})?", strings::ascii(&quoted))
        }
        Some(suggestion) => format!(". Did you mean: '{suggestion}'?"),
        None => String::new(),
    };
    if candidates.standard_library {
        if suggestion.is_some() {
            hint.extend([" Or did you forget to import '", name, "'?"]);
        } else {
            hint = format!(". Did you forget to import '{name}'?");
        }
    }
    hint
}

// 3.11 and 3.12 search the locals, the globals and the builtins in turn,
// and later releases search them as one list.
fn suggest(name: &str, candidates: &Candidates, python: Python) -> Option<String> {
    if python >= Python::V3_12 && candidates.self_attribute {
        return Some(format!("self.{name}"));
    }
    if python < Python::V3_13 {
        return [candidates.locals, candidates.globals, candidates.builtins]
            .into_iter()
            .find_map(|tier| suggestions::closest(name, tier))
            .map(str::to_owned);
    }
    let all: Vec<&str> = [candidates.locals, candidates.globals, candidates.builtins].concat();
    let found = suggestions::closest(name, &all);
    // 3.15 retries by code points when the search over bytes finds nothing.
    let found = match found {
        None if python >= Python::V3_15 => suggestions::closest_by_char(name, &all),
        found => found,
    };
    found.map(str::to_owned)
}

#[cfg(test)]
mod tests;
