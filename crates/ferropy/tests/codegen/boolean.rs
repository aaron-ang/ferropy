use indoc::indoc;

use crate::differential;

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
    "}), @"input.py:8:10: error[unsupported-operation] narrowing a mutable container item without proving its current kind is not supported");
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
    differential::compare(indoc! {"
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
    differential::compare(include_str!("../fixtures/boolean_conditions.py"));
}

#[test]
fn values_are_the_operand_that_decides() {
    differential::compare(include_str!("../fixtures/boolean_operands.py"));
    insta::assert_snapshot!(differential::rejected("print(0 or \"s\")"), @r#"input.py:1:7: error[unsupported-operation] `or` with a result of type `Literal["s"]` that leaves out an operand is not supported"#);
}

#[test]
fn rejections_leave_out_conditions_that_only_test_an_operand() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(xs: list[int], a: int, b: int) -> None:
            while (a or b) and xs.__setitem__(0, 1):
                pass
            if a:
                pass
            elif (a and b) or xs.__setitem__(0, 1):
                pass
            print([x for x in xs if (x and a) or xs.__setitem__(0, 1)])
            print(1 if (a and b) or xs.__setitem__(0, 1) else 2)
            print(not ((a and b) or xs.__setitem__(0, 1)))
            assert (a or b) or xs.__setitem__(0, 1), (a and b)
            match a:
                case 1 if (a and b) or xs.__setitem__(0, 1):
                    pass
            if xs.__setitem__(0, 1) or [a and b]:
                pass


        f([1], 1, 2)
    "}), @"
    input.py:2:24: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:2:24: warning[redundant-condition] Expression `xs.__setitem__(0, 1)` is always falsy (has type `None`)
    input.py:6:23: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:6:23: warning[redundant-condition] Expression `xs.__setitem__(0, 1)` is always falsy (has type `None`)
    input.py:8:42: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:8:42: warning[redundant-condition] Expression `xs.__setitem__(0, 1)` is always falsy (has type `None`)
    input.py:9:29: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:9:29: warning[redundant-condition] Expression `xs.__setitem__(0, 1)` is always falsy (has type `None`)
    input.py:10:29: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:10:29: warning[redundant-condition] Expression `xs.__setitem__(0, 1)` is always falsy (has type `None`)
    input.py:11:24: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:11:24: warning[redundant-condition] Expression `xs.__setitem__(0, 1)` is always falsy (has type `None`)
    input.py:13:32: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:13:32: warning[redundant-condition] Expression `xs.__setitem__(0, 1)` is always falsy (has type `None`)
    input.py:15:8: error[unsupported-operation] method `__setitem__` of `list[int]` is not supported
    input.py:15:8: warning[redundant-condition] Expression `xs.__setitem__(0, 1)` is always falsy (has type `None`)
    ");
}
