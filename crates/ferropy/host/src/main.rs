//! The host for programs that run in the embedded `CPython` interpreter.
//!
//! ferropy appends a zip archive to a copy of this binary. The archive holds
//! the program's entry file as `__main__.py`, its other modules, the
//! installed distributions it imports and the standard library. The host
//! starts `CPython` with this binary as its only import path, and on Windows
//! the directory of extension modules beside it. It runs `__main__.py` as
//! `python <file>` runs a script, or runs a
//! `multiprocessing` worker as `python -c` does.

#![allow(unsafe_code)]

mod inittab;
mod worker;

#[cfg(windows)]
use std::path::Path;
use std::{
    env,
    ffi::{CStr, CString, c_int},
    mem::MaybeUninit,
    path::MAIN_SEPARATOR,
    process::{self, ExitCode},
    ptr,
};
#[cfg(unix)]
use std::{ffi::c_char, fs};

use pyo3::ffi;

fn main() -> ExitCode {
    // Linux resolves the binary's symlinks and macOS does not, so resolve
    // them on both. Windows would return a verbatim `\\?\` path.
    let exe = env::current_exe();
    #[cfg(unix)]
    let exe = exe.and_then(fs::canonicalize);
    let Ok(exe) = exe else {
        eprintln!("Fatal Python error: cannot find the program's executable");
        return ExitCode::from(1);
    };
    let Some(exe) = exe.to_str().map(str::to_owned) else {
        eprintln!("Fatal Python error: the executable's path is not UTF-8");
        return ExitCode::from(1);
    };
    let args = argv();
    // SAFETY: the interpreter is configured and started once, on this thread,
    // before any other call into it or any other thread.
    unsafe {
        let worker = worker::take_token(&exe) && worker::is_command(&args);
        initialize(&exe, &args, worker);
        if worker {
            process::exit(ffi::Py_RunMain());
        }
        let status = run(&exe);
        if ffi::Py_FinalizeEx() < 0 {
            return ExitCode::from(120);
        }
        match status {
            Status::Exit(code) => ExitCode::from(code),
            Status::Interrupted => interrupted(),
        }
    }
}

enum Status {
    Exit(u8),
    Interrupted,
}

unsafe fn check(status: ffi::PyStatus) {
    unsafe {
        if ffi::PyStatus_Exception(status) != 0 {
            ffi::Py_ExitStatusException(status);
        }
    }
}

// Configure CPython as `python <file>` does, except that imports come only
// from the archive in this binary and never from site-packages. A worker's
// arguments go to CPython, which parses them as `python` does.
unsafe fn initialize(exe: &str, args: &[CString], worker: bool) {
    unsafe {
        for (name, init) in inittab::INITTAB {
            assert_eq!(ffi::PyImport_AppendInittab(name.as_ptr(), Some(*init)), 0);
        }
        let mut config = MaybeUninit::<ffi::PyConfig>::uninit();
        ffi::PyConfig_InitPythonConfig(config.as_mut_ptr());
        let mut config = config.assume_init();
        config.parse_argv = c_int::from(worker);
        config.user_site_directory = 0;
        set_argv(&raw mut config, args);
        // `python` takes paths as bytes on Unix and as UTF-16 on Windows.
        #[cfg(unix)]
        let archive = CString::new(exe).unwrap_or_default();
        #[cfg(windows)]
        let archive = wide(exe);
        let config_ptr = &raw mut config;
        #[cfg(unix)]
        let set = |field| ffi::PyConfig_SetBytesString(config_ptr, field, archive.as_ptr());
        #[cfg(windows)]
        let set = |field| ffi::PyConfig_SetString(config_ptr, field, archive.as_ptr());
        // The prefixes name the archive, a file, so no stdlib or
        // site-packages directory is found. `home` stops the search for
        // ._pth and build files beside the binary.
        for field in [
            &raw mut config.executable,
            &raw mut config.home,
            &raw mut config.prefix,
            &raw mut config.exec_prefix,
            &raw mut config.base_prefix,
            &raw mut config.base_exec_prefix,
        ] {
            check(set(field));
        }
        let paths = &raw mut config.module_search_paths;
        #[cfg(unix)]
        {
            let wide = ffi::Py_DecodeLocale(archive.as_ptr(), ptr::null_mut());
            check(ffi::PyWideStringList_Append(paths, wide));
            ffi::PyMem_RawFree(wide.cast());
        }
        #[cfg(windows)]
        {
            check(ffi::PyWideStringList_Append(paths, archive.as_ptr()));
            // Windows loads extension modules only from files, which ferropy
            // places in a directory beside the binary.
            if let Some(name) = option_env!("FERROPY_EXTENSIONS")
                && let Some(dir) = Path::new(exe).parent()
            {
                let dir = wide(&dir.join(name).to_string_lossy());
                check(ffi::PyWideStringList_Append(paths, dir.as_ptr()));
            }
        }
        config.module_search_paths_set = 1;
        // Reading parses a worker's flags, among them `-S`.
        check(ffi::PyConfig_Read(&raw mut config));
        let import_site = config.site_import != 0;
        config.site_import = 0;
        check(ffi::Py_InitializeFromConfig(&raw const config));
        ffi::PyConfig_Clear(&raw mut config);
        // `os.environ` copied the environment during startup, so only the
        // processes the program starts see the token.
        env::set_var(worker::TOKEN, exe);
        if import_site {
            site(exe);
        }
    }
}

#[cfg(windows)]
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

// getpath and site treat a pyvenv.cfg beside the binary, or one directory
// up, as a virtual environment and add its site-packages. Reset what getpath
// took from one, then run site with an executable inside the archive, where
// no file can be.
unsafe fn site(exe: &str) {
    unsafe {
        let set = |name: &CStr, value: &str| {
            let value = text(value);
            let failed = ffi::PySys_SetObject(name.as_ptr(), value) < 0;
            ffi::Py_DecRef(value);
            if failed {
                ffi::PyErr_Print();
            }
        };
        for name in [c"prefix", c"exec_prefix", c"_base_executable"] {
            set(name, exe);
        }
        set(c"executable", &format!("{exe}{MAIN_SEPARATOR}python"));
        let module = ffi::PyImport_ImportModule(c"site".as_ptr());
        let result = if module.is_null() {
            module
        } else {
            ffi::PyObject_CallMethod(module, c"main".as_ptr(), ptr::null())
        };
        if result.is_null() {
            ffi::PyErr_Print();
        }
        ffi::Py_DecRef(result);
        ffi::Py_DecRef(module);
        set(c"executable", exe);
        imported_site();
    }
}

// Starting without site set `sys.flags.no_site`, which `multiprocessing`
// would pass on to workers as `-S`.
unsafe fn imported_site() {
    unsafe {
        let flags = ffi::PySys_GetObject(c"flags".as_ptr());
        let names = ffi::PyObject_GetAttrString(flags, c"__match_args__".as_ptr());
        let name = text("no_site");
        let index = if names.is_null() {
            -1
        } else {
            ffi::PySequence_Index(names, name)
        };
        ffi::Py_DecRef(name);
        ffi::Py_DecRef(names);
        let zero = ffi::PyLong_FromLong(0);
        if index < 0 || zero.is_null() {
            ffi::PyErr_Print();
            return;
        }
        // SetItem steals the new value and leaves the old one referenced.
        let old = ffi::PyStructSequence_GetItem(flags, index);
        ffi::PyStructSequence_SetItem(flags, index, zero);
        ffi::Py_DecRef(old);
    }
}

#[cfg(unix)]
fn argv() -> Vec<CString> {
    use std::os::unix::ffi::OsStringExt as _;

    env::args_os()
        .map(|arg| CString::new(arg.into_vec()).unwrap_or_default())
        .collect()
}

// Only recognizing a worker reads these, so a lossy conversion is enough.
#[cfg(windows)]
fn argv() -> Vec<CString> {
    env::args_os()
        .map(|arg| CString::new(arg.to_string_lossy().into_owned()).unwrap_or_default())
        .collect()
}

#[cfg(unix)]
unsafe fn set_argv(config: *mut ffi::PyConfig, args: &[CString]) {
    let mut pointers: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
    let count = ffi::Py_ssize_t::try_from(pointers.len()).unwrap_or(0);
    unsafe {
        check(ffi::PyConfig_SetBytesArgv(
            config,
            count,
            pointers.as_mut_ptr(),
        ));
    }
}

#[cfg(windows)]
unsafe fn set_argv(config: *mut ffi::PyConfig, _: &[CString]) {
    use std::os::windows::ffi::OsStrExt as _;

    let args: Vec<Vec<u16>> = env::args_os()
        .map(|arg| arg.encode_wide().chain([0]).collect())
        .collect();
    let mut pointers: Vec<*const u16> = args.iter().map(Vec::as_ptr).collect();
    let count = ffi::Py_ssize_t::try_from(pointers.len()).unwrap_or(0);
    unsafe {
        check(ffi::PyConfig_SetArgv(config, count, pointers.as_mut_ptr()));
    }
}

// The archive's importer is the loader, so tracebacks show source lines.
unsafe fn run(exe: &str) -> Status {
    unsafe {
        let main = ffi::PyImport_AddModule(c"__main__".as_ptr());
        if main.is_null() {
            return failed();
        }
        let globals = ffi::PyModule_GetDict(main);
        let zipimport = ffi::PyImport_ImportModule(c"zipimport".as_ptr());
        if zipimport.is_null() {
            return failed();
        }
        let archive = text(exe);
        let importer =
            ffi::PyObject_CallMethod(zipimport, c"zipimporter".as_ptr(), c"O".as_ptr(), archive);
        ffi::Py_DecRef(zipimport);
        if importer.is_null() {
            return failed();
        }
        let filename = text(&format!("{exe}{MAIN_SEPARATOR}__main__.py"));
        let source =
            ffi::PyObject_CallMethod(importer, c"get_data".as_ptr(), c"O".as_ptr(), filename);
        if source.is_null() {
            return failed();
        }
        if ffi::PyDict_SetItemString(globals, c"__file__".as_ptr(), filename) < 0
            || ffi::PyDict_SetItemString(globals, c"__cached__".as_ptr(), ffi::Py_None()) < 0
            || ffi::PyDict_SetItemString(globals, c"__loader__".as_ptr(), importer) < 0
        {
            return failed();
        }
        let builtins = ffi::PyEval_GetBuiltins();
        let compile = ffi::PyDict_GetItemString(builtins, c"compile".as_ptr());
        let code = ffi::PyObject_CallFunction(
            compile,
            c"OOsii".as_ptr(),
            source,
            filename,
            c"exec".as_ptr(),
            0 as c_int,
            1 as c_int,
        );
        ffi::Py_DecRef(source);
        if code.is_null() {
            return failed();
        }
        let result = ffi::PyEval_EvalCode(code, globals, globals);
        ffi::Py_DecRef(code);
        if result.is_null() {
            return failed();
        }
        ffi::Py_DecRef(result);
        Status::Exit(0)
    }
}

unsafe fn text(value: &str) -> *mut ffi::PyObject {
    unsafe {
        ffi::PyUnicode_DecodeFSDefaultAndSize(
            value.as_ptr().cast(),
            ffi::Py_ssize_t::try_from(value.len()).unwrap_or(0),
        )
    }
}

// `SystemExit` exits from inside `PyErr_Print`, with its own status.
unsafe fn failed() -> Status {
    unsafe {
        let interrupted = ffi::PyErr_ExceptionMatches(ffi::PyExc_KeyboardInterrupt) != 0;
        ffi::PyErr_Print();
        if interrupted {
            Status::Interrupted
        } else {
            Status::Exit(1)
        }
    }
}

// CPython ends a program that `KeyboardInterrupt` stopped with SIGINT, so
// the shell sees the signal.
#[cfg(unix)]
fn interrupted() -> ExitCode {
    unsafe extern "C" {
        fn signal(signum: c_int, handler: usize) -> usize;
        fn raise(signum: c_int) -> c_int;
    }
    const SIGINT: c_int = 2;
    // SAFETY: restoring the default handler and raising the signal ends the
    // process without touching any Rust state.
    unsafe {
        signal(SIGINT, 0);
        raise(SIGINT);
    }
    ExitCode::from(130)
}

// CPython on Windows exits with the console's Ctrl-C status.
#[cfg(not(unix))]
fn interrupted() -> ExitCode {
    process::exit(0xC000_013A_u32.cast_signed())
}
