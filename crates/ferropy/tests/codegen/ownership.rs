use indoc::indoc;

use crate::differential::{self, assert_translation};
use crate::support::Program;

#[test]
fn mutable_aliases() {
    assert_translation!(include_str!("../fixtures/ownership_aliases.py"));
}

#[test]
fn failing_mutation_arguments() {
    differential::compare_program_message(
        indoc! {"
            def transfer_then_fail(xs: list[int]) -> list[int]:
                alias = xs
                alias.append(alias[0])
                return alias

            transfer_then_fail([])
        "},
        "IndexError: list index out of range",
    );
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
fn verified_handle_moves() {
    assert_translation!(include_str!("../fixtures/ownership_moves.py"));
}

#[test]
fn verified_control_flow_moves() {
    assert_translation!(include_str!("../fixtures/ownership_control_flow.py"));
}

#[test]
fn verified_call_conventions() {
    assert_translation!(include_str!("../fixtures/ownership_calls.py"));
}

#[test]
fn call_conventions_across_modules() {
    assert_translation!(Program::fixture("ownership_modules", "input.py"));
}

#[test]
fn borrowed_truth_tests() {
    assert_translation!(include_str!("../fixtures/ownership_truth.py"));
}

#[test]
fn comparison_retains_operand_borrow() {
    assert_translation!(indoc! {"
        def take(x: str) -> str:
            return x

        def equal(a: str) -> bool:
            result = a == take(a)
            return result

        print(equal('x'))
    "});
}
