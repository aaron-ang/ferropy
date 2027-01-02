use std::{env, fs, path::Path, process::Command, time::Duration};

use indoc::indoc;
use object::{BinaryFormat, File, Object as _, read::macho::LoadCommandVariant};

use super::native;
use crate::support::{self, Program, per_release};

per_release!(free_threaded: c_client_matches_python);

fn c_client_matches_python(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("c_abi", "finance.py");
    program.write(&dir);
    support::lock(&dir, "finance.c-abi");
    let markers = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    let expected = support::stdout(
        support::cpython(python)
            .current_dir(&dir)
            .env("PYTHONPATH", markers)
            .arg("reference.py"),
    );
    let mut build = support::ferropy(&dir);
    build.args(["build", "--c-abi", "--python-version", python, "finance.py"]);
    if !native::optimized() {
        build.arg("--debug");
    }
    support::stdout(&mut build);
    let library = dir.join(format!(
        "{}finance{}",
        env::consts::DLL_PREFIX,
        env::consts::DLL_SUFFIX
    ));
    assert!(library.is_file(), "{}", library.display());
    let bytes = fs::read(&library).unwrap();
    let object = File::parse(bytes.as_slice()).unwrap();
    assert_relocatable_install_name(&object);
    for dependency in object.import_libraries().unwrap() {
        let dependency = dependency.unwrap();
        let name = String::from_utf8_lossy(dependency.name());
        assert!(!name.to_ascii_lowercase().contains("python"), "{name}");
    }
    let prefix = if object.format() == BinaryFormat::MachO {
        "_"
    } else {
        ""
    };
    let exports: Vec<_> = object
        .exports()
        .unwrap()
        .filter_map(|export| {
            export
                .unwrap()
                .name()
                .name()
                .map(|name| String::from_utf8_lossy(name).into_owned())
        })
        .collect();
    assert!(
        exports
            .iter()
            .any(|name| name == &format!("{prefix}ferropy_finance_calculate_tax"))
    );
    assert!(
        exports
            .iter()
            .all(|name| name != &format!("{prefix}ferropy_finance_unselected"))
    );
    support::check_cpp_header(&dir, "finance.h");
    let client = support::compile_c_client(&dir, &support::fixture("c_abi/client.c"), "finance");
    let standalone = dir.join("standalone");
    fs::create_dir(&standalone).unwrap();
    let moved_client = standalone.join(client.file_name().unwrap());
    fs::rename(client, &moved_client).unwrap();
    fs::rename(&library, standalone.join(library.file_name().unwrap())).unwrap();
    fs::rename(dir.join("finance.h"), standalone.join("finance.h")).unwrap();
    fs::remove_dir_all(dir.join(".ferropy")).unwrap();
    for (path, _) in program.modules() {
        fs::remove_file(dir.join(path)).unwrap();
    }
    fs::remove_dir_all(dir.join("__pycache__")).ok();
    let output = support::run_within(
        Command::new(moved_client)
            .current_dir(&standalone)
            .env("PATH", "")
            .env("PYTHONHOME", dir.join("no-python"))
            .env("PYTHONPATH", dir.join("no-python"))
            .env_remove("LD_LIBRARY_PATH")
            .env_remove("DYLD_LIBRARY_PATH"),
        Duration::from_secs(30),
    )
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        expected,
        "{python}"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        support::text_mode(
            "thread:1:RuntimeError: the library was first called from another thread, \
             and its module state belongs to that thread\n\
             thread_take:3:no string result is kept for this thread\n"
        ),
    );
}

fn assert_relocatable_install_name(file: &File) {
    let (endian, mut commands) = match file {
        File::MachO32(file) => (file.endian(), file.macho_load_commands().unwrap()),
        File::MachO64(file) => (file.endian(), file.macho_load_commands().unwrap()),
        _ => return,
    };
    let mut install_name = None;
    while let Some(command) = commands.next().unwrap() {
        if let LoadCommandVariant::IdDylib(id) = command.variant().unwrap() {
            install_name = Some(command.string(endian, id.dylib.name).unwrap());
        }
    }
    assert_eq!(install_name, Some(b"@rpath/libfinance.dylib".as_slice()));
}

#[test]
fn panic_and_pointer_boundaries() {
    let dir = support::test_dir();
    let support_file = dir.join("support.rs.in");
    fs::write(&support_file, ferropy::C_ABI_SUPPORT).unwrap();
    let executable = dir.join(support::exe("boundaries"));
    support::stdout(
        Command::new("rustc")
            .args(native::runtime_args())
            .args(["--test", "-Cpanic=unwind"])
            .arg(support::fixture("c_abi/boundary.rs"))
            .arg("-o")
            .arg(&executable)
            .env("FERROPY_ABI_SUPPORT", &support_file),
    );
    let output = Command::new(executable).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the inline snapshot lists every diagnostic"
)]
fn unsupported_signatures_are_rejected_before_writing() {
    let error = support::rejection(
        Program::from([(
            "finance.py",
            indoc! {"
                class Point:
                    pass

                def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
                              data: bytes, optional: int | str, text: int | float | None,
                              point: Point) -> None:
                    return None
            "},
        )]),
        &["--c-abi"],
    );
    insta::assert_snapshot!(error, @r"
    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
     --> finance.py:4:23
      |
    2 |     pass
    3 |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
      |                       ^^^^^^^^^
    5 |               data: bytes, optional: int | str, text: int | float | None,
    6 |               point: Point) -> None:
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
     --> finance.py:4:43
      |
    2 |     pass
    3 |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
      |                                           ^^^^^^^^^^^^^^
    5 |               data: bytes, optional: int | str, text: int | float | None,
    6 |               point: Point) -> None:
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
     --> finance.py:4:65
      |
    2 |     pass
    3 |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
      |                                                                 ^^^^^
    5 |               data: bytes, optional: int | str, text: int | float | None,
    6 |               point: Point) -> None:
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
     --> finance.py:5:21
      |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
    5 |               data: bytes, optional: int | str, text: int | float | None,
      |                     ^^^^^
    6 |               point: Point) -> None:
    7 |     return None
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
     --> finance.py:5:38
      |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
    5 |               data: bytes, optional: int | str, text: int | float | None,
      |                                      ^^^^^^^^^
    6 |               point: Point) -> None:
    7 |     return None
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
     --> finance.py:5:55
      |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
    5 |               data: bytes, optional: int | str, text: int | float | None,
      |                                                       ^^^^^^^^^^^^^^^^^^
    6 |               point: Point) -> None:
    7 |     return None
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
     --> finance.py:6:22
      |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
    5 |               data: bytes, optional: int | str, text: int | float | None,
    6 |               point: Point) -> None:
      |                      ^^^^^
    7 |     return None
      |

    error[unsupported-type]: an object in the signature of a library function is not supported yet
     --> finance.py:6:22
      |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
    5 |               data: bytes, optional: int | str, text: int | float | None,
    6 |               point: Point) -> None:
      |                      ^^^^^
    7 |     return None
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
     --> finance.py:6:32
      |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
    5 |               data: bytes, optional: int | str, text: int | float | None,
    6 |               point: Point) -> None:
      |                                ^^^^
    7 |     return None
      |

    info[fallback]: `calculate` needs the interpreter: it has an error
     --> finance.py:4:5
      |
    2 |     pass
    3 |
    4 | def calculate(values: list[int], mapping: dict[str, int], pair: tuple,
      |     ^^^^^^^^^
    5 |               data: bytes, optional: int | str, text: int | float | None,
    6 |               point: Point) -> None:
      |
    ");
}

#[test]
fn header() {
    let dir = support::test_dir();
    Program::fixture("c_abi", "finance.py").write(&dir);
    support::stdout(support::ferropy(&dir).args(["check", "--c-abi", "finance.py"]));
    let header = fs::read_to_string(dir.join(".ferropy/finance.c-abi/finance.h")).unwrap();
    insta::assert_snapshot!(header);
}
