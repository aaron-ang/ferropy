use indoc::indoc;

use crate::{differential, support::Program};

#[test]
fn truth_and_length_of_objects_call_their_methods() {
    differential::compare(include_str!("../fixtures/protocols_truth.py"));
}

#[test]
fn truth_and_length_raise_what_their_methods_raise() {
    differential::compare_error(include_str!("../fixtures/protocols_truth_raises.py"));
}

#[test]
fn ranges_and_views_have_a_length_and_a_truth() {
    differential::compare(include_str!("../fixtures/protocols_range_and_views.py"));
}

#[test]
fn unions_with_objects_have_a_length_and_a_membership_test() {
    differential::compare(include_str!("../fixtures/protocols_unions.py"));
}

#[test]
fn rejects_searches_and_lengths_that_values_do_not_support() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable
        from typing import TypeVar

        T = TypeVar('T', bound='list[int] | set[int]')


        class Plain:
            pass


        class Narrow:
            def __contains__(self, item: str) -> bool:
                return True


        class Calls:
            def __contains__(self, item: Callable[[int], int]) -> bool:
                return item(1) == 1


        def double(n: int) -> int:
            return n * 2


        def plain(value: list[int] | Plain) -> bool:
            return 1 in value  # type: ignore


        def narrow(value: list[int] | Narrow) -> bool:
            return 1 in value  # type: ignore


        def calls(value: list[Callable[[int], int]] | Calls) -> bool:
            return double in value or double in Calls()


        def variable(value: T) -> bool:
            return 1 in value


        def neither(value: int, function: Callable[[], int]) -> None:
            print(1 in value, len(function))  # type: ignore


        print(plain([1]), narrow([1]), calls([]), variable([1]))
        neither(1, lambda: 1)
    "}), @"
    input.py:26:12: error[unsupported-syntax] `in` on an object of `Plain`, which has no `__contains__` or `__iter__` is not supported
    input.py:30:12: error[unsupported-syntax] `in` that can call `Narrow.__contains__` with a type that it does not accept is not supported
    input.py:34:12: error[unsupported-operation] `in` that passes a function to `Calls.__contains__` is not supported
    input.py:34:31: error[unsupported-operation] `in` that passes a function to `Calls.__contains__` is not supported
    input.py:38:17: error[unsupported-union] `value` has type variable type T@variable where it needs one type
    input.py:42:11: error[unsupported-operation] `in` on a value that is not a container is not supported
    input.py:42:27: error[unsupported-operation] `len` of a value that has no length is not supported
    ");
}

#[test]
fn temporaries_of_a_class_with_subclasses_call_their_methods() {
    differential::compare(include_str!("../fixtures/protocols_temporaries.py"));
}

#[test]
fn iteration_over_objects_calls_their_methods() {
    differential::compare(include_str!("../fixtures/iteration_methods.py"));
}

#[test]
fn starred_arguments_take_the_items_of_objects() {
    differential::compare(include_str!("../fixtures/iteration_argument_types.py"));
}

#[test]
fn starred_arguments_iterate_objects_when_python_does() {
    differential::compare(include_str!("../fixtures/iteration_argument_order.py"));
}

#[test]
fn iteration_errors_leave_the_iterator_as_its_methods_left_it() {
    differential::compare(include_str!("../fixtures/iteration_errors.py"));
}

#[test]
fn calls_of_objects_call_their_methods() {
    differential::compare_since("3.12", include_str!("../fixtures/call_methods.py"));
}

#[test]
fn objects_of_other_modules_are_called() {
    differential::compare(Program::fixture("call_modules", "input.py"));
}

#[test]
fn an_error_from_call_propagates_out_of_the_call() {
    differential::compare_error(indoc! {"
        class Failing:
            def __call__(self, n: int) -> int:
                raise ValueError('bad', n)


        print(Failing()(1))
    "});
}

#[test]
fn an_error_from_iter_propagates_out_of_the_loop() {
    differential::compare_error(indoc! {"
        class Broken:
            def __iter__(self) -> 'Broken':
                raise KeyError('no iterator')

            def __next__(self) -> int:
                return 0


        for value in Broken():
            print(value)
    "});
}

#[test]
fn rejects_iteration_over_objects_without_iter() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Indexed:
            def __getitem__(self, index: str) -> int:
                return 0


        class Listy:
            def __iter__(self) -> list[int]:
                return [1, 2]


        class Plain:
            pass


        def main() -> None:
            for item in Indexed():
                print(item)
            a, b = Indexed()
            print(a, b)
            print(3 in Plain())
            for value in Listy():
                print(value)


        main()
    "}), @"
    input.py:7:27: error[unsupported-syntax] `__iter__` that returns a type other than an iterator is not supported
    input.py:16:17: error[not-iterable] Object of type `Indexed` is not iterable
    input.py:16:17: error[unsupported-syntax] iterating over an object is not supported
    input.py:18:12: error[not-iterable] Object of type `Indexed` is not iterable
    input.py:18:12: error[unsupported-syntax] iterating over an object is not supported
    input.py:18:12: error[unsupported-syntax] unpacking an object is not supported
    input.py:20:11: error[unsupported-operator] Operator `in` is not supported between objects of type `Literal[3]` and `Plain`
    input.py:20:11: error[unsupported-syntax] `in` on an object of `Plain`, which has no `__contains__` or `__iter__` is not supported
    input.py:21:18: error[not-iterable] Object of type `Listy` is not iterable
    ");
}

#[test]
fn rejects_other_uses_of_the_call_method() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Fact:
            def __call__(self, n: int) -> int:
                return n


        class Deco:
            @staticmethod
            def __call__(n: int) -> int:
                return n


        f = Fact()
        print(f.__call__(1))
        print(callable(f))
        print(Deco()(3))
    "}), @"
    input.py:8:9: error[unsupported-syntax] decorator on `__call__` is not supported
    input.py:13:7: error[unsupported-syntax] attribute `__call__` is not supported yet
    ");
}

#[test]
fn with_statements_over_objects_call_their_methods() {
    differential::compare(include_str!("../fixtures/with_statements.py"));
}

#[test]
fn with_statements_call_inherited_and_replaced_exit_methods() {
    differential::compare(include_str!("../fixtures/with_protocols.py"));
}

#[test]
fn an_exception_leaving_a_with_statement_propagates() {
    differential::compare_error(include_str!("../fixtures/with_errors.py"));
}

#[test]
fn rejects_with_statements_outside_the_supported_protocol() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class Counts:
            def __enter__(self) -> None:
                pass

            def __exit__(self, kind: int, error: object, trace: object) -> int:
                return 0


        class Short:
            def __enter__(self) -> None:
                pass

            def __exit__(self, kind: object) -> None:
                pass


        class Mixed:
            def __enter__(self) -> None:
                pass

            def __exit__(self, kind: type[BaseException] | None, *args: object) -> None:
                pass


        class Values:
            def __enter__(self) -> None:
                pass

            def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: object) -> None:
                cause = kind or None
                print(trace, kind is None)
                kind = None


        class Suppresses(Values):
            def __exit__(self, kind: type[BaseException] | None, error: BaseException | None, trace: object) -> bool:
                return True


        def use(values: Values) -> None:
            with open('f'):
                pass
            values.__exit__(None, None, None)


        use(Suppresses())
    "}), @"
    input.py:5:30: error[unsupported-syntax] `__exit__` parameter whose annotation is not `type[BaseException] | None`, `TracebackType | None`, `BaseException | None`, `Exception | None` or `object` is not supported
    input.py:5:68: error[unsupported-syntax] `__exit__` that does not return `bool` or `None` is not supported
    input.py:13:9: error[unsupported-syntax] `__exit__` with parameters other than the 4 that Python passes by position is not supported
    input.py:21:9: error[unsupported-syntax] `__exit__` with parameters other than the 4 that Python passes by position is not supported
    input.py:30:17: error[unsupported-syntax] reading `kind`, a parameter of `__exit__` that has no type of its own, other than to test it or pass it to `super().__exit__` is not supported
    input.py:31:15: error[unsupported-syntax] reading `trace`, a parameter of `__exit__` that has no type of its own, other than to test it or pass it to `super().__exit__` is not supported
    input.py:32:9: error[unsupported-syntax] reading `kind`, a parameter of `__exit__` that has no type of its own, other than to test it or pass it to `super().__exit__` is not supported
    input.py:36:9: error[incompatible-method-override] Invalid override of method `__exit__`: Definition is incompatible with `Values.__exit__`
    input.py:41:10: error[unsupported-syntax] a `with` statement over a value that is not an object of the program's classes is not supported
    input.py:43:5: error[unsupported-syntax] attribute `__exit__` is not supported yet
    ");
}

#[test]
fn rejects_names_and_types_that_a_suppressed_exception_leaves() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Fails:
            def __str__(self) -> str:
                raise ValueError("fails")


        class Suppresses:
            def __enter__(self) -> None:
                pass

            def __exit__(self, *args: object) -> bool:
                return True


        def unbound() -> int:
            with Suppresses():
                size = len("abc")
            return size


        def retyped(fails: Fails) -> str:
            value: int | str = "before"
            with Suppresses():
                value = 5
                text = f"{fails}"
                value = "after"
            return value + "!"


        class Named:
            def __init__(self, first: int, name: str, last: str) -> None:
                self.name = name

            def __enter__(self) -> None:
                pass

            def __exit__(self, *args: object) -> None:
                pass


        def entered(fails: Fails) -> str:
            value: int | str = "before"
            with Suppresses(), Named((value := 5), f"{fails}", (value := "after")):
                print("body")
            return value + "!"


        print(unbound(), retyped(Fails()), entered(Fails()))
    "#}), @"
    input.py:17:12: error[possibly-unbound] reading `size` before every path assigns it is not supported
    input.py:26:12: error[unsupported-syntax] reading `value` where a `with` statement that ends early can leave another type is not supported yet
    input.py:44:12: error[unsupported-syntax] reading `value` where a `with` statement that ends early can leave another type is not supported yet
    ");
}

#[test]
fn with_statements_bind_what_the_manager_enters_with() {
    differential::compare(include_str!("../fixtures/with_binding.py"));
}

#[test]
fn with_statements_nest_inside_generators_and_try_clauses() {
    differential::compare(include_str!("../fixtures/with_nesting.py"));
}

#[test]
fn with_statements_accept_the_usual_exit_parameter_annotations() {
    differential::compare(include_str!("../fixtures/with_annotations.py"));
}

#[test]
fn with_statements_leave_the_names_and_types_that_python_does() {
    differential::compare(include_str!("../fixtures/with_flow.py"));
}

#[test]
fn with_statements_release_the_entered_value_and_the_manager() {
    differential::compare(include_str!("../fixtures/with_releases.py"));
}

// The runtime holds a copy of each of these methods for the subclass, though no
// code calls it.
#[test]
fn a_subclass_that_no_code_uses_inherits_the_methods_that_the_runtime_calls() {
    differential::compare(indoc! {r#"
        from collections.abc import Generator


        class Waiting:
            def __await__(self) -> Generator[None, None, int]:
                yield
                return 1


        class Stream:
            def __aiter__(self) -> "Stream":
                return self

            async def __anext__(self) -> int:
                raise StopAsyncIteration


        class Items:
            def __getitem__(self, key: object) -> object:
                return key


        class UnusedWaiting(Waiting):
            pass


        class UnusedStream(Stream):
            pass


        class UnusedItems(Items):
            pass


        print(Items()["a"])
    "#});
}

#[test]
fn classes_with_only_getitem_iterate_as_sequences() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator


        class Seq:
            def __init__(self, items: list[int]) -> None:
                self.items = items

            def __getitem__(self, index: int) -> int:
                return self.items[index]


        class SubSeq(Seq):
            pass


        class Iter:
            def __iter__(self) -> Iterator[int]:
                yield 100
                yield 200


        seq = Seq([10, 20, 30])
        sub = SubSeq([4, 5])

        for x in seq:
            print(x)

        it = iter(seq)
        print(next(it), next(it), next(it), next(it, -1), next(it, -2))

        print(list(iter(seq)), tuple(iter(seq)), [*seq], [*sub])
        print([x + 1 for x in seq])
        print(20 in seq, 99 in seq, 99 not in seq)

        a, b, c = seq
        first, *rest = seq
        print(a, b, c, first, rest)

        print(any(iter(Seq([0, 1]))), all(iter(Seq([1, 2]))), sum(iter(seq)))
        print(sorted(iter(Seq([3, 1, 2]))), min(iter(seq)), max(iter(seq)))
        print(list(enumerate(iter(seq))), list(zip(iter(seq), iter(sub))))
        def big(x: int) -> bool:
            return x > 15


        print(list(map(lambda x: x * 2, iter(seq))), list(filter(big, iter(seq))))


        def walk(s: Seq) -> Iterator[int]:
            yield from s


        print(list(walk(seq)))


        def consume_union(x: Iter | Seq) -> list[int]:
            return [v for v in x]


        def consume_mixed(x: Seq | list[int]) -> list[int]:
            return [*x]


        print(consume_union(Iter()), consume_union(seq))
        print(consume_mixed(seq), consume_mixed([7, 8]))
    "#});
}

#[test]
fn getitem_iterator_handles_errors_exhaustion_and_reentrancy() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator


        class Flaky:
            def __init__(self) -> None:
                self.failed = False
                self.after_stop = False

            def __getitem__(self, index: int) -> int:
                if index == 1 and not self.failed:
                    self.failed = True
                    raise ValueError("transient")
                if index >= 2 and not self.after_stop:
                    raise IndexError("done")
                return index * 10


        flaky = Flaky()
        it = iter(flaky)
        print(next(it))
        try:
            print(next(it))
        except ValueError as err:
            print("caught", err)
        # Non-IndexError leaves the index at 1.
        print(next(it))
        # IndexError permanently exhausts the iterator.
        print(next(it, -1))
        flaky.after_stop = True
        print(next(it, -2))


        class Reentrant:
            def __init__(self) -> None:
                self.it: Iterator[int] | None = None
                self.depth = 0

            def __getitem__(self, index: int) -> int:
                if index == 0 and self.depth == 0:
                    self.depth += 1
                    it = self.it
                    assert it is not None
                    inner = next(it)
                    return inner + 100
                if index >= 1:
                    raise IndexError
                return index + 1


        r = Reentrant()
        rit = iter(r)
        r.it = rit
        print(list(rit))
    "#});
}
