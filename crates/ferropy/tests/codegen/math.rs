//! The `math` module, which the runtime provides natively: its functions over
//! edge values, the order of conversions and errors, function values and
//! imports, and the rejections of the names it lacks.

use indoc::indoc;

use crate::differential;
use crate::support::{Program, SNAPSHOT_RELEASE};

#[test]
fn exact_functions_over_edge_values_match_cpython() {
    differential::compare(Program::fixture("exhaustive", "math_exact.py"));
}

#[test]
fn transcendental_functions_match_cpython_within_the_tolerance() {
    differential::compare_close(Program::fixture("exhaustive", "math_close.py"));
}

#[test]
fn conversions_run_in_argument_order_and_then_parameter_order() {
    differential::compare(indoc! {r#"
        import math


        class Float:
            def __init__(self, value: float) -> None:
                self.value: float = value

            def __float__(self) -> float:
                print("float", self.value)
                return self.value


        class Index:
            def __index__(self) -> int:
                print("index")
                return 3


        print(math.isclose(Float(1.0), Float(1.0), abs_tol=Float(0.5)))
        print(math.factorial(Index()), math.comb(Index(), 1))
        print(math.ldexp(Float(2.0).value, 3), math.gcd(Index(), 9))
    "#});
}

#[test]
fn errors_keep_the_type_that_cpython_raises_at_the_same_point() {
    differential::compare(indoc! {r#"
        import math


        class Raising:
            def __float__(self) -> float:
                raise ValueError("float")


        class Floats:
            def __float__(self) -> float:
                print("float")
                return -1.0


        try:
            print(math.log(Raising(), Floats()))
        except ValueError as error:
            print("ValueError", error)
        try:
            print(math.log(-1.0, Floats()))
        except ValueError:
            print("domain")
        try:
            print(math.sqrt(-1.0))
        except ValueError:
            print("domain")
        try:
            print(math.factorial(-1))
        except ValueError:
            print("negative")
        try:
            print(math.floor(Raising()))
        except ValueError:
            print("raised by the object")
    "#});
}

#[test]
fn log_never_converts_the_base_when_the_argument_is_invalid() {
    differential::compare(indoc! {r#"
        import math


        class Base:
            def __float__(self) -> float:
                print("base converted")
                return 2.0


        try:
            math.log(-1.0, Base())
        except ValueError:
            print("domain")
        print(math.log(8.0, 2), math.log2(8), math.log10(1000))
    "#});
}

#[test]
fn function_values_compare_and_hash_as_their_functions() {
    differential::compare(indoc! {r"
        import math
        from math import fabs

        print(list(map(math.sqrt, [1.0, 4.0, 9.0])))
        print(sorted([-3.0, 2.0, -1.0], key=math.fabs))
        print(list(filter(math.isnan, [1.0, math.nan])))
        root = math.sqrt
        print(root(16.0), root == math.sqrt, fabs(-2.0))
        print(math.pow == math.pow, math.gcd == math.gcd)
    "});
}

#[test]
fn starred_and_keyword_mapping_calls_pass_their_arguments() {
    differential::compare(indoc! {r#"
        import math

        point: list[float] = [3.0, 4.0]
        numbers: list[int] = [12, 18]
        options: dict[str, float] = {"a": 1.0, "b": 1.0, "rel_tol": 0.1}
        print(math.hypot(*point), math.gcd(*numbers))
        print(math.isclose(**options), math.isclose(1.0, 1.0, **{"abs_tol": 0.0}))
    "#});
}

#[test]
fn prod_multiplies_numbers_sequences_and_starts() {
    differential::compare(indoc! {r#"
        import math

        print(math.prod([1.5, 2.0]), math.prod(range(1, 5)), math.prod([2, 3], start=10))
        print(math.prod([True, True, False]), math.prod([1], start=3))
        print(math.prod(["ab"], start=2), math.prod([1.5, 2], start=1))
        print(math.prod({1: 2.0, 3: 4.0}.values()), math.prod(x * 2 for x in [1, 2]))
    "#});
}

#[test]
fn iterable_arguments_are_generators_ranges_and_dict_views() {
    differential::compare(indoc! {r"
        import math

        values: list[float] = [1.0, 4.0]
        print(math.fsum(x for x in values), math.fsum(range(3)))
        print(math.dist(values, [0.0, 0.0]), math.fsum({1.0: 2.0}.keys()))
        print(math.nan in [math.nan], math.nan == math.nan)
    "});
}

#[test]
fn floor_and_ceil_use_the_object_hooks_and_keep_their_results() {
    differential::compare(indoc! {r#"
        import math


        class Floored:
            def __floor__(self) -> str:
                return "floored"


        class Measured:
            def __float__(self) -> float:
                return 2.5


        print(math.floor(Floored()), math.floor(Measured()), math.ceil(Measured()))
        print(math.trunc(-2.7), math.floor(2.5), math.ceil(2.1))
    "#});
}

#[test]
fn function_values_keep_optional_variadic_and_rounding_parameters() {
    differential::compare(indoc! {r"
        import math


        class Measured:
            def __float__(self) -> float:
                return 2.5


        log = math.log
        hyp = math.hypot
        fl = math.floor
        isc = math.isclose
        pr = math.prod
        perm = math.perm
        nums: list[float] = [3.0, 4.0]
        print(log(8.0, 2.0), log(8.0), hyp(3.0, 4.0), hyp(), hyp(*nums))
        print(fl(2.5), fl(Measured()), fl(7), isc(1.0, 1.0), isc(1.0, 1.0 + 1e-10, rel_tol=1e-9))
        print(pr([2, 3]), pr([1.5], start=2.0), perm(5), perm(5, 2), perm(5, None))
    "});
}

#[test]
fn prod_as_a_function_value_is_rejected_in_a_program_that_multiplies_objects() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import math


        class Scale:
            def __rmul__(self, other: int) -> int:
                return other


        apply = math.prod
        print(apply([1, 2]))
    "}), @"input.py:9:9: error[unsupported-operation] `math.prod` as a function value in a program that defines `__mul__` or `__rmul__` is not supported");
}

#[test]
fn prod_repeats_a_sequence_as_often_as_an_object_counts() {
    differential::compare(indoc! {r#"
        import math
        from collections.abc import Callable


        class Count:
            def __init__(self, value: int) -> None:
                self.value = value

            def __index__(self) -> int:
                print("index", self.value)
                if self.value < 0:
                    raise ValueError("negative")
                return self.value


        def apply(function: Callable[..., object], items: list[object], start: object) -> None:
            try:
                print(function(items, start=start))
            except TypeError:
                print("TypeError")
            except ValueError:
                print("ValueError")


        apply(math.prod, [Count(2)], "ab")
        apply(math.prod, [[1]], Count(3))
        apply(math.prod, [Count(-1), Count(2)], (1,))
        apply(math.prod, [Count(2)], 1)
        apply(math.prod, ["ab"], "ab")
        apply(math.prod, [1.0], "ab")
    "#});
}

#[test]
fn sumprod_as_a_function_value_is_rejected_in_a_program_that_multiplies_objects() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import math
        from collections.abc import Callable


        class Scale:
            def __mul__(self, other: int) -> int:
                return 7


        def apply(function: Callable[..., object]) -> object:
            return function([Scale()], [2])


        print(apply(math.sumprod))
    "}), @"input.py:14:13: error[unsupported-operation] `math.sumprod` as a function value in a program that defines `__mul__` or `__rmul__` is not supported");
}

#[test]
fn every_import_form_reads_the_same_functions() {
    differential::compare(indoc! {r"
        import math as m
        from math import sqrt as root
        from math import pi

        print(m.sqrt(4.0), root(9.0), pi)
    "});
    differential::compare(Program::fixture("math_modules", "main.py"));
}

#[test]
fn a_program_that_uses_math_builds_with_the_strict_gate() {
    differential::native_prints(
        indoc! {r"
            import math

            print(math.sqrt(16.0), math.gcd(12, 18), math.floor(2.5))
        "},
        SNAPSHOT_RELEASE,
        "4.0 6 2\n",
    );
}

#[test]
fn release_dependent_functions_match_cpython_over_edge_values() {
    differential::compare_since(
        "3.12",
        indoc! {r"
        import math

        floats = [0.0, -0.0, 1.0, -1.5, 0.1, 1e308, 5e-324, math.inf, -math.inf, math.nan]
        ints = [0, 1, -3, 2**53 + 1, 2**63, 10**400]
        for x in floats:
            for y in floats:
                for steps in [0, 1, 5, 2**63, 2**63 + 1, 2**64 - 2, 2**64, 2**70]:
                    print(x, y, steps, math.nextafter(x, y, steps=steps))
                print(math.sumprod([x, 0.1], [y, 3]), math.sumprod([x, 1], [1, y]))
        for n in ints:
            for m in ints:
                print(math.sumprod([n, 2], [m, 3]))
            try:
                print(math.sumprod([n, 0.5], [2, 1]))
            except OverflowError:
                print('OverflowError')
        print(math.sumprod([], []), math.sumprod([0.1] * 10, [1] * 10), math.sumprod([True], [2]))
        try:
            print(math.nextafter(1.0, 2.0, steps=-1))
        except ValueError:
            print('ValueError')
        try:
            print(math.sumprod([1], [1, 2]))
        except ValueError:
            print('ValueError')
    "},
    );
    differential::compare_since(
        "3.13",
        indoc! {r"
        import math

        floats = [0.0, -0.0, 1.0, -1.5, 0.1, 1e308, 5e-324, math.inf, -math.inf, math.nan]
        for x in floats:
            for y in floats:
                for z in floats:
                    try:
                        print(x, y, z, math.fma(x, y, z))
                    except ValueError:
                        print(x, y, z, 'ValueError')
                    except OverflowError:
                        print(x, y, z, 'OverflowError')
    "},
    );
    differential::compare_since(
        "3.15",
        indoc! {r"
        import math
        import math.integer
        from math import integer
        from math.integer import isqrt

        floats = [0.0, -0.0, 1.0, -1.5, 2.2250738585072014e-308, 5e-324, math.inf, -math.inf, math.nan]
        for x in floats:
            print(x, math.signbit(x), math.isnormal(x), math.issubnormal(x))
            for y in floats:
                # The sign of the result for two zeros is unspecified.
                if x != 0.0 or y != 0.0:
                    print(x, y, math.fmax(x, y), math.fmin(x, y))
        print(math.integer.gcd(4, 6), math.gcd == math.integer.gcd, integer.lcm(4, 6), isqrt(17))
        print(integer.comb(5, 2), integer.perm(5), integer.factorial(5))
    "},
    );
}

#[test]
fn nextafter_as_a_value_takes_the_keywords_of_the_release() {
    differential::compare(indoc! {r#"
        import math
        from collections.abc import Callable


        def run(function: Callable[..., float]) -> None:
            print(function(1.0, 2.0))
            try:
                print(function(1.0, 2.0, steps=2))
            except TypeError:
                print("TypeError")


        run(math.nextafter)
    "#});
}

#[test]
fn iterables_are_read_in_parameter_order_after_every_argument() {
    differential::compare(indoc! {r#"
        import math
        from collections.abc import Iterator


        class Numbers:
            def __init__(self, name: str) -> None:
                print("make", name)
                self.name = name
                self.left = 2

            def __iter__(self) -> Iterator[float]:
                print("iter", self.name)
                return self

            def __next__(self) -> float:
                print("next", self.name)
                if self.left == 0:
                    raise StopIteration
                self.left -= 1
                return self.left + 1.0


        def start() -> int:
            print("start")
            return 3


        print(math.dist(Numbers("p"), Numbers("q")))
        print(math.prod(Numbers("p"), start=start()))
        print(math.fsum(Numbers("p")))
    "#});
}

#[test]
fn function_values_read_each_iterable_before_they_check_the_next() {
    differential::compare_since(
        "3.12",
        indoc! {r"
        import math
        from collections.abc import Callable, Iterator


        class Fails:
            def __iter__(self) -> Iterator[float]:
                raise KeyError('iter')


        class Steps:
            def __iter__(self) -> Iterator[float]:
                print('iter')
                yield 1.0
                print('done')


        def attempt(function: Callable[..., object], *arguments: object) -> None:
            try:
                print(function(*arguments))
            except KeyError:
                print('KeyError')
            except TypeError:
                print('TypeError')


        functions: list[Callable[..., object]] = [math.dist, math.sumprod]
        for function in functions:
            attempt(function, Fails(), 1)
            attempt(function, 1, Fails())
            attempt(function, Steps(), 1)
            attempt(function, Steps(), Steps())
        attempt(math.fsum, 1)
        attempt(math.prod, b'ab', 2)
    "},
    );
}

#[test]
fn prod_multiplies_objects_with_their_methods() {
    differential::compare(indoc! {r#"
        import math


        class Scale:
            def __init__(self, by: int) -> None:
                self.by = by

            def __mul__(self, other: "Scale") -> "Scale":
                print("mul", self.by, other.by)
                return Scale(self.by * other.by)

            def __rmul__(self, other: int) -> "Scale":
                print("rmul", other, self.by)
                return Scale(self.by * other)


        def scales() -> list[Scale]:
            return [Scale(2), Scale(3), Scale(5)]


        total = math.prod(scales())
        if isinstance(total, Scale):
            print(total.by)
        print(math.prod(scales(), start=Scale(7)).by)
        empty: list[Scale] = []
        print(math.prod(empty), math.prod([1, 2, 3]) + 1, math.prod([1.5, 2]))
    "#});
}

#[test]
fn sum_and_prod_reject_items_that_mix_integers_and_objects() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import math


        class Scale:
            def __add__(self, other: 'Scale') -> 'Scale':
                return self

            def __radd__(self, other: int) -> 'Scale':
                return self

            def __mul__(self, other: 'Scale') -> 'Scale':
                return self

            def __rmul__(self, other: int) -> 'Scale':
                return self


        items: list[int | Scale] = [2, Scale()]
        print(sum(items) == 2, math.prod(items) == 2)
    "}), @"
        input.py:19:7: error[unsupported-operation] `sum` of `int | Scale` values is not supported
        input.py:19:24: error[unsupported-operation] `math.prod` of `int | Scale` values is not supported
    ");
}

#[test]
fn sum_and_prod_reject_objects_whose_operators_return_another_type() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import math


        class Base:
            def __add__(self, other: 'Base') -> 'Base':
                return Base()

            def __radd__(self, other: int) -> 'Base':
                return self


        class Derived(Base):
            pass


        class Counted:
            def __mul__(self, other: 'Counted') -> 'Counted':
                return self

            def __rmul__(self, other: int) -> int:
                return 7


        print(sum([Base()]) == 0, sum([Derived()]) == 0, math.prod([Counted()]) == 7)
    "}), @"
        input.py:24:27: error[unsupported-operation] `sum` of `Derived` objects whose operator can return another type is not supported
        input.py:24:50: error[unsupported-operation] `math.prod` of `Counted` objects whose operator can return another type is not supported
    ");
}

#[test]
fn rounding_an_object_has_the_type_of_its_method() {
    differential::compare(indoc! {r#"
        import math


        class Base:
            def __floor__(self) -> int:
                return 7

            def __ceil__(self) -> str:
                return "ceil"

            def __trunc__(self) -> list[int]:
                return [1, 2]


        class Derived(Base):
            def __floor__(self) -> int:
                return super().__floor__() + 1


        def floor(value: Base) -> int:
            return math.floor(value)


        print(math.floor(Base()) + 1, math.ceil(Base()).upper(), len(math.trunc(Base())))
        print(floor(Base()), floor(Derived()))
    "#});
}

#[test]
fn functions_that_take_each_kind_of_parameter_are_values() {
    differential::compare(indoc! {r"
        import math

        ldexp = math.ldexp
        dist = math.dist
        print(ldexp(1.5, 4), ldexp(True, False), dist([1], (4,)))
        print(list(map(math.gcd, [4, 9], [6, 6])), list(map(math.pow, [1, 2], [3, 4])))
        print(sorted([2.5, -1.5, 0.5], key=math.floor), max([1.0, 2.0], key=math.exp))
    "});
}

#[test]
fn rejects_names_that_the_runtime_lacks() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import math

        print(math.getsizeof(1))
    "}), @"
        input.py:3:7: error[missing-attribute] Module `math` has no member `getsizeof`
        input.py:3:7: error[unsupported-syntax] `math.getsizeof` is not supported yet
        input.py:3:7: error[dynamic-type] `math.getsizeof(1)` has type Unknown
    ");
}

#[test]
fn classes_methods_and_containers_hold_functions() {
    differential::compare(include_str!("../fixtures/math_values.py"));
}

#[test]
fn rejects_narrowed_attributes_and_functions_read_through_objects() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import math
        from collections.abc import Callable


        class Box:
            root = math.sqrt

            def __init__(self) -> None:
                self.value: float | None = None
                self.function: Callable[[float], float] = math.fabs


        box = Box()
        if box.value is not None:
            print(math.sqrt(box.value))
        print(box.root)
    "}), @"
        input.py:15:21: error[unsupported-operation] narrowing the attribute `value`, which other code can change, without first storing it in a local variable is not supported
        input.py:16:7: error[unsupported-syntax] reading `root`, which a class can set to a function, through an object is not supported yet
    ");
}
