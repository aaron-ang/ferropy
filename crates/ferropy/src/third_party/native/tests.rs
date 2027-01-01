use std::fs;

use object::{
    macho,
    write::{StandardSection, Symbol, SymbolSection},
};

use super::*;
use crate::testing;

fn target(free_threaded: bool) -> Target {
    let tag = if free_threaded { "314t" } else { "314" };
    Target {
        suffixes: [
            format!(".cpython-{tag}-x86_64-linux-gnu.so"),
            ABI3.to_owned(),
            ".so".to_owned(),
        ]
        .to_vec(),
        internal: HashSet::new(),
        free_threaded,
        markers: testing::markers(),
        hooks: &["PyInit_"],
        format: BinaryFormat::Elf,
        architecture: Architecture::X86_64,
        exports: HashMap::from([(String::new(), HashSet::from(["PyLong_FromLong".into()]))]),
        present: HashSet::from(["libc.so.6".into()]),
    }
}

fn object(format: BinaryFormat, architecture: Architecture) -> Vec<u8> {
    let mut object = object::write::Object::new(format, architecture, object::Endianness::Little);
    object.add_file_symbol(b"fast.c".to_vec());
    object.write().unwrap()
}

fn found(target: &Target, directory: &Path, stem: &str) -> Option<String> {
    match target.find(directory, stem).unwrap()? {
        Extension::Loads(path) => Some(
            path.strip_prefix(directory)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/"),
        ),
        Extension::Refused(reason) => Some(format!("refused {reason}")),
    }
}

#[test]
fn finds_extension_modules_as_cpython_does() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for file in [
        "fast.py",
        "fast.abi3.so",
        "fast.cpython-314-x86_64-linux-gnu.so",
        "other.cpython-313-x86_64-linux-gnu.so",
        "plain.so",
        "stable.abi3.so",
        "pkg/__init__.abi3.so",
        "pkg.cpython-314-x86_64-linux-gnu.so",
        "source/__init__.py",
        "source.so",
        "namespace/data.txt",
        "namespace.so",
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    // CPython takes only files as modules and as a package's `__init__`.
    for directory in [
        "folder.cpython-314-x86_64-linux-gnu.so",
        "hollow/__init__.py",
    ] {
        fs::create_dir_all(root.join(directory)).unwrap();
    }
    fs::write(root.join("hollow.so"), "").unwrap();
    let gil = target(false);
    let found = |stem| found(&gil, root, stem);
    assert_eq!(
        found("fast").as_deref(),
        Some("fast.cpython-314-x86_64-linux-gnu.so")
    );
    assert_eq!(found("other"), None);
    assert_eq!(found("plain").as_deref(), Some("plain.so"));
    assert_eq!(found("pkg").as_deref(), Some("pkg/__init__.abi3.so"));
    assert_eq!(found("source"), None);
    assert_eq!(found("namespace").as_deref(), Some("namespace.so"));
    assert_eq!(found("folder"), None);
    assert_eq!(found("hollow").as_deref(), Some("hollow.so"));

    let free = target(true);
    assert_eq!(
        tests::found(&free, root, "stable").as_deref(),
        Some(
            "refused `stable.abi3.so`, a compiled extension module for the stable ABI, \
             which free-threaded CPython cannot run"
        )
    );
}

#[test]
fn names_the_functions_that_initialize_modules() {
    let mut target = target(false);
    assert_eq!(
        target.initializers("pkg/fast.cpython-314-x86_64-linux-gnu.so"),
        Some(vec!["PyInit_fast".to_owned()])
    );
    assert_eq!(
        target.initializers("pkg/__init__.abi3.so"),
        Some(vec!["PyInit_pkg".to_owned()])
    );
    assert_eq!(target.initializers("caf\u{e9}.so"), None);
    assert_eq!(hooks(PythonVersion::from((3, 14))), ["PyInit_"]);
    target.hooks = hooks(PythonVersion::from((3, 15)));
    assert_eq!(
        target.initializers("fast.so"),
        Some(vec![
            "PyModExport_fast".to_owned(),
            "PyInit_fast".to_owned()
        ])
    );
}

#[test]
fn refuses_extension_modules_for_another_platform() {
    let dir = tempfile::tempdir().unwrap();
    let target = target(false);
    for (format, architecture) in [
        (BinaryFormat::Elf, Architecture::Aarch64),
        (BinaryFormat::MachO, Architecture::X86_64),
        (BinaryFormat::Coff, Architecture::X86_64),
    ] {
        let path = dir.path().join("fast.so");
        fs::write(&path, object(format, architecture)).unwrap();
        assert_eq!(
            target
                .check(&path, "fast.so", dir.path(), &HashSet::new())
                .unwrap()
                .as_deref(),
            Some("`fast.so`, a compiled extension module for another platform"),
            "{format:?} {architecture:?}"
        );
    }
    let path = dir.path().join("text.so");
    fs::write(&path, "not a library").unwrap();
    assert_eq!(
        target
            .check(&path, "text.so", dir.path(), &HashSet::new())
            .unwrap()
            .as_deref(),
        Some("`text.so`, which has an extension module's name but is no shared library")
    );
}

#[test]
fn finds_the_libraries_every_system_has() {
    let mut target = target(false);
    assert!(target.is_present("libc.so.6"));
    assert!(target.is_present("libz.so.1"));
    assert!(!target.is_present("libssl.so.3"));
    target.format = BinaryFormat::MachO;
    assert!(target.is_present("/usr/lib/libSystem.B.dylib"));
    assert!(!target.is_present("@rpath/libssl.3.dylib"));
    target.format = BinaryFormat::Pe;
    target.present = HashSet::from(["python314.dll".into(), "python3.dll".into()]);
    assert!(target.is_present("KERNEL32.dll"));
    assert!(target.is_present("MSVCP140.dll"));
    assert!(target.is_present("python3.dll"));
    // A library can import another release's DLL, which no binary ships.
    assert!(!target.is_present("python313.dll"));
    assert!(target.is_present("api-ms-win-crt-runtime-l1-1-0.dll"));
    assert!(!target.is_present("libssl-3-x64.dll"));
}

#[test]
fn finds_the_c_api_a_module_needs() {
    use object::write::{Symbol, SymbolSection};
    use object::{SymbolFlags, SymbolKind, SymbolScope};

    let mut target = target(false);
    target.format = BinaryFormat::MachO;
    target.architecture = Architecture::Aarch64;
    target.exports = HashMap::from([(
        String::new(),
        HashSet::from(["_PyLong_FromLong".to_owned()]),
    )]);
    let mut object = object::write::Object::new(
        BinaryFormat::MachO,
        Architecture::Aarch64,
        object::Endianness::Little,
    );
    for (name, weak) in [
        ("PyLong_FromLong", false),
        ("PyMissing", false),
        ("_PyMissing", false),
        ("PyWeak", true),
        ("malloc", false),
    ] {
        object.add_symbol(Symbol {
            name: name.as_bytes().to_vec(),
            value: 0,
            size: 0,
            kind: SymbolKind::Text,
            scope: SymbolScope::Dynamic,
            weak,
            section: SymbolSection::Undefined,
            flags: SymbolFlags::None,
        });
    }
    let data = object.write().unwrap();
    let mut missing = target.unexported(&File::parse(&*data).unwrap()).unwrap();
    missing.sort();
    assert_eq!(missing, ["_PyMissing", "__PyMissing"]);
}

// A universal file: its header, then each slice at a 4096-byte boundary, all
// big-endian.
fn universal(slices: &[(macho::CpuType, Vec<u8>); 2]) -> Vec<u8> {
    let mut data = [macho::FAT_MAGIC, 2].map(u32::to_be_bytes).concat();
    let mut offset = 4096;
    for (cpu, slice) in slices {
        let size = u32::try_from(slice.len()).unwrap();
        data.extend([cpu.0, 0, offset, size, 12].map(u32::to_be_bytes).concat());
        offset += size.next_multiple_of(4096);
    }
    for (_, slice) in slices {
        data.resize(data.len().next_multiple_of(4096), 0);
        data.extend(slice);
    }
    data
}

#[test]
fn tells_extension_modules_by_the_function_that_initializes_them() {
    let library = |symbol: &str| {
        [
            (macho::CPU_TYPE_X86_64, Architecture::X86_64),
            (macho::CPU_TYPE_ARM64, Architecture::Aarch64),
        ]
        .map(|(cpu, architecture)| {
            let mut object = object::write::Object::new(
                BinaryFormat::MachO,
                architecture,
                object::Endianness::Little,
            );
            let section = object.section_id(StandardSection::Text);
            object.add_symbol(Symbol {
                name: symbol.into(),
                value: 0,
                size: 0,
                kind: object::SymbolKind::Text,
                scope: object::SymbolScope::Dynamic,
                weak: false,
                section: SymbolSection::Section(section),
                flags: object::SymbolFlags::None,
            });
            (cpu, object.write().unwrap())
        })
    };
    for (name, symbol, expected) in [
        ("pkg/fast.cpython-314-darwin.so", "PyInit_fast", true),
        ("pkg/fast.abi3.so", "PyModExport_fast", true),
        ("pkg/__init__.so", "PyInit_pkg", true),
        ("pkg/caf\u{e9}.so", "PyInitU_caf_dma", true),
        ("pkg/\u{fc}.so", "PyInitU_tda", true),
        ("pkg/r\u{e9}sum\u{e9}.bin", "PyInitU_caf_dma", false),
        // CPython's library initializes its own modules.
        ("pkg/libpython3.14.dylib", "PyInit__ast", false),
        ("pkg/libfast.dylib", "fast", false),
    ] {
        let slices = library(symbol);
        assert_eq!(is_extension(name, &slices[0].1), expected, "{name}");
        assert_eq!(is_extension(name, &universal(&slices)), expected, "{name}");
    }
    assert!(!is_extension("pkg/data.so", b"text"));
}

#[test]
fn reads_the_slice_of_a_universal_file_for_the_target() {
    let slices = [
        (
            macho::CPU_TYPE_X86_64,
            object(BinaryFormat::MachO, Architecture::X86_64),
        ),
        (
            macho::CPU_TYPE_ARM64,
            object(BinaryFormat::MachO, Architecture::Aarch64),
        ),
    ];
    let data = universal(&slices);
    let mut target = target(false);
    target.format = BinaryFormat::MachO;
    for (architecture, (_, slice)) in [Architecture::X86_64, Architecture::Aarch64]
        .into_iter()
        .zip(&slices)
    {
        target.architecture = architecture;
        assert_eq!(
            target.slice(Path::new("fast.so"), &data).unwrap(),
            Some(&slice[..])
        );
    }
    target.architecture = Architecture::PowerPc64;
    assert_eq!(target.slice(Path::new("fast.so"), &data).unwrap(), None);
}

#[test]
fn tells_the_dlls_of_cpython_builds() {
    for name in [
        "python3.dll",
        "python314.dll",
        "python314t.dll",
        "python314_d.dll",
    ] {
        assert!(is_python(name), "{name}");
    }
    for name in [
        "python.dll",
        "pythoncom314.dll",
        "python3.lib",
        "pywintypes314.dll",
    ] {
        assert!(!is_python(name), "{name}");
    }
}
