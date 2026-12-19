//! Link the host against a python-build-standalone distribution.
//!
//! `FERROPY_PYTHON_DIST` names the distribution's extracted `python`
//! directory. The build links its static libpython and the extension modules
//! that libpython does not already contain, and registers those modules with
//! `CPython`'s table of built-in modules. It exports the C API that the
//! distribution's own `python` exports, so extension modules that the
//! program loads from files bind to the interpreter in the host. A
//! distribution without a static libpython, as on Windows, links the shared
//! one through `PyO3` instead.
//! Without `FERROPY_PYTHON_DIST`, the host only type-checks, as in ferropy's
//! own workspace.

mod prelink;

use std::{
    collections::HashSet,
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use object::{NameOrOrdinal, Object as _};
use serde_json::Value;

// Extensions that need libraries the static build cannot provide alone.
const SKIPPED: &[&str] = &["_tkinter"];

fn main() {
    println!("cargo::rerun-if-env-changed=FERROPY_PYTHON_DIST");
    println!("cargo::rerun-if-env-changed=FERROPY_PRELINK_DIR");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let Some(dist) = env::var_os("FERROPY_PYTHON_DIST").map(PathBuf::from) else {
        fs::write(out.join("inittab.rs"), inittab(&[])).unwrap();
        return;
    };
    println!(
        "cargo::rerun-if-changed={}",
        dist.join("PYTHON.json").display()
    );
    let metadata: Value =
        serde_json::from_str(&fs::read_to_string(dist.join("PYTHON.json")).unwrap()).unwrap();
    let info = &metadata["build_info"];
    // A shared libpython registers its own built-in modules.
    if !info["core"]["static_lib"].is_string() {
        fs::write(out.join("inittab.rs"), inittab(&[])).unwrap();
        return;
    }
    // `build_info` names the default build's libpython even in a
    // free-threaded build, so take the configuration directory and library
    // name that sysconfig reports.
    let config_dir = dist.join(metadata["python_stdlib_platform_config"].as_str().unwrap());
    let static_lib = config_dir.join(metadata["python_config_vars"]["LIBRARY"].as_str().unwrap());
    let config = config_dir.join("config.c");
    println!("cargo::rerun-if-changed={}", config.display());
    let core = core_modules(&fs::read_to_string(config).unwrap());

    let mut link = Link::default();
    link.libraries(&dist, &info["core"]["links"]);
    let mut modules = Vec::new();
    let mut extensions: Vec<_> = info["extensions"].as_object().unwrap().iter().collect();
    extensions.sort_by_key(|(name, _)| *name);
    for (name, variants) in extensions {
        let extension = &variants[0];
        let init = extension["init_fn"].as_str().unwrap_or_default();
        if SKIPPED.contains(&name.as_str()) {
            continue;
        }
        link.libraries(&dist, &extension["links"]);
        if extension["in_core"].as_bool() == Some(true) || core.contains(init) {
            continue;
        }
        for object in extension["objs"].as_array().into_iter().flatten() {
            link.object(dist.join(object.as_str().unwrap()));
        }
        modules.push((name.clone(), init.to_owned()));
    }
    // The hash modules share HACL* objects that no extension lists.
    let hacl = dist.join("build/Modules/_hacl");
    if let Ok(entries) = fs::read_dir(&hacl) {
        println!("cargo::rerun-if-changed={}", hacl.display());
        let mut objects: Vec<_> = entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "o"))
            .collect();
        objects.sort();
        for object in objects {
            link.object(object);
        }
    }
    // CPython's objects call compiler-rt's availability checks, which the
    // macOS build ships beside them.
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        let compiler_rt = dist.join("build/lib/libclang_rt.osx.a");
        assert!(compiler_rt.is_file(), "missing {}", compiler_rt.display());
        link.archives.push(compiler_rt);
    }
    let exports = exports(&dist, &metadata, &out);
    link.emit(&static_lib, &exports);
    fs::write(out.join("inittab.rs"), inittab(&modules)).unwrap();
}

// Write the symbols that the distribution's `python` executable exports to
// a file in `OUT_DIR`, one per line as Mach-O linkers read them and as an
// ELF dynamic list, and return its path. Extension modules link no
// libpython and look these symbols up in the executable that loads them.
// Exporting this set, rather than every symbol, leaves the static copies of
// OpenSSL, libffi and the rest hidden, as in the distribution, so they
// cannot replace libraries that the modules bring.
fn exports(dist: &Path, metadata: &Value, out: &Path) -> PathBuf {
    let executable = dist.join(metadata["python_exe"].as_str().unwrap());
    println!("cargo::rerun-if-changed={}", executable.display());
    let data = fs::read(&executable).unwrap();
    let file = object::File::parse(&*data).unwrap();
    let mut names: Vec<String> = file
        .exports()
        .unwrap()
        .filter_map(|export| match export.unwrap().name() {
            NameOrOrdinal::Name(name) => Some(String::from_utf8(name.to_vec()).unwrap()),
            NameOrOrdinal::Ordinal(_) => None,
        })
        .collect();
    names.sort();
    names.dedup();
    let list = if env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        names.iter().fold(String::new(), |mut list, name| {
            writeln!(list, "{name}").unwrap();
            list
        })
    } else {
        let mut list = String::from("{\n");
        for name in &names {
            writeln!(list, "  {name};").unwrap();
        }
        list.push_str("};\n");
        list
    };
    let path = out.join("python.exports");
    fs::write(&path, list).unwrap();
    path
}

// The modules libpython's own table already registers.
fn core_modules(config: &str) -> HashSet<String> {
    config
        .lines()
        .filter_map(|line| line.strip_prefix("extern PyObject* "))
        .filter_map(|line| line.strip_suffix("(void);"))
        .map(str::to_owned)
        .collect()
}

#[derive(Default)]
struct Link {
    objects: Vec<PathBuf>,
    archives: Vec<PathBuf>,
    system: Vec<String>,
    frameworks: Vec<String>,
}

impl Link {
    fn object(&mut self, path: PathBuf) {
        if !self.objects.contains(&path) {
            self.objects.push(path);
        }
    }

    fn libraries(&mut self, dist: &Path, links: &Value) {
        for link in links.as_array().into_iter().flatten() {
            if let Some(path) = link["path_static"].as_str() {
                let path = dist.join(path);
                if !self.archives.contains(&path) {
                    self.archives.push(path);
                }
            } else if let Some(name) = link["name"].as_str() {
                let names = if link["framework"].as_bool() == Some(true) {
                    &mut self.frameworks
                } else {
                    &mut self.system
                };
                if !names.iter().any(|known| known == name) {
                    names.push(name.to_owned());
                }
            }
        }
    }

    // CPython's objects are LLVM bitcode, which only an LLVM as new as the
    // one that wrote them links: Rust's lld, behind its `gcc-ld` wrappers.
    // Apple's linker reads bitcode through Xcode's older LLVM.
    fn emit(&self, libpython: &Path, exports: &Path) {
        let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
        assert!(
            ["linux", "macos"].contains(&os.as_str()),
            "the embedded interpreter cannot link CPython statically on {os}"
        );
        let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let sysroot = Command::new(rustc)
            .args(["--print", "sysroot"])
            .output()
            .unwrap();
        let sysroot = PathBuf::from(String::from_utf8(sysroot.stdout).unwrap().trim());
        let host = env::var("HOST").unwrap();
        let gcc_ld = sysroot.join("lib/rustlib").join(host).join("bin/gcc-ld");
        // Mach-O linkers search archives in any order, so only ELF needs a
        // group for the archives that refer to each other.
        let elf = os == "linux";
        if elf {
            println!("cargo::rustc-link-arg=-B{}", gcc_ld.display());
            println!("cargo::rustc-link-arg=-fuse-ld=lld");
            println!(
                "cargo::rustc-link-arg=-Wl,--dynamic-list={}",
                exports.display()
            );
        } else {
            println!(
                "cargo::rustc-link-arg=--ld-path={}",
                gcc_ld.join("ld64.lld").display()
            );
            println!(
                "cargo::rustc-link-arg=-Wl,-exported_symbols_list,{}",
                exports.display()
            );
        }
        let prelinked = prelink::object(&gcc_ld, &self.objects, libpython, elf);
        if let Some(object) = &prelinked {
            println!("cargo::rustc-link-arg={}", object.display());
        }
        for object in &self.objects {
            if prelinked.is_none() || (!elf && prelink::is_macho(object)) {
                println!("cargo::rustc-link-arg={}", object.display());
            }
        }
        if elf {
            println!("cargo::rustc-link-arg=-Wl,--start-group");
        }
        // Mach-O's saved LTO output omits native archive members such as
        // the 3.15 assembly trampoline. Search the archive after the object
        // so the linker extracts only members still needed.
        if !elf || prelinked.is_none() {
            println!("cargo::rustc-link-arg={}", libpython.display());
        }
        for archive in &self.archives {
            println!("cargo::rustc-link-arg={}", archive.display());
        }
        if elf {
            println!("cargo::rustc-link-arg=-Wl,--end-group");
        }
        for name in self.system.iter().map(String::as_str).chain(["m"]) {
            println!("cargo::rustc-link-arg=-l{name}");
        }
        for name in &self.frameworks {
            println!("cargo::rustc-link-lib=framework={name}");
        }
    }
}

fn inittab(modules: &[(String, String)]) -> String {
    let mut code = String::from("unsafe extern \"C\" {\n");
    for (_, init) in modules {
        writeln!(code, "    fn {init}() -> *mut PyObject;").unwrap();
    }
    code.push_str(
        "}\n\npub(crate) const INITTAB: &[(&CStr, unsafe extern \"C\" fn() -> *mut PyObject)] = &[\n",
    );
    for (name, init) in modules {
        writeln!(code, "    (c{name:?}, {init}),").unwrap();
    }
    code.push_str("];\n");
    code
}
