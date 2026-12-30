//! Functions that rebind module-level names and names of the functions
//! around them.

use indoc::{formatdoc, indoc};

use crate::differential;

#[test]
fn functions_rebind_globals() {
    differential::compare(indoc! {"
        total = 0
        text = 'a'
        items: list[int] = []
        ratio = 1.5

        def add(n: int) -> int:
            global total
            total += n
            return total

        def grow(part: str) -> None:
            global text, items
            text += part
            text = text + '!'
            items = [*items, len(text)]

        def loop() -> None:
            global total, ratio
            for total in range(5):
                ratio *= 2
            print([(total := i) for i in range(3)], total)
            while (total := total + 1) < 6:
                pass

        def early() -> int:
            return total

        print(add(2), total, early())
        print(total + add(5), add(1) + total, total)
        grow('b')
        grow('cd')
        print(text, items)
        loop()
        print(total, ratio)
        for total in range(3):
            add(10)
            print(total)
        while total < 50:
            add(10)
        print(total)
    "});
}

#[test]
fn functions_bind_and_delete_globals() {
    differential::compare(indoc! {"
        def start() -> None:
            global state
            state = 3

        def stop() -> None:
            global state
            del state

        def show() -> None:
            print(state)

        state = 1
        print(state)
        stop()
        start()
        print(state)
        del state
        start()
        show()
    "});
    for source in [
        "stop()\nstop()",
        "stop()\nprint(state)",
        "stop()\ndel state",
    ] {
        differential::compare_error(&formatdoc! {"
            state = 1

            def stop() -> None:
                global state
                del state

            {source}
        "});
    }
}

#[test]
fn a_local_variable_narrows_a_global() {
    differential::compare(indoc! {"
        cache: list[int] | None = None
        count = 0

        def build() -> list[int]:
            print('build')
            return [1, 2]

        def load() -> list[int]:
            global cache
            found = cache
            if found is None:
                found = build()
                cache = found
            return found

        def clear() -> None:
            global cache, count
            cache = None
            count += 1

        def show() -> None:
            print(cache is None, cache)
            if cache is None:
                load()
            print(cache)

        load().append(3)
        print(load())
        clear()
        print(load(), count)
        clear()
        show()
    "});
}

#[test]
fn rejects_narrowing_a_rebound_name() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        cache: list[int] | None = None

        def load() -> list[int]:
            global cache
            if cache is None:
                cache = [1, 2]
            return cache

        print(load())
    "}), @"
    input.py:7:12: error[unsupported-syntax] narrowing `cache`, which a function can rebind, instead of a local variable is not supported
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        value: int | None = 1
        flag = False

        def clear() -> None:
            global value, flag
            value = None
            flag = True

        def read() -> int:
            if value is None:
                return 0
            clear()
            return value + 1

        def test() -> str:
            global flag
            flag = False
            clear()
            if flag:
                return 'changed'
            return 'kept'

        print(read(), test())
        if value is not None:
            print(value)
    "}), @"
    input.py:13:12: error[unsupported-syntax] narrowing `value`, which a function can rebind, instead of a local variable is not supported
    input.py:19:8: error[unsupported-syntax] narrowing `flag`, which a function can rebind, instead of a local variable is not supported
    input.py:25:11: error[unsupported-syntax] narrowing `value`, which a function can rebind, instead of a local variable is not supported
    ");
}

#[test]
fn rejects_literal_values_that_a_call_ends() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        n = 0
        pair: tuple[int, str] = (1, 'a')

        def step() -> None:
            global n
            n += 1

        def copied() -> None:
            global n
            n = 0
            step()
            index = n
            print(pair[index])

        copied()
    "}), @"
    input.py:12:13: error[unsupported-syntax] narrowing `n`, which a function can rebind, instead of a local variable is not supported
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        n = 0

        def step() -> None:
            global n
            n -= 1

        def tested() -> int:
            global n
            n = 0
            step()
            if n == 0:
                return 1

        def raised() -> None:
            global n
            n = 0
            step()
            print(10 ** n)

        print(tested())
        raised()
    "}), @"
    input.py:11:8: error[unsupported-syntax] narrowing `n`, which a function can rebind, instead of a local variable is not supported
    input.py:18:17: error[unsupported-syntax] narrowing `n`, which a function can rebind, instead of a local variable is not supported
    ");
}

#[test]
fn functions_rebind_names_of_functions_around_them() {
    differential::compare(indoc! {"
        def counter(start: int, label: str) -> list[int]:
            seen: list[int] = []
            last: str | None = None

            def step(n: int) -> int:
                nonlocal start, last
                start += n
                last = label

                def deeper() -> None:
                    nonlocal start, label
                    start *= 2
                    label += '.'

                deeper()
                return start

            for i in range(3):
                seen.append(step(i))
                seen.append(start)
            print(start + step(1), step(1) + start, label, last)
            return seen

        def fill() -> int:
            total = 0

            def add(n: int) -> int:
                nonlocal total
                total += n
                return total

            def twice(n: int) -> int:
                return add(n) + add(n)

            print([add(i) for i in range(4)], twice(1))
            total = 100
            add(1)
            print([(total := total + i) for i in range(3)])
            return total

        def both() -> None:
            name = 'outer'

            def inner() -> None:
                nonlocal name
                for name in ['a', 'b']:
                    pass
                values = (name for _ in range(2))
                name = 'c'
                for value in values:
                    print(value)

            inner()
            print(name)

        def widened() -> None:
            last: str | None = None
            total = 0.0
            found: list[int] | None = None
            count = 5

            def see(text: str, n: float) -> None:
                nonlocal last, total, found, count
                last = text
                total += n
                found = [len(text)]
                count = False

                def again() -> None:
                    see('again', 0.5)

                if n > 1:
                    again()

            see('a', 1.5)
            print(last, total, found, count)

        def unread() -> None:
            last: str | None = None

            def see(text: str) -> None:
                nonlocal last
                last = text

            see('a')

        widened()
        unread()
        print(counter(1, 'x'))
        print(counter(2, 'y'))
        print(fill())
        both()
    "});
}

#[test]
fn a_function_reads_a_name_before_it_is_bound() {
    differential::compare_error(indoc! {"
        def outer() -> None:
            def add() -> None:
                nonlocal total
                total += 1

            add()
            total = 1
            print(total)

        outer()
    "});
    differential::compare_error(indoc! {"
        def add() -> None:
            global total
            total += 1

        add()
        total = 1
    "});
}

#[test]
fn functions_rebind_globals_of_imported_modules() {
    differential::compare([
        (
            "input.py",
            indoc! {"
            import counter
            from counter import bump, count

            bump()
            print(count, counter.count)
            for _ in range(2):
                bump()
            print(count, counter.count)

            def later() -> int:
                bump()
                return counter.count

            print(later() + counter.count)
        "},
        ),
        (
            "counter.py",
            indoc! {"
                count = 0

                def bump() -> None:
                    global count
                    count += 1
            "},
        ),
    ]);
}

#[test]
fn rejects_rebinding_functions_and_deleting_outer_names() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def helper() -> int:
            return 1

        def change() -> None:
            global helper, cmath
            import cmath

        def outer() -> None:
            name = 1

            def inner() -> None:
                nonlocal name
                del name

            inner()
            print(name)

        change()
        outer()
    "}), @"
    input.py:5:20: warning[unresolved-global] Invalid global declaration of `cmath`: `cmath` has no declarations or bindings in the global scope
    input.py:5:20: error[unsupported-syntax] rebinding `cmath`, which a function, class or import binds, is not supported
    input.py:6:12: error[unsupported-syntax] importing `cmath` from outside the source root is not supported yet
    input.py:13:13: error[unsupported-syntax] deleting `name`, which an outer function binds, is not supported
    ");
}

#[test]
fn functions_rebind_outer_names_around_try() {
    differential::compare(indoc! {r#"
        total = 0
        last = "none"

        def add(n: int) -> int:
            global total, last
            try:
                total += 10 // n
                last = f"added {n}"
            except ZeroDivisionError:
                last = "zero"
                return -1
            finally:
                total += 1
            return total

        def scan(xs: list[int]) -> int:
            seen = 0

            def note(x: int) -> None:
                nonlocal seen
                try:
                    seen += 10 // x
                finally:
                    seen += 100

            for x in xs:
                try:
                    note(x)
                    if seen > 300:
                        break
                except ZeroDivisionError:
                    seen = -seen
                    continue
                finally:
                    print("seen", seen)
            else:
                seen += 1000
            return seen

        print(add(3), last)
        print(add(0), last, total)
        print(scan([1, 0, 5]), scan([1, 2, 5]), scan([]))
    "#});
}

#[test]
fn augmented_assignments_rebind_outer_names() {
    differential::compare(indoc! {"
        count = 0
        ratio = 1.5
        text = 'a'
        flag = False
        items = [1]
        found = {1}

        def change(n: int) -> None:
            global count, ratio, text, flag, items, found
            count += n
            count <<= 1
            ratio *= 2
            ratio /= n
            text += 'b'
            text *= 2
            flag |= n > 1
            items += [n]
            items *= 2
            found |= {n}

        def show() -> None:
            print(count, ratio, text, flag, items, sorted(found))

        def inner(n: int) -> None:
            total = n

            def add() -> None:
                nonlocal total
                total += 0.5

            add()
            print(isinstance(total, int))

        inner(3)
        change(2)
        show()
        change(1)
        show()
        print(count + 1, ratio / 2, len(text), not flag, len(items), len(found))
    "});
    differential::compare(indoc! {"
        count = 3
        ratio: float = 3
        names: list[int | str] = []
        sizes: list[float] = []
        found: frozenset[int] = frozenset({1, 2})

        def change(n: int, more: list[int], rest: tuple[int, ...]) -> None:
            global count, ratio, names, sizes, found
            count **= 2
            ratio **= 2
            names += [n]
            names += ['a']
            sizes += more
            sizes += rest
            found |= {n}
            found -= {1}

        def show() -> None:
            print(count, ratio, names, sizes, sorted(found))

        change(3, [4], (5, 6))
        show()
        change(2, [], (7,))
        show()
        print(count + 1, ratio / 2, len(names), len(sizes), len(found))
    "});
    insta::assert_snapshot!(differential::rejected(indoc! {"
        size = 1
        word = 2

        def halve(n: int) -> None:
            global size, word
            size = n
            size /= 2
            word = n
            word *= 'ab'

        def check(n: int) -> None:
            global size, word
            size = n
            word = n
            halve(n)
            if isinstance(size, int):
                print('int')
            print(word)

        check(3)
    "}), @"
    input.py:7:5: error[unsupported-syntax] narrowing `size`, which a function can rebind, instead of a local variable is not supported
    input.py:9:5: error[unsupported-syntax] narrowing `word`, which a function can rebind, instead of a local variable is not supported
    input.py:16:19: error[unsupported-syntax] narrowing `size`, which a function can rebind, instead of a local variable is not supported
    input.py:18:11: error[unsupported-syntax] narrowing `word`, which a function can rebind, instead of a local variable is not supported
    ");
}

#[test]
fn deleted_globals_that_hold_iterators() {
    differential::compare(indoc! {"
        from collections.abc import Iterable

        def drop() -> None:
            global numbers
            del numbers

        def forget() -> None:
            global items
            del items

        def give(xs: Iterable[int]) -> Iterable[int]:
            return xs

        numbers = (x for x in [1, 2])
        for number in numbers:
            print(number)
        drop()
        try:
            for number in numbers:
                print(number)
        except NameError as error:
            print(error)
        items: Iterable[int] = give([3, 4])
        for number in items:
            print(number)
        forget()
        try:
            forget()
        except NameError as error:
            print(error)
    "});
}

#[test]
fn rejects_rebinding_an_iterator_to_another_value() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def reset() -> None:
            global numbers
            numbers = None

        def outer() -> None:
            items = None
            def inner() -> None:
                nonlocal items
                items = (x for x in [1, 2])
            inner()

        numbers = (x for x in [1, 2])
        reset()
        outer()
    "}), @"
    input.py:9:9: error[unsupported-syntax] variable `items` that holds a generator and another value is not supported
    input.py:12:1: error[unsupported-syntax] variable `numbers` that holds a generator and another value is not supported
    ");
}

#[test]
fn a_nested_function_rebinds_a_variable_to_several_types() {
    differential::compare(indoc! {r#"
        def numbers() -> None:
            extra: int | None = None

            def change(k: int) -> None:
                nonlocal extra
                if k == 0:
                    extra = True
                elif k == 1:
                    extra = 5
                elif k == 2:
                    extra = None
                else:
                    extra = 10**30

            for k in range(4):
                change(k)
                now = extra
                if now is None:
                    print("none")
                else:
                    print(now + 1)


        numbers()
    "#});
}

#[test]
fn a_global_holds_text_that_looks_like_a_type() {
    differential::compare(indoc! {"
        marker = 'Self@x'

        def rename() -> None:
            global marker
            marker = 'b'

        rename()
        print(marker)
    "});
}
