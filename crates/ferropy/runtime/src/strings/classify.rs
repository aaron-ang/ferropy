//! Methods that test what kind of characters a string holds. Each is false
//! for an empty string, except `isascii` and `isprintable`.

use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{GeneralCategoryGroup, NumericType, XidContinue, XidStart},
};

use super::{in_category, is_printable, is_space};

/// Report whether every character is a letter, as `str.isalpha` does.
#[must_use]
pub fn isalpha(value: &str) -> bool {
    all_nonempty(value, is_letter)
}

/// Report whether every character is a decimal digit, as `str.isdecimal` does.
#[must_use]
pub fn isdecimal(value: &str) -> bool {
    all_nonempty(value, |c| numeric_type(c) == NumericType::Decimal)
}

/// Report whether every character is a digit, as `str.isdigit` does.
#[must_use]
pub fn isdigit(value: &str) -> bool {
    all_nonempty(value, |c| {
        let kind = numeric_type(c);
        kind == NumericType::Digit || kind == NumericType::Decimal
    })
}

/// Report whether every character is numeric, as `str.isnumeric` does.
#[must_use]
pub fn isnumeric(value: &str) -> bool {
    all_nonempty(value, is_numeric)
}

/// Report whether every character is a letter or numeric, as `str.isalnum`
/// does.
#[must_use]
pub fn isalnum(value: &str) -> bool {
    all_nonempty(value, |c| is_letter(c) || is_numeric(c))
}

/// Report whether every character is ASCII, as `str.isascii` does.
#[must_use]
pub fn isascii(value: &str) -> bool {
    value.is_ascii()
}

/// Report whether every character is whitespace, as `str.isspace` does.
#[must_use]
pub fn isspace(value: &str) -> bool {
    all_nonempty(value, is_space)
}

/// Report whether every character is printable, as `str.isprintable` does.
#[must_use]
pub fn isprintable(value: &str) -> bool {
    value.chars().all(is_printable)
}

/// Report whether the text is a valid identifier, as `str.isidentifier` does.
/// The text is not normalized first.
#[must_use]
pub fn isidentifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || CodePointSetData::new::<XidStart>().contains(c))
        && chars.all(|c| CodePointSetData::new::<XidContinue>().contains(c))
}

fn all_nonempty(value: &str, test: impl Fn(char) -> bool) -> bool {
    !value.is_empty() && value.chars().all(test)
}

fn is_letter(c: char) -> bool {
    in_category(c, GeneralCategoryGroup::Letter)
}

fn is_numeric(c: char) -> bool {
    numeric_type(c) != NumericType::None
}

fn numeric_type(c: char) -> NumericType {
    CodePointMapData::<NumericType>::new().get(c)
}
