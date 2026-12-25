use std::{
    fs,
    path::{Path, PathBuf},
};

use cc::{Build, Tool};

use super::process;

fn compiler(dir: &Path) -> Tool {
    let host = rustc_version::version_meta().unwrap().host;
    Build::new()
        .host(&host)
        .target(&host)
        .opt_level(0)
        .debug(false)
        .out_dir(dir)
        .cargo_metadata(false)
        .try_get_compiler()
        .unwrap()
}

pub fn check_cpp_header(dir: &Path, header: &str) {
    let source = dir.join("header.cpp");
    fs::write(&source, format!("#include \"{header}\"\n")).unwrap();
    let compiler = compiler(dir);
    let mut command = compiler.to_command();
    command.current_dir(dir);
    if compiler.is_like_msvc() {
        command.args(["/nologo", "/TP", "/std:c++17", "/W4", "/WX", "/Zs"]);
    } else {
        command.args([
            "-x",
            "c++",
            "-std=c++17",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pedantic",
            "-fsyntax-only",
        ]);
    }
    process::stdout(command.arg(source));
}

pub fn compile_c_client(dir: &Path, source: &Path, library: &str) -> PathBuf {
    let compiler = compiler(dir);
    let executable = dir.join(process::exe("client"));
    let mut command = compiler.to_command();
    command.current_dir(dir).arg(source);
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
            .arg(format!("-l{library}"))
            .arg(if cfg!(target_os = "macos") {
                "-Wl,-rpath,@loader_path"
            } else {
                "-Wl,-rpath,$ORIGIN"
            });
    }
    process::stdout(&mut command);
    executable
}
