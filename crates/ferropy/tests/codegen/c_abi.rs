use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use cc::Build;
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
    let client = compile_client(&dir);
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
             and its module state belongs to that thread\n"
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

fn compile_client(dir: &Path) -> PathBuf {
    let host = rustc_version::version_meta().unwrap().host;
    let compiler = Build::new()
        .host(&host)
        .target(&host)
        .opt_level(0)
        .debug(false)
        .out_dir(dir)
        .cargo_metadata(false)
        .try_get_compiler()
        .unwrap();
    let executable = dir.join(support::exe("client"));
    let mut command = compiler.to_command();
    command
        .current_dir(dir)
        .arg(support::fixture("c_abi/client.c"));
    if compiler.is_like_msvc() {
        command
            .args(["/nologo", "/std:c11", "/W4", "/WX", "/UNDEBUG"])
            .arg(format!("/I{}", dir.display()))
            .arg(format!("/Fe:{}", executable.display()));
    } else {
        command
            .args([
                "-std=c11",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-pedantic",
                "-UNDEBUG",
            ])
            .arg("-I")
            .arg(dir)
            .arg("-o")
            .arg(&executable);
        if !cfg!(windows) {
            command.arg("-pthread");
        }
    }
    if cfg!(windows) {
        let import = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.extension()
                    .is_some_and(|ext| ext == "lib" || ext == "a")
            })
            .expect("a Windows C client needs the generated DLL import library");
        command.arg(import);
    } else {
        command
            .arg("-L")
            .arg(dir)
            .arg("-lfinance")
            .arg(if cfg!(target_os = "macos") {
                "-Wl,-rpath,@loader_path"
            } else {
                "-Wl,-rpath,$ORIGIN"
            });
    }
    support::stdout(&mut command);
    executable
}

#[test]
fn panic_and_pointer_boundaries() {
    let dir = support::test_dir();
    let executable = dir.join(support::exe("boundaries"));
    support::stdout(
        Command::new("rustc")
            .args(native::runtime_args())
            .args(["--test", "-Cpanic=unwind"])
            .arg(support::fixture("c_abi/boundary.rs"))
            .arg("-o")
            .arg(&executable)
            .env(
                "FERROPY_ABI_SUPPORT",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("src/codegen/c_abi/support.rs.in"),
            ),
    );
    let output = Command::new(executable).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn unsupported_signatures_are_rejected_before_writing() {
    let error = support::rejection(
        Program::from([(
            "finance.py",
            indoc! {"
                def calculate(value: int, text: str) -> int:
                    return value
            "},
        )]),
        &["--c-abi"],
    );
    insta::assert_snapshot!(error, @r"
    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `float` or `bool` is not supported
     --> finance.py:1:22
      |
    1 | def calculate(value: int, text: str) -> int:
      |                      ^^^
    2 |     return value
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `float` or `bool` is not supported
     --> finance.py:1:33
      |
    1 | def calculate(value: int, text: str) -> int:
      |                                 ^^^
    2 |     return value
      |

    error[unsupported-syntax]: a C ABI signature with annotations other than builtin `float` or `bool` is not supported
     --> finance.py:1:41
      |
    1 | def calculate(value: int, text: str) -> int:
      |                                         ^^^
    2 |     return value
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
