use indoc::indoc;

use crate::differential::{self, assert_translation};

#[test]
fn mutable_aliases() {
    assert_translation!(include_str!("../fixtures/ownership_aliases.py"));
}

#[test]
fn failing_mutation_arguments() {
    differential::compare_program_message(
        indoc! {"
            def take(xs: list[int]) -> int:
                print('take', xs)
                return xs.pop()

            xs: list[int] = []
            xs.append(take(xs))
        "},
        "IndexError: pop from empty list",
    );
    differential::compare_program_message(
        indoc! {"
            def read(d: dict[str, int]) -> int:
                print('read', d)
                return d['missing']

            d: dict[str, int] = {'value': 3}
            d['value'] = read(d)
        "},
        "KeyError: 'missing'",
    );
}

#[test]
fn straight_line_rebinding() {
    assert_translation!(include_str!("../fixtures/ownership_rebinding.py"));
}
