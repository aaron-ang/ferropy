//! Compile the distribution's LLVM bitcode once, before the host and
//! individual programs link their own copies of the interpreter.

use std::{
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    process::Command,
};

/// Ferropy holds the distribution's build lock until both links finish.
/// Cargo also runs this script outside ferropy, without a shared cache.
pub(super) fn object(
    gcc_ld: &Path,
    objects: &[PathBuf],
    library: &Path,
    elf: bool,
) -> Option<PathBuf> {
    let dir = PathBuf::from(env::var_os("FERROPY_PRELINK_DIR")?);
    let linker = gcc_ld.join(if elf { "ld.lld" } else { "ld64.lld" });
    let version = Command::new(&linker).arg("--version").output().unwrap();
    let mut key = DefaultHasher::new();
    version.stdout.hash(&mut key);
    include_str!("build.rs").hash(&mut key);
    include_str!("prelink.rs").hash(&mut key);
    let cached = dir.join(format!("cpython-{:016x}.o", key.finish()));
    if !cached.is_file() {
        let scratch = tempfile::tempdir_in(dir).unwrap();
        let mut command = Command::new(linker);
        let result = if elf {
            let output = scratch.path().join("python.o");
            command
                .arg("-r")
                .arg("-o")
                .arg(&output)
                .args(objects)
                .arg("--whole-archive")
                .arg(library)
                .arg("--no-whole-archive");
            run(&mut command).map(|()| output)
        } else {
            macho(&mut command, scratch.path(), objects, library)
        };
        let input = match result {
            Ok(input) => input,
            Err(error) => {
                println!(
                    "cargo::warning=Cannot prelink CPython ({error}). Linking its bitcode directly."
                );
                return None;
            }
        };
        // Debug sections dominate the object. A toolchain without objcopy
        // can still reuse the unstripped object. Publish only complete files.
        let stripped = scratch.path().join("stripped.o");
        let status = Command::new(gcc_ld.join("../rust-objcopy"))
            .arg("--strip-debug")
            .arg(&input)
            .arg(&stripped)
            .status();
        let object = if status.is_ok_and(|s| s.success()) {
            stripped
        } else {
            input
        };
        fs::rename(object, &cached).unwrap();
    }
    println!("cargo::rerun-if-changed={}", cached.display());
    Some(cached)
}

// ld64.lld lacks ELF's relocatable link. Preserve every external definition
// during a temporary dylib link and take the native object from its LTO
// output. The final executable resolves the system and third-party symbols.
fn macho(
    command: &mut Command,
    dir: &Path,
    objects: &[PathBuf],
    library: &Path,
) -> io::Result<PathBuf> {
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let arch = if arch == "aarch64" { "arm64" } else { &arch };
    let target = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap();
    let lto = dir.join("lto");
    run(command
        .args([
            "-arch",
            arch,
            "-platform_version",
            "macos",
            &target,
            &target,
            "-dylib",
            "-undefined",
            "dynamic_lookup",
            "-export_dynamic",
            "-object_path_lto",
        ])
        .arg(&lto)
        .arg("-all_load")
        .args(objects)
        .arg(library)
        .arg("-o")
        .arg(dir.join("python.dylib")))?;
    let mut files = fs::read_dir(lto)?;
    match (files.next(), files.next()) {
        (Some(file), None) => Ok(file?.path()),
        _ => Err(io::Error::other("expected a single LTO object")),
    }
}

fn run(command: &mut Command) -> io::Result<()> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    Ok(())
}
