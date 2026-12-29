//! Methods that change or test the case of text. Each follows `CPython`'s
//! rules, which decide the final sigma and the start of a word from the cased
//! letters before and after a character.

use icu_casemap::{CaseMapper, options::TitlecaseOptions};
use icu_locale_core::LanguageIdentifier;
use icu_properties::{
    CodePointSetData,
    props::{CaseIgnorable, Cased},
};
use unicode_general_category::{self, GeneralCategory};

/// Uppercase every character, as `str.upper` does.
#[must_use]
pub fn upper(value: &str) -> String {
    value.to_uppercase()
}

/// Lowercase every character, as `str.lower` does.
#[must_use]
pub fn lower(value: &str) -> String {
    value.to_lowercase()
}

/// Fold every character for caseless matching, as `str.casefold` does.
#[must_use]
pub fn casefold(value: &str) -> String {
    CaseMapper::new().fold_string(value).into_owned()
}

/// Titlecase the first character and lowercase the others.
#[must_use]
pub fn capitalize(value: &str) -> String {
    let chars = value.chars().collect::<Vec<_>>();
    let mut out = String::with_capacity(value.len());
    if let Some(&first) = chars.first() {
        push_titlecase(&mut out, first);
    }
    for at in 1..chars.len() {
        push_lowercase(&mut out, &chars, at);
    }
    out
}

/// Titlecase the first character of each run of cased characters and
/// lowercase the others.
#[must_use]
pub fn title(value: &str) -> String {
    let chars = value.chars().collect::<Vec<_>>();
    let mut out = String::with_capacity(value.len());
    let mut after_cased = false;
    for (at, &c) in chars.iter().enumerate() {
        if after_cased {
            push_lowercase(&mut out, &chars, at);
        } else {
            push_titlecase(&mut out, c);
        }
        after_cased = CodePointSetData::new::<Cased>().contains(c);
    }
    out
}

/// Exchange the case of each cased character: lowercase letters become
/// uppercase, and uppercase letters become lowercase.
#[must_use]
pub fn swapcase(value: &str) -> String {
    let chars = value.chars().collect::<Vec<_>>();
    let mut out = String::with_capacity(value.len());
    for (at, &c) in chars.iter().enumerate() {
        if c.is_lowercase() {
            out.extend(c.to_uppercase());
        } else if c.is_uppercase() {
            push_lowercase(&mut out, &chars, at);
        } else {
            out.push(c);
        }
    }
    out
}

/// Report whether the text has a lowercase letter and no uppercase or
/// titlecase letter, as `str.islower` does.
#[must_use]
pub fn islower(value: &str) -> bool {
    let mut lowercase = false;
    for c in value.chars() {
        if is_upper(c) {
            return false;
        }
        lowercase |= c.is_lowercase();
    }
    lowercase
}

/// Report whether the text has an uppercase letter and no lowercase or
/// titlecase letter, as `str.isupper` does.
#[must_use]
pub fn isupper(value: &str) -> bool {
    let mut uppercase = false;
    for c in value.chars() {
        if c.is_lowercase() || is_title(c) {
            return false;
        }
        uppercase |= c.is_uppercase();
    }
    uppercase
}

/// Report whether the text is titlecased: each word starts with an uppercase
/// or titlecase letter and continues with lowercase letters, as `str.istitle`
/// does.
#[must_use]
pub fn istitle(value: &str) -> bool {
    let mut cased = false;
    let mut after_cased = false;
    for c in value.chars() {
        let starts_word = is_upper(c);
        if starts_word || c.is_lowercase() {
            if starts_word == after_cased {
                return false;
            }
            after_cased = true;
            cased = true;
        } else {
            after_cased = false;
        }
    }
    cased
}

fn is_upper(c: char) -> bool {
    c.is_uppercase() || is_title(c)
}

fn is_title(c: char) -> bool {
    unicode_general_category::get_general_category(c) == GeneralCategory::TitlecaseLetter
}

// Titlecase `c` with its full mapping, as CPython's `str.title` does.
fn push_titlecase(out: &mut String, c: char) {
    let mut buffer = [0; 4];
    let single = c.encode_utf8(&mut buffer);
    out.push_str(
        &CaseMapper::new().titlecase_segment_with_only_case_data_to_string(
            single,
            &LanguageIdentifier::UNKNOWN,
            TitlecaseOptions::default(),
        ),
    );
}

// Lowercase `chars[at]`, which is a final sigma where CPython's rule puts one.
fn push_lowercase(out: &mut String, chars: &[char], at: usize) {
    let c = chars[at];
    if c == 'Σ' && is_final_sigma(chars, at) {
        out.push('ς');
    } else {
        out.extend(c.to_lowercase());
    }
}

// Whether the sigma at `at` follows a cased letter and no cased letter
// follows it, ignoring case-ignorable characters on both sides.
fn is_final_sigma(chars: &[char], at: usize) -> bool {
    let ignorable = CodePointSetData::new::<CaseIgnorable>();
    let cased = CodePointSetData::new::<Cased>();
    let before = chars[..at].iter().rev().find(|&&c| !ignorable.contains(c));
    let after = chars[at + 1..].iter().find(|&&c| !ignorable.contains(c));
    before.is_some_and(|&c| cased.contains(c)) && !after.is_some_and(|&c| cased.contains(c))
}
