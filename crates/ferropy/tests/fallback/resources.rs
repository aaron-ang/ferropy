use std::{
    fs::{self, File},
    io::Write as _,
};

use zip::{ZipWriter, write::SimpleFileOptions};

use crate::support::{self, Program, per_release};

use super::common::{self, assert_same, cpython, native, run, try_build, venv};

per_release!(free_threaded:
    preserves_explicit_program_data,
    preserves_package_resources_from_a_wheel,
);

fn preserves_explicit_program_data(python: &str) {
    let dir = support::test_dir();
    let entry = dir.join(if cfg!(unix) {
        "project/scripts:tools/tools"
    } else {
        "project/scripts/tools"
    });
    fs::create_dir_all(entry.join("assets/empty")).unwrap();
    fs::create_dir_all(entry.join("local_data")).unwrap();
    fs::write(entry.join("words.txt"), "hello\n").unwrap();
    fs::write(entry.join("local_data/names.txt"), "names\n").unwrap();
    fs::write(dir.join("project/project.toml"), "project\n").unwrap();
    fs::write(entry.join("assets/binary.dat"), [0, 255, 128, 1]).unwrap();
    let program = Program::fixture("resources", "app.py");
    let backend = if python.trim_end_matches('t') == "3.11" || python.ends_with('t') {
        "source"
    } else {
        "auto"
    };
    let binary = dir.join(support::exe("app"));
    let (_, warning) = common::try_build_with(
        &entry,
        &program,
        python,
        &["--backend", backend],
        &[
            "-o",
            binary.to_str().unwrap(),
            "--add-data",
            "words.txt=.",
            "--add-data",
            "local_data/names.txt=local_data",
            "--add-data",
            "assets=assets",
            "--add-data",
            "../../project.toml=../..",
        ],
    )
    .unwrap();
    if backend == "auto" {
        assert!(!common::all_from_source(&warning), "{warning}");
    }
    let expected = cpython(python, &entry, program.entry(), &[]);
    fs::remove_dir_all(dir.join("project")).unwrap();
    assert_same(python, &run(native(&binary).current_dir(&dir)), &expected);
}

fn preserves_package_resources_from_a_wheel(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    common::copy(&support::fixture("wheel_resources"), &dir);
    let program = Program::fixture("wheel_resources", "app.py");
    program.write(&dir);
    let package = dir.join("pkg");
    fs::write(package.join("words.txt"), "wheel\n").unwrap();
    let path = dir.join("demo-1.0-py3-none-any.whl");
    let mut wheel = ZipWriter::new(File::create(&path).unwrap());
    let cli = fs::read_to_string(package.join("cli.py")).unwrap();
    let banner = fs::read_to_string(site.join("tinypkg/banner.txt")).unwrap();
    for (name, contents) in [
        (
            "pkg/__init__.py",
            "raise AssertionError('wheel code must not replace source')\n",
        ),
        ("pkg/cli.py", cli.as_str()),
        ("pkg/words.txt", "wheel\n"),
        ("tinypkg/__init__.py", ""),
        ("tinypkg/banner.txt", banner.as_str()),
        ("pkg/unrecorded.txt", "excluded\n"),
        (
            "demo-1.0.dist-info/WHEEL",
            "Wheel-Version: 1.0\nRoot-Is-Purelib: true\n",
        ),
        (
            "demo-1.0.dist-info/RECORD",
            "pkg/__init__.py,,\npkg/cli.py,,\npkg/words.txt,,\ntinypkg/__init__.py,,\ntinypkg/banner.txt,,\n",
        ),
    ] {
        wheel
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        wheel.write_all(contents.as_bytes()).unwrap();
    }
    wheel.finish().unwrap();
    let mut binaries = Vec::new();
    for entry in ["app.py", "pkg/cli.py"] {
        let binary = try_build(
            &dir,
            Program::fixture("wheel_resources", entry),
            python,
            &["--data-from-wheel", path.to_str().unwrap()],
        )
        .unwrap();
        let expected = run(support::cpython(python)
            .current_dir(&dir)
            .env("PYTHONPATH", &site)
            .arg(entry));
        // Only the built executable and companion DLLs remain outside the source tree.
        let deploy = dir.join(if entry == "app.py" {
            "root-bin"
        } else {
            "package-bin"
        });
        fs::create_dir(&deploy).unwrap();
        fs::copy(&binary, deploy.join(binary.file_name().unwrap())).unwrap();
        for file in fs::read_dir(binary.parent().unwrap()).unwrap() {
            let file = file.unwrap();
            if file
                .path()
                .extension()
                .is_some_and(|extension| extension == "dll")
            {
                fs::copy(file.path(), deploy.join(file.file_name())).unwrap();
            }
        }
        binaries.push((deploy.join(binary.file_name().unwrap()), expected));
    }
    fs::remove_dir_all(package).unwrap();
    fs::remove_dir_all(dir.join(".venv")).unwrap();
    fs::remove_file(path).unwrap();
    for (binary, expected) in binaries {
        assert_same(python, &run(&mut native(&binary)), &expected);
    }
}
