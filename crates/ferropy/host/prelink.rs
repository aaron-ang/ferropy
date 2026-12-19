//! Compile the distribution's LLVM bitcode once, before the host and
//! individual programs link their own copies of the interpreter.

use std::{
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read as _},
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
    match cached_object(&dir, gcc_ld, objects, library, elf) {
        Ok(object) => object,
        Err(error) => {
            println!(
                "cargo::warning=Cannot prelink CPython ({error}). Linking its bitcode directly."
            );
            None
        }
    }
}

// Cache access and linker discovery are optional too. If either fails,
// let the original link report any problems with the actual inputs.
fn cached_object(
    dir: &Path,
    gcc_ld: &Path,
    objects: &[PathBuf],
    library: &Path,
    elf: bool,
) -> io::Result<Option<PathBuf>> {
    let linker = gcc_ld.join(if elf { "ld.lld" } else { "ld64.lld" });
    let version = Command::new(&linker).arg("--version").output()?;
    if !version.status.success() {
        return Err(io::Error::other(format!(
            "cannot identify {}",
            linker.display()
        )));
    }
    let key = cache_key(&version.stdout, objects, library)?;
    let cached = dir.join(format!("cpython-{key:016x}.o"));
    let failed = cached.with_extension("failed");
    if failed.is_file() {
        println!("cargo::rerun-if-changed={}", failed.display());
        return Ok(None);
    }
    if !cached.is_file() {
        let scratch = tempfile::tempdir_in(dir)?;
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
                // A linker that cannot produce one object would otherwise
                // repeat the same expensive attempt for every program.
                fs::write(&failed, error.to_string()).map_err(|cause| {
                    io::Error::other(format!(
                        "{error}; cannot record failure in {}: {cause}",
                        failed.display()
                    ))
                })?;
                println!("cargo::rerun-if-changed={}", failed.display());
                println!(
                    "cargo::warning=Cannot prelink CPython ({error}). Linking its bitcode directly. Remove {} to retry.",
                    failed.display()
                );
                return Ok(None);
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
        fs::rename(object, &cached)?;
    }
    println!("cargo::rerun-if-changed={}", cached.display());
    Ok(Some(cached))
}

// The parent directory identifies the distribution. Re-extraction can
// replace objects without changing its name, so track the inputs too.
fn cache_key(version: &[u8], objects: &[PathBuf], library: &Path) -> io::Result<u64> {
    let mut key = DefaultHasher::new();
    version.hash(&mut key);
    include_str!("build.rs").hash(&mut key);
    include_str!("prelink.rs").hash(&mut key);
    env::var_os("CARGO_CFG_TARGET_ARCH").hash(&mut key);
    println!("cargo::rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    env::var_os("MACOSX_DEPLOYMENT_TARGET").hash(&mut key);
    for input in objects.iter().map(PathBuf::as_path).chain([library]) {
        println!("cargo::rerun-if-changed={}", input.display());
        let metadata = fs::metadata(input)?;
        input.hash(&mut key);
        metadata.len().hash(&mut key);
        metadata.modified()?.hash(&mut key);
    }
    Ok(key.finish())
}

/// Mach-O's saved LTO object contains only bitcode inputs. Keep standalone
/// native objects on the final link line as well.
pub(super) fn is_macho(path: &Path) -> bool {
    let mut header = [0; 16];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    matches!(
        object::FileKind::parse(&header[..]),
        Ok(object::FileKind::MachO32
            | object::FileKind::MachO64
            | object::FileKind::MachOFat32
            | object::FileKind::MachOFat64)
    )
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
    let arch = env::var("CARGO_CFG_TARGET_ARCH").map_err(io::Error::other)?;
    let arch = if arch == "aarch64" { "arm64" } else { &arch };
    let target = env::var("MACOSX_DEPLOYMENT_TARGET").map_err(io::Error::other)?;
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
