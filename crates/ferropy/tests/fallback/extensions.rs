use std::{
    env,
    fmt::Write as _,
    fs::{self, File},
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

use indoc::indoc;
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::support::{self, per_release};

use super::common::{
    assert_same, build, copy, native, rejected, run, suffix, try_build_with, venv,
};

per_release!(free_threaded:
    runs_extension_modules,
);

// Free-threaded CPython cannot run modules built for the stable ABI.
per_release!(runs_stable_abi_extension_modules,);

per_release!(default:
    bundles_what_compiled_packages_require,
    rejects_extension_modules_that_cannot_load,
    leaves_extension_modules_out_of_wheel_resources,
);

#[cfg(unix)]
per_release!(["3.14t" python_3_14t]:
    rejects_stable_abi_extension_modules,
);

const EXTENSION: &[(&str, &str)] = &[(
    "extension.py",
    indoc! {r#"
        import importlib.metadata, importlib.resources, os
        import fixture
        from fixture import _native

        def untyped(x):
            return x

        print(untyped(fixture.add(2, 40)), _native.add(1, 2))
        print(importlib.resources.files("fixture").joinpath("data.txt").read_text().strip())
        print([entry.name for entry in importlib.metadata.entry_points(group="fixture.plugins")])
        print(os.path.basename(_native.__file__))
    "#},
)];

// Where the platform's wheel repair tool puts the helper library that the
// extension module links.
const HELPER: &str = if cfg!(windows) {
    "fixture.libs/fixture_helper.dll"
} else if cfg!(target_os = "macos") {
    "fixture/.dylibs/libfixture_helper.dylib"
} else {
    "fixture.libs/libfixture_helper.so"
};

fn configure_workspace(sources: &Path) {
    for member in ["", "helper", "native"] {
        let member = sources.join(member);
        fs::copy(member.join("Cargo.toml.in"), member.join("Cargo.toml")).unwrap();
    }
    let configuration: toml::Table = include_str!("../../../../Cargo.lock").parse().unwrap();
    let path = sources.join("Cargo.toml");
    let mut manifest: toml::Table = fs::read_to_string(&path).unwrap().parse().unwrap();
    let workspace = manifest
        .get_mut("workspace")
        .unwrap()
        .as_table_mut()
        .unwrap();
    workspace.insert(
        "package".to_owned(),
        toml::Value::Table(toml::toml! {
            edition = (ferropy::RUST_EDITION)
        }),
    );
    workspace.insert(
        "dependencies".to_owned(),
        toml::Value::Table(
            ["pyo3-ffi", "pyo3-build-config"]
                .map(|name| {
                    let package = configuration["package"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|package| package["name"].as_str() == Some(name))
                        .unwrap();
                    (
                        name.to_owned(),
                        toml::Value::String(format!("={}", package["version"].as_str().unwrap())),
                    )
                })
                .into_iter()
                .collect(),
        ),
    );
    fs::write(path, toml::to_string(&manifest).unwrap()).unwrap();
}

// Build and install the fixture as a repaired wheel, reusing a target
// directory per interpreter release and feature set.
fn install_extension(dir: &Path, site: &Path, python: &str, features: &[&str]) {
    let sources = dir.join("extensions");
    copy(&support::fixture("extensions"), &sources);
    configure_workspace(&sources);
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    fs::copy(workspace, sources.join("Cargo.lock")).unwrap();
    let abi3 = features.contains(&"abi3");
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join(
        ["extensions/", python]
            .into_iter()
            .chain(features.iter().flat_map(|feature| ["-", feature]))
            .collect::<String>(),
    );
    // Tests in other processes share the target directory but build from
    // their own copy of the sources, so Cargo rebuilds and replaces the
    // libraries in it. The build and the copies hold the directory's lock.
    fs::create_dir_all(&target).unwrap();
    let lock = File::create(target.join("test.lock")).unwrap();
    lock.lock().unwrap();
    let interpreter =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    let cargo = |package: &str, args: &[&str]| {
        support::stdout(
            Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
                .current_dir(&sources)
                .env("CARGO_TARGET_DIR", &target)
                .env("CARGO_NET_OFFLINE", "true")
                .env("PYO3_PYTHON", interpreter.trim_end())
                .env("FIXTURE_HELPER_DIR", target.join("debug"))
                .args(["build", "--quiet", "--package", package])
                .args(args),
        );
    };
    cargo("fixture-helper", &[]);
    cargo("fixture-native", &["--features", &features.join(",")]);
    let library = |name: &str| {
        target.join("debug").join(format!(
            "{}{name}{}",
            env::consts::DLL_PREFIX,
            env::consts::DLL_SUFFIX
        ))
    };
    let extension = match (abi3, cfg!(windows)) {
        (false, _) => suffix(python),
        (true, true) => ".pyd".to_owned(),
        (true, false) => ".abi3.so".to_owned(),
    };
    let native = format!("fixture/_native{extension}");
    copy(&support::fixture("extensions/site"), site);
    for (from, to) in [
        (library("fixture_native"), native.as_str()),
        (library("fixture_helper"), HELPER),
    ] {
        let to = site.join(to);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(from, to).unwrap();
    }
    let record = site.join("fixture-1.0.dist-info/RECORD");
    let mut lines = fs::read_to_string(&record).unwrap();
    for path in [native.as_str(), HELPER] {
        writeln!(lines, "{path},,").unwrap();
    }
    fs::write(record, lines).unwrap();
}

// An imported extension module runs in the binary as in CPython, with the
// library it links and the files of its distribution.
fn runs_extension_modules(python: &str) {
    runs_extension(&support::test_dir(), python, &[]);
}

// An extension module for the stable ABI runs as in CPython. On Windows it
// imports python3.dll, which the build places beside the binary only then.
fn runs_stable_abi_extension_modules(python: &str) {
    let dir = support::test_dir();
    let binary = runs_extension(&dir, python, &["abi3"]);
    assert_eq!(
        binary.with_file_name("python3.dll").exists(),
        cfg!(windows),
        "{python}"
    );
}

// Compiled code names its imports nowhere that the build can read, so the
// binary has the distributions that the package requires and theirs in turn,
// but not those that only another release or an extra needs. Computed names
// stand in for the compiled code's imports.
fn bundles_what_compiled_packages_require(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    install_extension(&dir, &site, python, &[]);
    let metadata = site.join("fixture-1.0.dist-info/METADATA");
    let requirements = indoc! {"
        Requires-Dist: Needed.Dist >=1.0
        Requires-Dist: old-release ; python_version < '3.11'
        Requires-Dist: extra-only ; extra == 'extra'
        Requires-Dist: absent-dist
        Requires-Dist: unlisted-dist
        Requires-Dist: absent-old ; python_version < '3.11'
        Requires-Dist: absent-extra ; extra == 'extra'
    "};
    let text = fs::read_to_string(&metadata).unwrap();
    fs::write(&metadata, text + requirements).unwrap();
    for name in [
        "needed_dist",
        "through_source",
        "through_lazy",
        "old_release",
        "extra_only",
    ] {
        let source = if name == "needed_dist" {
            "import through_source\n"
        } else {
            ""
        };
        let info = format!("{name}-1.0.dist-info");
        fs::create_dir(site.join(&info)).unwrap();
        fs::write(site.join(format!("{name}.py")), source).unwrap();
        fs::write(
            site.join(&info).join("RECORD"),
            format!("{name}.py,,\n{info}/RECORD,,\n"),
        )
        .unwrap();
    }
    fs::create_dir(site.join("unlisted_dist-1.0.dist-info")).unwrap();
    // This package names its own extension module only as it runs.
    let info = site.join("lazy_native-1.0.dist-info");
    fs::create_dir(&info).unwrap();
    fs::write(site.join("lazy_native.py"), "").unwrap();
    fs::write(info.join("METADATA"), "Requires-Dist: through-lazy\n").unwrap();
    fs::write(
        info.join("RECORD"),
        "lazy_native.py,,\nlazy_native_speedups.so,,\n",
    )
    .unwrap();
    let program: &[(&str, &str)] = &[(
        "required.py",
        indoc! {r#"
            import fixture, importlib, lazy_native

            def load(name):
                try:
                    return importlib.import_module(name).__name__
                except ImportError as error:
                    return str(error)

            for name in "needed_dist", "through_source", "through_lazy", "old_release", "extra_only":
                print(load(name))
        "#},
    )];
    let (binary, warning) = try_build_with(&dir, program, python, &["--backend", "source"], &[])
        .unwrap_or_else(|error| panic!("{error}"));
    let output = support::stdout(&mut native(&binary)).replace("\r\n", "\n");
    assert_eq!(
        output,
        indoc! {"
            hooks 4
            needed_dist
            through_source
            through_lazy
            No module named 'old_release'
            No module named 'extra_only'
        "},
        "{python}"
    );
    let warnings: Vec<_> = warning
        .lines()
        .filter(|line| line.contains("requires"))
        .collect();
    assert_eq!(
        warnings,
        [
            "warning: the installed package `fixture` has compiled modules and requires \
          `absent-dist`, which is not installed, so the binary may lack modules",
            "warning: the installed package `fixture` has compiled modules and requires \
          `unlisted-dist`, which has no `RECORD` of its files, so the binary may lack modules"
        ]
    );

    let record = site.join("fixture-1.0.dist-info/RECORD");
    let module = format!("fixture/_native{}", suffix(python));
    let text = fs::read_to_string(&record).unwrap();
    fs::write(&record, text.replace(&format!("{module},,\n"), "")).unwrap();
    let (_, warning) = try_build_with(&dir, program, python, &["--backend", "source"], &[])
        .unwrap_or_else(|error| panic!("{error}"));
    let expected = format!(
        "warning: no installed package lists the compiled module `{module}` in its `RECORD`, so \
         the binary may lack modules that it imports"
    );
    assert!(warning.contains(&expected), "{warning}");
}

// Free-threaded CPython 3.14 lists `.abi3.so` among its suffixes, but a
// module built for the stable ABI assumes the object layout of the default
// build. Python 3.15 lists `.abi3t.so` instead, so there the import finds
// the fixture's `_native.py`, and Windows names such modules `.pyd` as it
// does every other.
#[cfg(unix)]
fn rejects_stable_abi_extension_modules(python: &str) {
    let dir = support::test_dir();
    let (site, build) = rejected(&dir, "abi3", python, python, "import fixture");
    install_extension(&dir, &site, python, &["abi3"]);
    let error = build();
    assert!(
        error.contains(
            "importing `fixture`, which needs `_native.abi3.so`, a compiled extension \
             module for the stable ABI, which free-threaded CPython cannot run, in a program \
             that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );
}

fn directories(parent: &Path) -> Vec<PathBuf> {
    fs::read_dir(parent)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect()
}

// Build `EXTENSION` with the extension module built with `features`, run
// it as CPython does, and return the binary.
fn runs_extension(dir: &Path, python: &str, features: &[&str]) -> PathBuf {
    let site = venv(dir, python);
    install_extension(dir, &site, python, features);
    let binary = build(dir, EXTENSION, python);
    let cache = dir.join("cache");
    let native = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    // Only `_native`, whose imports the build cannot see, imports the module
    // that imports `tkinter`, so the binary has no Tk.
    let [home] = &directories(&cache.join("stdlib"))[..] else {
        panic!("{python}: the binary unpacks more than one standard library");
    };
    let library = if cfg!(windows) {
        home.join("Lib")
    } else {
        home.join(format!("lib/python{python}"))
    };
    assert!(library.join("os.py").is_file());
    assert!(!library.join("tkinter").exists());
    let expected = run(support::cpython(python)
        .current_dir(dir)
        .env("PYTHONPATH", &site)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(EXTENSION[0].0));
    assert_same(python, &native, &expected);
    binary
}

// An extension module that cannot load in the embedded interpreter fails
// the build: one that calls a function of the C API the release lacks, one
// whose distribution leaves out a library it loads, one that defines no
// function to initialize it, and ones that source later on the search path
// or a directory without `__init__` would otherwise hide. Each report is
// checked for a fragment because it holds the test's path.
fn rejects_extension_modules_that_cannot_load(python: &str) {
    let dir = support::test_dir();
    let native = format!("fixture/_native{}", suffix(python));
    // Windows links an extension module against libpython's import library,
    // so a function that no release exports fails the module's own build.
    if cfg!(unix) {
        let (site, build) = rejected(&dir, "unexported", python, python, "import fixture");
        install_extension(&dir, &site, python, &["unexported"]);
        let error = build();
        assert!(
            error.contains(&format!(
                "importing `fixture`, which needs `{native}`, a compiled extension module that \
                 needs `PyFixture_Unexported`, which this Python release does not provide, in a \
                 program that runs in the embedded interpreter is not supported"
            )),
            "{error}"
        );
    }

    let (site, build) = rejected(&dir, "unshipped", python, python, "import fixture");
    install_extension(&dir, &site, python, &[]);
    fs::remove_file(site.join(HELPER)).unwrap();
    let needed = if cfg!(windows) {
        "fixture_helper.dll"
    } else if cfg!(target_os = "macos") {
        "@rpath/libfixture_helper.dylib"
    } else {
        "libfixture_helper.so"
    };
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fixture`, which needs the shared library `{needed}`, which `{native}` \
             loads and its distribution does not ship, in a program that runs in the embedded \
             interpreter is not supported"
        )),
        "{error}"
    );

    // CPython looks up the function that initializes a module by the
    // module's name, here in a shared library that defines none.
    let (site, build) = rejected(&dir, "uninitialized", python, python, "import fixture");
    install_extension(&dir, &site, python, &[]);
    fs::copy(site.join(HELPER), site.join(&native)).unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fixture`, which needs `{native}`, a compiled extension module that does \
             not define `PyInit__native`, in a program that runs in the embedded interpreter is \
             not supported"
        )),
        "{error}"
    );

    // An extension module that one installed module imports in a function
    // and another imports as it runs must load. The report is checked for a
    // fragment because its reason depends on the platform's binary format.
    let (site, build) = rejected(&dir, "eager", python, python, "import wrap, eager");
    fs::write(site.join("wrap.py"), "def f():\n    import fastext\n").unwrap();
    fs::write(site.join("eager.py"), "import fastext\n").unwrap();
    let fastext = format!("fastext{}", suffix(python));
    fs::write(site.join(&fastext), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `eager`, which needs `{fastext}`, which "
        )),
        "{error}"
    );

    // An extension module in the program's directory wins over source of
    // the same name installed later on the search path.
    let (site, build) = rejected(&dir, "earlier", python, python, "import fastfirst");
    fs::write(site.join("fastfirst.py"), "").unwrap();
    let fastfirst = format!("fastfirst{}", suffix(python));
    fs::write(dir.join("earlier").join(&fastfirst), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fastfirst`, which needs `{fastfirst}`, which has an extension module's \
             name but is no shared library, in a program that runs in the embedded interpreter \
             is not supported"
        )),
        "{error}"
    );

    // An extension module wins over a directory of the same name without
    // `__init__`, which would otherwise be a namespace package.
    let (site, build) = rejected(&dir, "namespace", python, python, "import fastns");
    fs::create_dir_all(site.join("fastns")).unwrap();
    fs::write(site.join("fastns/data.txt"), "").unwrap();
    let fastns = format!("fastns{}", suffix(python));
    fs::write(site.join(&fastns), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fastns`, which needs `{fastns}`, which has an extension module's name \
             but is no shared library, in a program that runs in the embedded interpreter is not \
             supported"
        )),
        "{error}"
    );
}

// A shared library that does not define the module it is named for, which
// `ctypes` can load, is a resource.
fn leaves_extension_modules_out_of_wheel_resources(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    install_extension(&dir, &site, python, &[]);
    let module = fs::read(site.join(format!("fixture/_native{}", suffix(python)))).unwrap();
    let library = fs::read(site.join(HELPER)).unwrap();
    let extension = format!("demo/_native{}", suffix(python));
    let record =
        format!("demo/__init__.py,,\n{extension},,\ndemo/runtime.bin,,\ndemo/library.bin,,\n");
    let wheel = dir.join("demo-1.0-py3-none-any.whl");
    let mut archive = ZipWriter::new(File::create(&wheel).unwrap());
    for (name, contents) in [
        ("demo/__init__.py", &b""[..]),
        (&extension, &module),
        ("demo/runtime.bin", &module),
        ("demo/library.bin", &library),
        ("demo-1.0.dist-info/WHEEL", b"Wheel-Version: 1.0\n"),
        ("demo-1.0.dist-info/RECORD", record.as_bytes()),
    ] {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(contents).unwrap();
    }
    archive.finish().unwrap();
    let program = [
        (
            "app.py",
            indoc! {"
                from pathlib import Path
                import demo

                print(sorted(path.name for path in Path(demo.__file__).parent.iterdir() if path.is_file()))
            "},
        ),
        ("demo/__init__.py", ""),
    ];
    let args = ["--data-from-wheel", wheel.to_str().unwrap()];
    let build = |args: &[&str]| {
        let backend = ["--backend", "source"];
        try_build_with(&dir, program.as_slice(), python, &backend, args).unwrap()
    };
    let (binary, warning) = build(&args);
    // The rest of the report names the build's temporary paths.
    let expected = format!("--data-from-wheel leaves out `{extension}`");
    assert!(warning.contains(&expected), "{warning}");
    let output = run(&mut native(&binary));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim_end(),
        "['__init__.py', 'library.bin', 'runtime.bin']"
    );

    // Bundling the module as the warning suggests ends the warning.
    let native = site.join(format!("fixture/_native{}", suffix(python)));
    let data = format!("{}=demo", native.display());
    let (_, warning) = build(&[args[0], args[1], "--add-data", &data]);
    assert!(!warning.contains("--data-from-wheel"), "{warning}");
}
