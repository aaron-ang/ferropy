//! The host for programs that run in the embedded `CPython` interpreter.
//!
//! ferropy appends a zip archive to a copy of this binary. The archive holds
//! the program's entry file as `__main__.py`, its other modules and the
//! standard library. The host starts `CPython` with this binary as its only
//! import path and runs `__main__.py` as `python <file>` runs a script.

#![allow(unsafe_code)]

mod inittab;

use std::{
    env,
    ffi::{CStr, CString, c_char, c_int},
    mem::MaybeUninit,
    path::MAIN_SEPARATOR,
    process::ExitCode,
    ptr,
};

use pyo3::ffi;

fn main() -> ExitCode {
    let Ok(exe) = env::current_exe() else {
        eprintln!("Fatal Python error: cannot find the program's executable");
        return ExitCode::from(1);
    };
    let Some(exe) = exe.to_str().map(str::to_owned) else {
        eprintln!("Fatal Python error: the executable's path is not UTF-8");
        return ExitCode::from(1);
    };
    // SAFETY: the interpreter is configured and started once, on this thread,
    // before any other call into it.
    unsafe {
        initialize(&exe);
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
// from the archive in this binary and never from site-packages.
unsafe fn initialize(exe: &str) {
    unsafe {
        for (name, init) in inittab::INITTAB {
            assert_eq!(ffi::PyImport_AppendInittab(name.as_ptr(), Some(*init)), 0);
        }
        let mut config = MaybeUninit::<ffi::PyConfig>::uninit();
        ffi::PyConfig_InitPythonConfig(config.as_mut_ptr());
        let mut config = config.assume_init();
        // Every argument belongs to the program, not to the interpreter.
        config.parse_argv = 0;
        config.user_site_directory = 0;
        let args: Vec<CString> = argv();
        let mut pointers: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
        let count = ffi::Py_ssize_t::try_from(pointers.len()).unwrap_or(0);
        check(ffi::PyConfig_SetBytesArgv(
            &raw mut config,
            count,
            pointers.as_mut_ptr(),
        ));
        let archive = CString::new(exe).unwrap_or_default();
        // The prefixes name the archive, a file, so no stdlib or
        // site-packages directory is found. `home` stops the search for
        // ._pth and build files beside the binary.
        let config_ptr = &raw mut config;
        for field in [
            &raw mut config.executable,
            &raw mut config.home,
            &raw mut config.prefix,
            &raw mut config.exec_prefix,
            &raw mut config.base_prefix,
            &raw mut config.base_exec_prefix,
        ] {
            check(ffi::PyConfig_SetBytesString(
                config_ptr,
                field,
                archive.as_ptr(),
            ));
        }
        config.site_import = 0;
        let wide = ffi::Py_DecodeLocale(archive.as_ptr(), ptr::null_mut());
        check(ffi::PyWideStringList_Append(
            &raw mut config.module_search_paths,
            wide,
        ));
        ffi::PyMem_RawFree(wide.cast());
        config.module_search_paths_set = 1;
        check(ffi::Py_InitializeFromConfig(&raw const config));
        ffi::PyConfig_Clear(&raw mut config);
        site(exe);
    }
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
    }
}

#[cfg(unix)]
fn argv() -> Vec<CString> {
    use std::os::unix::ffi::OsStringExt as _;

    env::args_os()
        .map(|arg| CString::new(arg.into_vec()).unwrap_or_default())
        .collect()
}

#[cfg(not(unix))]
fn argv() -> Vec<CString> {
    env::args_os()
        .map(|arg| CString::new(arg.to_string_lossy().into_owned()).unwrap_or_default())
        .collect()
}

// Run `__main__.py` from the archive in `__main__`'s namespace, with the
// archive's importer as its loader so tracebacks show its source lines.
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

// Print the exception as CPython does. `SystemExit` exits from inside
// `PyErr_Print`, with its own status.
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
    std::process::exit(0xC000_013A_u32.cast_signed())
}
