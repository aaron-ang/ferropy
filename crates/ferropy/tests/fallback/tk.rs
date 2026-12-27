use std::{fs, process::Command};

use indoc::indoc;

use crate::support::{self, per_release};

use super::common::{HELLO, assert_same, native, run, try_build, venv};

per_release!(free_threaded:
    runs_tk_like_cpython,
    runs_idle_workers,
    keeps_idle_shell_cache_after_chdir,
);

per_release!(default:
    bundles_tk_only_for_programs_that_import_it,
);

// Without a display, `Tk` raises an error on Linux. Windows and macOS always
// have one, so there it shows that Tk finds its own scripts too.
fn runs_tk_like_cpython(python: &str) {
    let program = indoc! {r#"
        import os
        import tkinter
        import turtle
        import turtledemo.clock
        from idlelib.colorizer import make_pat

        def untyped(x):
            return x

        tcl = tkinter.Tcl()
        print(untyped(tcl.eval("expr {6 * 7}")))
        print(tcl.eval("auto_load parray"))
        print(tcl.eval("package require msgcat; msgcat::mc hello"))
        print(tcl.eval("clock format 0 -gmt 1 -format %Y"))
        print(tcl.eval("lmap name {itcl Thread} {catch {package require $name}}"))
        print(turtle.Vec2D(1, 2) + turtle.Vec2D(3, 4))
        print(turtledemo.clock.__name__, bool(make_pat()))
        try:
            root = tkinter.Tk()
        except tkinter.TclError as error:
            print(repr(error))
        else:
            root.withdraw()
            print(root.eval("info procs tk_menuSetFocus"), bool(root.eval("ttk::style theme names")))
            root.destroy()
        print([name for name in os.environ if name.startswith(("TCL", "TK"))])
    "#};
    compare(python, program);
}

// IDLE starts its shell, and the turtle demo, by running `sys.executable`.
// The program ends at once if one of them runs it again.
//
// The shell answers a request and is then killed, as IDLE does. Its status
// after a closed connection varies under CPython too: that interrupts its main
// thread, which handles the interrupt only once it waits for requests.
//
// Only Linux runs the demo, which fails there without a display.
fn runs_idle_workers(python: &str) {
    let program = indoc! {r#"
        import subprocess
        import sys
        from types import SimpleNamespace

        from idlelib import pyshell

        def untyped(x):
            return x

        if len(sys.argv) > 1:
            raise SystemExit(3)
        client = pyshell.MyRPCClient(("127.0.0.1", 0))
        client.listening_sock.settimeout(60)
        shell = pyshell.ModifiedInterpreter(SimpleNamespace())
        shell.port = client.listening_sock.getsockname()[1]
        shell.spawn_subprocess()
        client.accept()
        print(untyped(client.remotequeue("exec", "get_the_calltip", ("len",), {})))
        shell.terminate_subprocess()
        if sys.platform == "linux":
            command = "from turtledemo.__main__ import main; main()"
            demo = subprocess.run([sys.executable, "-c", command], capture_output=True)
            print(demo.returncode, demo.stderr.splitlines()[-1])
    "#};
    compare(python, program);
}

// IDLE before 3.13 starts its shell with the environment it inherited, as
// this program does on every release. The shell then uses the program's cache
// even if the same relative path names a regular file in its new directory.
fn keeps_idle_shell_cache_after_chdir(python: &str) {
    let dir = support::test_dir();
    let program = indoc! {r#"
        import os
        import subprocess
        from types import SimpleNamespace

        from idlelib import pyshell

        def untyped(x):
            return x

        os.chdir("elsewhere")
        client = pyshell.MyRPCClient(("127.0.0.1", 0))
        client.listening_sock.settimeout(60)
        shell = SimpleNamespace(port=client.listening_sock.getsockname()[1])
        build = pyshell.ModifiedInterpreter.build_subprocess_arglist
        worker = subprocess.Popen(build(shell))
        client.accept()
        print(untyped(client.remotequeue("exec", "get_the_calltip", ("len",), {})))
        worker.kill()
        worker.wait()
    "#};
    let binary = try_build(&dir, [("app.py", program)], python, &[]).unwrap();
    fs::create_dir(dir.join("elsewhere")).unwrap();
    fs::write(dir.join("elsewhere/cache"), b"").unwrap();
    let relative = |command: &mut Command| {
        run(command
            .current_dir(&dir)
            .env("FERROPY_CACHE_DIR", "cache")
            .env("HOME", &*dir)
            .env("USERPROFILE", &*dir))
    };
    let expected = relative(support::cpython(python).arg("app.py"));
    assert!(expected.status.success(), "{expected:?}");
    assert_same(python, &relative(&mut native(&binary)), &expected);
}

fn compare(python: &str, program: &str) {
    let dir = support::test_dir();
    let binary = try_build(&dir, [("app.py", program)], python, &[]).unwrap();
    // IDLE writes its settings to the home directory.
    let headless = |command: &mut Command| {
        run(command
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("HOME", &*dir)
            .env("USERPROFILE", &*dir))
    };
    let expected = headless(support::cpython(python).current_dir(&dir).arg("app.py"));
    assert!(expected.status.success(), "{expected:?}");
    assert_same(python, &headless(&mut native(&binary)), &expected);
}

// Only an import that may run Tk makes the binary larger: one in the program,
// in an installed module it reaches, or an `--include`.
fn bundles_tk_only_for_programs_that_import_it(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    fs::write(
        site.join("lazygui.py"),
        "def show():\n    import tkinter.ttk\n",
    )
    .unwrap();
    let search = "import importlib.util\nprint(importlib.util.find_spec('_tkinter') is not None)\n";
    let bundled = |files: &[(&str, &str)], args: &[&str]| {
        let binary = try_build(&dir, files, python, args).unwrap();
        match support::stdout(&mut native(&binary)).lines().next() {
            Some("True") => true,
            Some("False") => false,
            line => panic!("{line:?}"),
        }
    };
    let program = |import: &str| format!("{import}\n{search}{HELLO}");

    assert!(!bundled(&[("plain.py", &program(""))], &[]));
    assert!(bundled(
        &[("included.py", &program(""))],
        &["--include", "tkinter"]
    ));
    assert!(bundled(&[("deferred.py", &program("import lazygui"))], &[]));
    let shadowed = [
        ("shadowed.py", program("import turtle")),
        ("turtle.py", String::new()),
    ];
    assert!(!bundled(
        &shadowed
            .each_ref()
            .map(|(name, source)| (*name, source.as_str())),
        &[]
    ));
}
