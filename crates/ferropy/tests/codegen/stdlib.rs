//! The standard library names that the runtime provides: `input`, `sys.argv`,
//! `sys.exit` and `sys.maxsize`, and the rejections of the names it lacks.

use std::time::Duration;

use indoc::indoc;

use crate::support::{Invocation, Program, SNAPSHOT_RELEASE};
use crate::{differential, native, support};

// Standard input for the programs below, one line each.
fn stdin(stdin: &[u8]) -> Invocation<'_> {
    Invocation {
        stdin,
        ..Invocation::default()
    }
}

// Arguments for the programs below.
fn args<'a>(args: &'a [&'a str]) -> Invocation<'a> {
    Invocation {
        args,
        ..Invocation::default()
    }
}

#[test]
fn input_reads_a_line_with_and_without_a_prompt() {
    differential::compare_with(
        indoc! {r#"
            name = input("who? ")
            print(name)
            print(input() + "!")
            print(repr(input("")))
            print(repr(input(None)))
        "#},
        stdin(b"Ann\nbob\n\nx\n"),
    );
}

#[test]
fn input_prints_an_object_prompt_with_str_before_it_reads() {
    differential::compare_with(
        indoc! {r#"
            class Prompt:
                def __str__(self) -> str:
                    return "> "

            print("one")
            print(input(Prompt()))
            print("two")
        "#},
        stdin(b"answer\n"),
    );
}

#[test]
fn input_keeps_its_prompt_until_it_has_read_the_line() {
    differential::compare_with(
        indoc! {r#"
            class Prompt:
                def __str__(self) -> str:
                    return "> "

                def __del__(self) -> None:
                    print("del", input())

            print(input(Prompt()))
        "#},
        stdin(b"first\nsecond\n"),
    );
}

#[test]
fn input_flushes_standard_output_before_it_reads() {
    let source = indoc! {r#"
        print("before", end="")
        value = input("prompt ")
        print(value)
        print("after")
    "#};
    differential::compare_with(source, stdin(b"line\n"));

    // Send the line only once the prompt is on standard output, so a missing
    // flush fails instead of passing with the input already waiting.
    let dir = support::test_dir();
    let program = Program::from(source);
    let checked = differential::check(&dir, &program, SNAPSHOT_RELEASE);
    assert!(checked.status.success(), "{checked:?}");
    let rust = support::generated_rust(&dir, program.entry());
    let mut native = native::native(&dir, &rust, SNAPSHOT_RELEASE);
    let mut cpython = differential::cpython_command(SNAPSHOT_RELEASE, dir.join(program.entry()));
    for (name, command) in [("native", &mut native), ("CPython", &mut cpython)] {
        let output =
            support::write_once_ready(command, "beforeprompt ", b"line\n", Duration::from_secs(30))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(output.status.success(), "{name}: {output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            support::text_mode("beforeprompt line\nafter\n"),
            "{name}"
        );
    }
}

#[test]
fn unread_input_does_not_outlast_the_limit() {
    let mut command = support::cpython(SNAPSHOT_RELEASE);
    command.args([
        "-c",
        indoc! {"
            import sys, time
            print('ready', flush=True)
            print('waiting', file=sys.stderr, flush=True)
            time.sleep(60)
        "},
    ]);
    let input = vec![b'x'; 1 << 20];
    let output = support::write_once_ready(&mut command, "ready", &input, Duration::from_secs(10));
    // The error is the process's stderr alone only if the limit passed after
    // the process was ready.
    assert_eq!(output.unwrap_err().trim_end(), "waiting");
}

#[test]
fn input_ends_lines_as_the_platform_does() {
    differential::compare_with(
        indoc! {r"
            while True:
                try:
                    print(repr(input()))
                except EOFError:
                    break
        "},
        stdin(b"a\r\nb\rc\n\n\r\r\nd\r"),
    );
}

#[test]
fn input_returns_a_last_line_without_a_newline() {
    differential::compare_with(
        indoc! {r"
            print(repr(input()))
        "},
        stdin(b"last"),
    );
}

#[test]
fn input_reads_non_ascii_text() {
    differential::compare_with(
        indoc! {r"
            print(input().upper())
        "},
        stdin("héllo 世界\n".as_bytes()),
    );
}

#[test]
fn input_parses_numbers_from_a_line() {
    differential::compare_with(
        indoc! {r"
            print(list(map(int, input().split())))
        "},
        stdin(b"1 2 3\n"),
    );
}

#[test]
fn input_loops_until_end_of_input() {
    differential::compare_with(
        indoc! {r"
            total = 0
            while True:
                try:
                    total += int(input())
                except EOFError:
                    break
            print(total)
        "},
        stdin(b"1\n2\n3\n"),
    );
}

#[test]
fn input_raises_eof_error_that_a_handler_catches() {
    differential::compare_with(
        indoc! {r#"
            try:
                input("name? ")
            except EOFError as error:
                print("eof")
        "#},
        stdin(b""),
    );
}

#[test]
fn input_raises_eof_error_uncaught() {
    differential::compare_error_with(
        indoc! {r#"
            print("start")
            input()
        "#},
        stdin(b""),
    );
}

#[test]
fn input_as_a_function_value_reads_each_prompt() {
    differential::compare_with(
        indoc! {r#"
            prompts = ["a", "b"]
            print(list(map(input, prompts)))
            ask = input
            print(ask("c "))
        "#},
        stdin(b"x\ny\nz\n"),
    );
}

#[test]
fn argv_has_the_arguments_after_the_path() {
    differential::compare_with(
        indoc! {r"
            import sys

            print(len(sys.argv))
            print(sys.argv[1:])
            print(sys.argv[2:][0])
        "},
        args(&["one", "two words", "é", ""]),
    );
}

#[test]
fn argv_changes_are_seen_through_every_name_that_holds_it() {
    differential::compare_with(
        [
            (
                "main.py",
                indoc! {r#"
                    import sys
                    from sys import argv

                    import helper

                    sys.argv.append("added")
                    argv.append("again")
                    print(argv[1:])
                    helper.show()
                "#},
            ),
            (
                "helper.py",
                indoc! {r"
                    import sys

                    def show() -> None:
                        print(sys.argv[1:])
                "},
            ),
        ],
        args(&["first"]),
    );
}

#[test]
fn exit_without_a_status_ends_with_status_zero() {
    differential::compare_exit(indoc! {r#"
        import sys

        print("done")
        sys.exit()
    "#});
}

#[test]
fn exit_with_none_ends_with_status_zero() {
    differential::compare_exit(indoc! {r"
        import sys

        sys.exit(None)
    "});
}

#[test]
fn exit_with_an_int_ends_with_that_status() {
    differential::compare_exit(indoc! {r#"
        import sys

        print("stop")
        sys.exit(7)
    "#});
    differential::compare_exit(indoc! {r"
        import sys

        sys.exit(300)
    "});
}

#[test]
fn exit_with_a_bool_ends_with_its_status() {
    differential::compare_exit(indoc! {r"
        import sys

        sys.exit(True)
    "});
    differential::compare_exit(indoc! {r"
        import sys

        sys.exit(False)
    "});
}

#[test]
fn exit_with_text_prints_it_and_ends_with_status_one() {
    differential::compare_exit(indoc! {r#"
        import sys

        print("out")
        sys.exit("failed: reason")
    "#});
}

#[test]
fn exit_raises_system_exit_that_a_handler_catches() {
    differential::compare_exit(indoc! {r#"
        import sys

        try:
            sys.exit(4)
        except SystemExit as error:
            print(error.code, error.args)
        try:
            sys.exit()
        except SystemExit as error:
            print(error.code, error.args)
        try:
            sys.exit("text")
        except SystemExit as error:
            print(error.code, error.args)
    "#});
}

#[test]
fn exit_takes_the_arguments_of_a_tuple_and_raises_an_exit_itself() {
    differential::compare(indoc! {r#"
        import sys
        from collections.abc import Callable


        class Quit(SystemExit):
            pass


        def run(stop: Callable[..., None], status: object) -> None:
            try:
                stop(status)
            except SystemExit as error:
                print(isinstance(error, Quit), error.code, error.args)


        for status in [(), (7,), (1, 2), None, 3, "x", [1]]:
            run(sys.exit, status)
        run(sys.exit, Quit(4))
        run(sys.exit, SystemExit(5))
        run(sys.exit, ValueError(6))
    "#});
}

#[test]
fn exit_in_nested_calls_and_finally_runs_each_cleanup() {
    differential::compare_exit(indoc! {r#"
        import sys

        def stop(code: int) -> None:
            sys.exit(code)

        def run() -> None:
            try:
                stop(2)
            finally:
                print("cleanup")

        run()
    "#});
}

#[test]
fn exit_in_a_generator_or_try_ends_the_program() {
    differential::compare_exit(indoc! {r"
        import sys
        from collections.abc import Generator

        def gen() -> Generator[int, None, None]:
            yield 1
            sys.exit(3)

        for item in gen():
            print(item)
    "});
    differential::compare_exit(indoc! {r#"
        import sys

        try:
            sys.exit(2)
        except ValueError:
            print("not a value error")
    "#});
}

#[test]
fn exit_in_an_expression_is_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import sys

        value = input() or sys.exit(1)
        print(value)
    "}), @"input.py:3:20: error[unsupported-type] `sys.exit(1)` has type Never");
}

#[test]
fn exit_in_a_lambda_is_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        import sys

        stop = lambda: sys.exit(4)
        print("before")
        stop()
    "#}), @"
        input.py:3:16: error[unsupported-type] `sys.exit(4)` has type Never
        input.py:5:1: error[unsupported-type] `stop()` has type Never
    ");
}

#[test]
fn exit_called_through_a_stored_value_is_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        import sys

        stop = sys.exit
        print("start")
        stop(5)
    "#}), @"input.py:5:1: error[unsupported-type] `stop(5)` has type Never");
}

#[test]
fn maxsize_is_the_largest_signed_size() {
    differential::compare(indoc! {r"
        import sys

        print(sys.maxsize)
        print(sys.maxsize + 1)
        print(-sys.maxsize - 1)
    "});
}

#[test]
fn aliases_and_scoped_imports_read_the_same_names() {
    differential::compare_exit(indoc! {r"
        import sys as s

        print(s.maxsize)
        s.exit(3)
    "});
    differential::compare_exit(indoc! {r#"
        from sys import exit as quit_now

        print("bye")
        quit_now(2)
    "#});
    differential::compare(indoc! {r#"
        def size() -> int:
            import sys
            return sys.maxsize

        print(size())
        if len("a") == 1:
            from sys import argv
            print(len(argv))
    "#});
}

#[test]
fn program_definitions_shadow_the_runtime_names() {
    differential::compare(indoc! {r#"
        def input(prompt: str) -> str:
            return "own " + prompt

        print(input("x"))
    "#});
    differential::compare(indoc! {r"
        def ask(input: int) -> int:
            return input + 1

        print(ask(2))
    "});
    differential::compare(indoc! {r"
        def run() -> int:
            exit = 3
            return exit

        print(run())
    "});
    differential::compare([
        (
            "main.py",
            indoc! {r"
                from tools import input

                print(input())
            "},
        ),
        (
            "tools.py",
            indoc! {r#"
                def input() -> str:
                    return "tool"
            "#},
        ),
    ]);
}

#[test]
fn modules_of_the_program_pass_on_the_names_they_import() {
    differential::compare_exit([
        (
            "main.py",
            indoc! {r"
                import tools
                from tools import argv, maxsize
                from tools import exit as leave

                print(argv[1:], maxsize, tools.maxsize)
                try:
                    tools.exit(3)
                except SystemExit as error:
                    print(error.code)
                leave(4)
            "},
        ),
        ("tools.py", "from sys import argv, exit, maxsize\n"),
    ]);
}

#[test]
fn function_values_check_that_an_import_bound_the_name() {
    differential::compare_with(
        indoc! {r#"
            def run() -> None:
                try:
                    ask = builtins.input
                    print(ask())
                except NameError:
                    print("one")
                try:
                    print(list(map(builtins.input, ["a", "b"])))
                except NameError:
                    print("map")
                try:
                    print(sorted(["a", "b"], key=builtins.input))
                except NameError:
                    print("key")
                try:
                    ask = get
                    print(ask())
                except NameError:
                    print("name")
                try:
                    print(max(["a", "b"], key=get))
                except NameError:
                    print("name key")


            run()
            import builtins
            from builtins import input as get

            run()
        "#},
        stdin(b"1\n2\n3\n4\n5\n6\n7\n8\n"),
    );
}

#[test]
fn an_import_alias_keeps_the_identity_of_a_function() {
    differential::compare(indoc! {"
        import sys
        from builtins import input as ask
        from sys import exit as leave

        print(ask == input, leave == sys.exit, ask == leave, len({ask, input}))
    "});
}

#[test]
fn modules_in_an_import_cycle_lack_names_until_the_import_runs() {
    differential::compare([
        ("main.py", "import first\n\nfirst.late()\n"),
        (
            "first.py",
            indoc! {"
                import second

                second.go()
                from sys import maxsize
                import sys


                def late() -> None:
                    second.go()
            "},
        ),
        (
            "second.py",
            indoc! {r#"
                def go() -> None:
                    import first

                    try:
                        print(first.maxsize)
                    except AttributeError:
                        print("no maxsize")
                    try:
                        print(first.sys.maxsize)
                    except AttributeError:
                        print("no sys")
            "#},
        ),
    ]);
}

#[test]
fn input_rejects_bytes_that_are_not_utf_8() {
    let program = indoc! {r#"
        print(input())
        try:
            input()
        except UnicodeDecodeError:
            print("not UTF-8")
        print(input())
    "#};
    differential::native_prints_with(
        program,
        SNAPSHOT_RELEASE,
        stdin(b"a\nb\xff\nc\n"),
        "a\nnot UTF-8\nc\n",
    );
}

#[test]
fn rejects_names_that_the_runtime_lacks() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import sys

        print(sys.getsizeof(1))
    "}), @"input.py:3:7: error[unsupported-syntax] `sys.getsizeof` is not supported yet");
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        from sys import getsizeof

        print(getsizeof(1))
    "}), @"input.py:1:17: error[unsupported-syntax] `sys.getsizeof` is not supported yet");
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import sys

        print(sys.stdin.readline())
    "}), @"input.py:3:7: error[unsupported-syntax] `sys.stdin` is not supported yet");
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        import sys

        sys.argv = []
    "}), @"input.py:3:1: error[unsupported-syntax] assigning to another module's attribute is not supported");
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        from sys import *

        print(argv)
    "}), @"
        input.py:1:1: error[unsupported-syntax] `import *` is not supported
        input.py:3:7: error[possibly-unbound] reading `argv` before every path assigns it is not supported
    ");
}
