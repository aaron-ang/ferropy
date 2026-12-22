use indoc::indoc;

use crate::differential::{self, assert_translation};

#[test]
fn rejects_implicit_boolean_coercion() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def take(value: bool) -> None:
            print(value)

        xs: list[int] = [True]
        alias = xs
        if isinstance(xs[0], bool):
            alias[0] = 5
            take(xs[0])
    "}), @"input.py:8:10: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool` is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def take(value: bool | None) -> None:
            print(value)

        xs: list[int | None] = [True]
        alias = xs
        if isinstance(xs[0], bool):
            alias[0] = 5
            take(xs[0])
    "}), @"input.py:8:10: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool | None` is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def take(xs: list[int]) -> bool:
            alias = xs
            if isinstance(xs[0], bool):
                alias[0] = 5
                return xs[0]
            return False

        print(take([True]))
    "}), @"input.py:5:16: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool` is not supported");
}

#[test]
fn rejects_boolean_container_boundaries_without_kind_proof() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(x: bool | None) -> bool | None:
            return x

        d: dict[str, bool] = {'k': True}
        flags: list[bool | None] = [None, False]
        print(f(d.get('k')))
        print(f(d.get('z')))
        print(f(flags[1]))
    "}), @"
    input.py:6:9: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool | None` is not supported
    input.py:7:9: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool | None` is not supported
    input.py:8:9: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool | None` is not supported
    ");
}

#[test]
fn annotated_bindings_preserve_runtime_kinds() {
    assert_translation!(indoc! {"
        def run(items: list[int]) -> None:
            alias = items
            if isinstance(items[0], bool):
                alias[0] = 5
                value: bool = items[0]
                print(value)
                value = False
                print(value)

        run([True])
    "});
}

#[test]
fn rejects_boolean_values_without_operand_kind_proof() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        xs: list[int] = [True]
        alias = xs
        if isinstance(xs[0], bool):
            alias[0] = 5
            print(xs[0] or False)
            print((xs[0] and True) or False)
    "}), @"
    input.py:5:11: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool` is not supported
    input.py:6:12: error[unsupported-operation] implicitly converting a value with an unproven runtime kind to `bool` is not supported
    ");
}

#[test]
fn truth_contexts_preserve_short_circuit_order() {
    assert_translation!(include_str!("../fixtures/boolean_conditions.py"));
}
