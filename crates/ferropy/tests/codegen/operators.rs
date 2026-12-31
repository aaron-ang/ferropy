use indoc::{formatdoc, indoc};

use crate::{differential, support::Program};

#[test]
fn powers_shifts_and_bitwise_operators() {
    differential::compare(indoc! {"

        def show(x: int, y: int) -> None:
            print(x & y, x | y, x ^ y, ~x, ~y)
            print(x ** 0, x ** 1, x ** 2, x ** 3, x ** 25)

        for x in [0, 1, -1, 5, -7, 2**62, -(2**63), 2**100, -(3**80)]:
            for y in [0, 3, -4, 2**64, -(2**70)]:
                show(x, y)
            for count in [0, 1, 31, 63, 64, 65, 200]:
                print(x << count, x >> count)
        def flags_of(x: int, y: int) -> int:
            print(x & y, x | y, x ^ y)
            x ^= y
            return x
        print(flags_of(True, False), flags_of(True, 2), flags_of(6, True))
        mixed: list[int] = [True, 6, False]
        print([a & b for a in mixed for b in mixed])
        print(True & False, True | False, True ^ True, True & 3, 6 | True, True << 3, True >> 1)
        print(2 ** -1, 10 ** -3, (-2) ** -3, True ** 2, 2.5 ** 2, 1e308 ** 1)
        print(0 ** 0, 0.0 ** 0, (-8) ** 3, 2 ** 3 ** 2, -2 ** 2)
        flags = 0
        flags |= 1 << 4
        flags ^= 0b11
        flags &= ~2
        flags <<= 2
        flags >>= 1
        flags **= 2
        print(flags)
        b = True
        b &= False
        b |= True
        b ^= True
        print(b)
        xs = [1, 2, 3]
        xs[1] <<= 3
        xs[0] **= 2
        xs[2] |= 8
        print(xs)
        f = 1.5
        f **= 2
        print(f)
        z = 1 + 2j
        print(z ** 2, z ** -1, z ** 0, (0j) ** 0)
        def side(name: str, n: int) -> int:
            print(name)
            return n
        print(side('a', 3) << side('b', 2) | side('c', 1))
        print([1 << i for i in range(5)])
        big = 2 ** 64
        print(big >> 60, big & (big - 1))
    "});
}

#[test]
fn operator_errors() {
    for source in [
        "1 << n",
        "1 >> n",
        "0 << n",
        "z ** -1",
        "0.0 ** -1",
        "0j ** -1",
        "f ** 2",
        "1 << 2 ** 70",
    ] {
        differential::compare_error(&formatdoc! {"
            n = -1
            z = 0
            f = 1e200
            big = 2 ** 70
            print(0 << big, 5 >> big, -5 >> big)
            print({source})
        "});
    }
}

#[test]
fn rejects_unproven_operators() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def f(x: int, n: int) -> None:
            print(x ** n)
        print(2.0 ** 0.5)
        print(~True)
        print([1] @ [2])
        f(1, 2)
        def g(y: float) -> None:
            print(~y)
        g(1)
    "}), @"
    input.py:2:11: error[dynamic-type] `x ** n` has type Any
    input.py:3:7: error[dynamic-type] `2.0 ** 0.5` has type Any
    input.py:4:7: warning[deprecated] The function `__invert__` is deprecated: Will throw an error in Python 3.16. Use `not` for logical negation of bools instead.
    input.py:4:7: error[unsupported-operation] `~` on `Literal[True]` is not supported
    input.py:5:7: error[unsupported-operator] Operator `@` is not supported between two objects of type `list[int]`
    input.py:5:7: error[unsupported-syntax] `@` operator is not supported
    input.py:8:11: error[unsupported-operator] Unary operator `~` is not supported for object of type `float`
    ");
}

#[test]
fn binary_operators_call_the_methods_of_objects() {
    differential::compare(include_str!("../fixtures/arithmetic_methods.py"));
}

#[test]
fn binary_operators_raise_when_no_method_handles_them() {
    differential::compare_error(include_str!("../fixtures/arithmetic_errors.py"));
}

#[test]
fn binary_methods_raise_their_exceptions() {
    differential::compare_error(include_str!("../fixtures/arithmetic_raises.py"));
}

#[test]
fn in_place_operators_call_the_methods_of_objects() {
    differential::compare(include_str!("../fixtures/arithmetic_inplace.py"));
}

#[test]
fn in_place_operators_raise_when_no_method_handles_them() {
    differential::compare_error(include_str!("../fixtures/arithmetic_inplace_errors.py"));
}

#[test]
fn in_place_methods_raise_their_exceptions() {
    differential::compare_error(include_str!("../fixtures/arithmetic_inplace_raises.py"));
}

#[test]
fn unary_operators_call_the_methods_of_objects() {
    differential::compare(include_str!("../fixtures/arithmetic_unary.py"));
}

#[test]
fn ordering_methods_call_the_methods_of_objects() {
    differential::compare(include_str!("../fixtures/ordering_methods.py"));
}

#[test]
fn ordering_methods_raise_when_no_method_handles_them() {
    differential::compare_error(include_str!("../fixtures/ordering_errors.py"));
}

#[test]
fn ordering_methods_raise_their_exceptions() {
    differential::compare_error(include_str!("../fixtures/ordering_raises.py"));
}

#[test]
fn ordering_methods_order_containers_of_objects() {
    differential::compare(include_str!("../fixtures/ordering_containers.py"));
}

#[test]
fn ordering_methods_compare_containers_of_objects_as_python_does() {
    differential::compare(include_str!("../fixtures/ordering_container_calls.py"));
}

#[test]
fn ordering_methods_order_objects_whose_class_the_type_does_not_name() {
    differential::compare(include_str!("../fixtures/ordering_erased.py"));
}

#[test]
fn methods_that_do_not_defer_give_none_and_union_results() {
    differential::compare(include_str!("../fixtures/arithmetic_deferral.py"));
}

// The right operand has the first method to run, which its type does not tell.
#[test]
fn rejects_operands_whose_type_hides_a_method() {
    insta::assert_snapshot!(differential::rejected(include_str!(
        "../fixtures/operands_that_hide_methods.py"
    )), @"
    input.py:25:13: error[unsupported-union] `right` has union type Base | int where it needs one type
    input.py:30:13: error[unsupported-union] `right` has union type object where it needs one type
    input.py:35:16: error[unsupported-syntax] an operator on a value that can be a `Derived` object with a method for it is not supported
    input.py:36:11: error[unsupported-syntax] an operator on a value that can be a `Derived` object with a method for it is not supported
    input.py:37:5: error[unsupported-syntax] an operator on a value that can be a `Derived` object with a method for it is not supported
    ");
}

#[test]
fn rejects_operands_that_can_have_the_same_hidden_class() {
    insta::assert_snapshot!(differential::rejected(include_str!(
        "../fixtures/operand_of_the_same_hidden_class.py"
    )), @"input.py:15:15: error[unsupported-syntax] an operator on a value that can be a `Reflected` object with a method for it is not supported");
}

#[test]
fn rejects_iterators_whose_type_hides_a_method() {
    insta::assert_snapshot!(differential::rejected(include_str!(
        "../fixtures/iterators_that_hide_methods.py"
    )), @"
    input.py:47:11: error[unsupported-syntax] an operator on a value that can be a `Steps` object with a method for it is not supported
    input.py:48:11: error[unsupported-syntax] an operator on a value that can be a `Steps` object with a method for it is not supported
    input.py:52:5: error[unsupported-union] `items` has union type Iterator[int] | int where it needs one type
    input.py:57:11: error[unsupported-syntax] an operator on a value that can be a `Sending` object with a method for it is not supported
    ");
}

#[test]
fn rejects_managers_from_operands_that_hide_a_method() {
    insta::assert_snapshot!(differential::rejected(include_str!(
        "../fixtures/managers_that_hide_methods.py"
    )), @"
    input.py:29:10: error[unsupported-union] `left` has union type AsyncIterator[int] where it needs one type
    input.py:34:10: error[unsupported-union] `left` has union type Left | int where it needs one type
    ");
}

#[test]
fn rejects_exceptions_whose_type_hides_a_method() {
    insta::assert_snapshot!(differential::rejected(include_str!(
        "../fixtures/exceptions_that_hide_methods.py"
    )), @"
    input.py:21:11: error[unsupported-syntax] an operator on a value that can be a `Failure` object with a method for it is not supported
    input.py:25:11: error[unsupported-syntax] an operator on a value that can be a `Failure` object with a method for it is not supported
    input.py:29:11: error[unsupported-syntax] an operator on a value that can be a `Failure` object with a method for it is not supported
    ");
}

// Every class that an operand can have leads to the same methods.
#[test]
fn operands_whose_hidden_class_does_not_matter() {
    differential::compare(include_str!("../fixtures/operands_of_unrelated_classes.py"));
}

#[test]
fn rejects_built_in_values_that_update_themselves() {
    insta::assert_snapshot!(differential::rejected(include_str!(
        "../fixtures/built_in_values_that_update_themselves.py"
    )), @"
    input.py:77:5: error[unsupported-union] `value` has union type int | list[int] where it needs one type
    input.py:82:5: error[unsupported-union] `value` has union type int | list[int] where it needs one type
    input.py:87:5: error[unsupported-union] `value` has union type int | str where it needs one type
    input.py:92:5: error[unsupported-union] `value` has union type Base | int where it needs one type
    input.py:97:5: error[unsupported-union] `value` has union type int | list[int] where it needs one type
    input.py:102:5: error[unsupported-union] `value` has union type int | str where it needs one type
    input.py:107:5: error[unsupported-union] `value` has union type int | list[int] where it needs one type
    input.py:113:5: error[unsupported-union] `value` has union type str | list[int] where it needs one type
    ");
}

#[test]
fn operators_on_every_pair_of_method_outcomes() {
    differential::compare(Program::fixture("exhaustive", "operators.py"));
}

#[test]
fn lists_try_a_reflected_method_before_they_extend() {
    differential::compare(include_str!("../fixtures/list_reflected_add.py"));
}

#[test]
fn rejects_lists_updated_by_a_reflected_method_that_does_not_fit() {
    insta::assert_snapshot!(differential::rejected(include_str!(
        "../fixtures/list_reflected_add_rejected.py"
    )), @"
    input.py:37:5: error[unsupported-syntax] a `+=` between a list and an iterable that can be a `Bag` object with a `__radd__` is not supported
    input.py:42:5: error[unsupported-syntax] a `+=` between a list and an iterable that can be a `Bag` object with a `__radd__` is not supported
    input.py:47:5: error[unsupported-syntax] a `+=` between a list and an iterable that can be a `Bag` object with a `__radd__` is not supported
    input.py:52:5: error[unsupported-syntax] a `+=` that can call `Text.__radd__` and get a type that the expression does not have is not supported
    input.py:57:5: error[unsupported-syntax] a `+=` that can call `Other.__radd__` with a type that it does not accept is not supported
    input.py:62:5: error[unsupported-syntax] a `*=` that can call `Times.__rmul__` and get a type that the expression does not have is not supported
    ");
}

#[test]
fn operators_accept_self_from_any_caller() {
    differential::compare(include_str!("../fixtures/arithmetic_self.py"));
}

#[test]
fn abs_as_a_function_value_that_can_receive_any_object() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        class A:
            def __abs__(self) -> int:
                return 1


        def call(function: Callable[[int | A], int], value: int | A) -> int:
            return function(value)


        print(call(abs, A()))
        stored: Callable[[A], int] = abs
        print(stored(A()), sorted([A()], key=abs))
    "}), @"
    input.py:13:12: error[unsupported-operation] a builtin as a function value that can receive an object with a `__abs__` is not supported
    input.py:14:30: error[unsupported-operation] a builtin as a function value that can receive an object with a `__abs__` is not supported
    input.py:15:20: error[unsupported-operation] ordering by the keys that `abs` returns with `sorted` is not supported
    ");
}
