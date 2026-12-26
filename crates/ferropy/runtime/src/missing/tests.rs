use super::{Candidates, hint};
use crate::Python;

const RELEASES: [Python; 5] = [
    Python::V3_11,
    Python::V3_12,
    Python::V3_13,
    Python::V3_14,
    Python::V3_15,
];

fn candidates<'a>(locals: &'a [&'a str], globals: &'a [&'a str]) -> Candidates<'a> {
    Candidates {
        locals,
        globals,
        builtins: &["len", "print"],
        self_attribute: false,
        standard_library: false,
    }
}

// Each expected hint is what CPython prints for a function that reads
// `name` with these locals and globals.
#[test]
fn searches_each_release_in_its_order() {
    // 3.11 and 3.12 stop at the first list with a match, and later releases
    // take the closest match over all of them.
    let tiers = candidates(&["lennox"], &["lens"]);
    for python in RELEASES {
        let expected = if python < Python::V3_13 {
            ". Did you mean: 'lennox'?"
        } else {
            ". Did you mean: 'lens'?"
        };
        assert_eq!(hint("lenn", &tiers, python), expected, "{python:?}");
    }
}

#[test]
fn suggests_attributes_of_self_from_3_12() {
    let mut method = candidates(&["self", "append"], &[]);
    method.self_attribute = true;
    assert_eq!(
        hint("appendd", &method, Python::V3_11),
        ". Did you mean: 'append'?"
    );
    for python in &RELEASES[1..] {
        assert_eq!(
            hint("appendd", &method, *python),
            ". Did you mean: 'self.appendd'?"
        );
    }
}

#[test]
fn suggests_standard_library_imports_from_3_12() {
    let mut module = candidates(&[], &["syss"]);
    module.standard_library = true;
    assert_eq!(
        hint("sys", &module, Python::V3_11),
        ". Did you mean: 'syss'?"
    );
    assert_eq!(
        hint("sys", &module, Python::V3_12),
        ". Did you mean: 'syss'? Or did you forget to import 'sys'?"
    );
    module.globals = &[];
    assert_eq!(hint("sys", &module, Python::V3_11), "");
    assert_eq!(
        hint("sys", &module, Python::V3_14),
        ". Did you forget to import 'sys'?"
    );
}

#[test]
fn escapes_suggestions_outside_ascii_from_3_15() {
    let accented = candidates(&["café"], &[]);
    assert_eq!(
        hint("cafe", &accented, Python::V3_14),
        ". Did you mean: 'café'?"
    );
    assert_eq!(
        hint("cafe", &accented, Python::V3_15),
        ". Did you mean: 'café' ('caf\\xe9')?"
    );
}

// Each differing two-byte character costs two edits over bytes, which the
// 3.15 retry over code points counts as one.
#[test]
fn retries_by_code_point_on_3_15() {
    let wide = candidates(&["xxxxéé"], &[]);
    assert_eq!(hint("xxxxāā", &wide, Python::V3_14), "");
    assert_eq!(
        hint("xxxxāā", &wide, Python::V3_15),
        ". Did you mean: 'xxxxéé' ('xxxx\\xe9\\xe9')?"
    );
}
