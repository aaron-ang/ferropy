use std::{fs, process::Command};

use indoc::indoc;

use crate::support::{self, per_release};

use super::common::{HELLO, assert_same, native, run, try_build, venv};

per_release!(free_threaded:
    runs_tk_like_cpython,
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
