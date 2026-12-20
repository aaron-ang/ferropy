use std::{
    fs,
    path::{Path, PathBuf},
};

use cc::Build;

use super::process;

pub fn compile_c_client(dir: &Path, source: &Path, library: &str) -> PathBuf {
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
