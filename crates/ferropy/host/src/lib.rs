//! The host for programs that run in the embedded `CPython` interpreter.
//!
//! ferropy stores a zip archive in a section of the program's binary. The
//! archive holds the program's entry file as `program/__main__.py`, its
//! other modules and the installed distributions it imports beside it, and
//! the standard library laid out as in a `CPython` installation. The host
//! unpacks the archive into the cache and starts `CPython` there. It runs
//! `program/__main__.py` as `python <file>` runs a script, or runs a
//! `multiprocessing` worker as `python -c` does.
//!
//! A program without native code is a copy of this crate's binary. A mixed
//! program's binary calls [`main`] with the functions whose bodies run
//! natively, which calls from Python then reach.

#![allow(unsafe_code)]

mod inittab;
mod unpack;
mod worker;

#[cfg(unix)]
use std::ffi::c_char;
use std::{
    env,
    ffi::{CStr, CString, c_int},
    fs,
    mem::MaybeUninit,
    path::{MAIN_SEPARATOR, MAIN_SEPARATOR_STR},
    process::{self, ExitCode},
};

use ferropy_cpython::functions;
use pyo3::{PyResult, Python, ffi, types::PyAnyMethods as _};

/// A function whose body runs natively, found by where its code starts.
pub struct Function {
    /// The file of the module that defines it, relative to the program's
    /// directory in the archive, with `/` between directories.
    pub file: &'static str,
    /// The code's `co_qualname`.
    pub qualname: &'static str,
    /// The code's `co_firstlineno`.
    pub line: u32,
    /// The code's `co_argcount`, which the entry takes.
    pub args: u32,
    /// The source of the definition, which starts on line `line`.
    pub source: &'static str,
    /// The vectorcall entry that runs the body.
    pub entry: ffi::vectorcallfunc,
}

/// Run the program in the archive, with `functions` running natively, and
/// return its exit status. This never returns once `CPython` starts: the
/// process exits with the program.
pub fn main(functions: &[Function]) -> ExitCode {
    // Linux resolves the binary's symlinks and macOS does not, so resolve
    // them on both. Windows would return a verbatim `\\?\` path.
    let exe = env::current_exe();
    #[cfg(unix)]
    let exe = exe.and_then(fs::canonicalize);
    let Ok(exe) = exe else {
        return fatal("cannot find the program's executable");
    };
    let Some(exe) = exe.to_str().map(str::to_owned) else {
        return fatal("the executable's path is not UTF-8");
    };
    let args = argv();
    // SAFETY: the host has not started any other thread.
    let (worker, inherited) = unsafe { worker::take(&exe, &args) };
    let cache = match inherited.map_or_else(unpack::cache, Ok) {
        Ok(cache) => cache,
        Err(error) => return fatal(&error),
    };
    let dir = match unpack::dir(&cache) {
        Ok(dir) => dir,
        Err(error) => return fatal(&error),
    };
    let Some(dir) = dir.to_str() else {
        return fatal("the cache directory's path is not UTF-8");
    };
    // SAFETY: the interpreter is configured and started once, on this thread,
    // before any other call into it or any other thread.
    unsafe {
        initialize(&exe, dir, &args, worker);
        attach(dir, functions);
        // `os.environ` copied the environment during startup, so only the
        // processes the program starts see the token and cache path.
        env::set_var(worker::TOKEN, exe);
        env::set_var(worker::CACHE, cache);
        process::exit(ffi::Py_RunMain());
    }
}

// Give the functions their entries, by the filenames their code gets: the
// script's path for `__main__`, and paths under the script's resolved
// directory, which `CPython` puts first on `sys.path`, for other modules.
unsafe fn attach(dir: &str, functions: &[Function]) {
    if functions.is_empty() {
        return;
    }
    let program = format!("{dir}{MAIN_SEPARATOR}program");
    let mut roots = vec![program.clone()];
    if let Some(real) = fs::canonicalize(&program)
        .ok()
        .and_then(|real| real.to_str().map(str::to_owned))
        && real != program
    {
        roots.push(real);
    }
    let table: Vec<_> = roots
        .iter()
        .flat_map(|root| {
            functions.iter().map(move |function| {
                let file = function.file.replace('/', MAIN_SEPARATOR_STR);
                let filename: &'static str =
                    Box::leak(format!("{root}{MAIN_SEPARATOR}{file}").into_boxed_str());
                functions::Function {
                    filename,
                    qualname: function.qualname,
                    line: function.line,
                    args: function.args,
                    source: function.source,
                    entry: function.entry,
                }
            })
        })
        .collect();
    // SAFETY: the interpreter has started on this thread, which holds the
    // GIL.
    let py = unsafe { Python::assume_attached() };
    // Without the watcher, calls from Python run the source, which is
    // correct, only slower.
    let _ = functions::attach(py, Box::leak(table.into_boxed_slice()));
}

fn fatal(message: &str) -> ExitCode {
    eprintln!("Fatal Python error: {message}");
    ExitCode::from(1)
}

fn ensure_program_path(py: Python<'_>, program: &str) -> PyResult<()> {
    let sys = py.import("sys")?;
    if sys.getattr("flags")?.getattr("safe_path")?.is_truthy()? {
        sys.getattr("path")?.call_method1("insert", (0, program))?;
    }
    Ok(())
}

unsafe fn check(status: ffi::PyStatus) {
    unsafe {
        if ffi::PyStatus_Exception(status) != 0 {
            ffi::Py_ExitStatusException(status);
        }
    }
}

// Configure CPython as `python <dir>/program/__main__.py` does, with `dir`
// as its home and without user site-packages or `PYTHONPATH`. A worker's
// arguments go to CPython, which parses them as `python` does.
//
// CPython and site treat a pyvenv.cfg beside the executable, or one
// directory up, as a virtual environment, which moves `sys.prefix` and adds
// its site-packages. Both start with an executable inside `dir`, which holds
// none, and `sys.executable` names the binary once they are done.
unsafe fn initialize(exe: &str, dir: &str, args: &[CString], worker: bool) {
    unsafe {
        for (name, init) in inittab::INITTAB {
            assert_eq!(ffi::PyImport_AppendInittab(name.as_ptr(), Some(*init)), 0);
        }
        let mut config = MaybeUninit::<ffi::PyConfig>::uninit();
        ffi::PyConfig_InitPythonConfig(config.as_mut_ptr());
        let mut config = config.assume_init();
        config.parse_argv = c_int::from(worker);
        config.user_site_directory = 0;
        let config_ptr = &raw mut config;
        let program = format!("{dir}{MAIN_SEPARATOR}program");
        let main = format!("{program}{MAIN_SEPARATOR}__main__.py");
        // CPython puts the directory of the first argument first on
        // `sys.path`, so the script stands in for the binary until it starts.
        let script = (!worker).then_some(main.as_str());
        set_argv(config_ptr, args, script);
        let stand_in = format!("{dir}{MAIN_SEPARATOR}bin{MAIN_SEPARATOR}python");
        let mut fields = vec![
            (&raw mut config.executable, stand_in.as_str()),
            (&raw mut config.home, dir),
            (&raw mut config.pythonpath_env, ""),
        ];
        // The archive keeps the standard library in `lib` and, on Windows,
        // extension modules in `DLLs`, whatever `PYTHONPLATLIBDIR` names.
        let platlibdir = if cfg!(windows) { "DLLs" } else { "lib" };
        fields.push((&raw mut config.platlibdir, platlibdir));
        if !worker {
            fields.push((&raw mut config.run_filename, &main));
        }
        // Setting the search path below skips CPython's computation of the
        // standard library directory, which gives frozen modules their
        // `__file__`, so name it here. Python 3.11 and 3.12 ignore this name,
        // so on Windows their frozen modules have no `__file__`.
        #[cfg(windows)]
        let stdlib = format!("{dir}{MAIN_SEPARATOR}Lib");
        #[cfg(windows)]
        fields.push((&raw mut config.stdlib_dir, &stdlib));
        // `python` takes paths as bytes on Unix and as UTF-16 on Windows.
        for (field, value) in fields {
            #[cfg(unix)]
            let value = CString::new(value).unwrap_or_default();
            #[cfg(unix)]
            check(ffi::PyConfig_SetBytesString(
                config_ptr,
                field,
                value.as_ptr(),
            ));
            #[cfg(windows)]
            let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
            #[cfg(windows)]
            check(ffi::PyConfig_SetString(config_ptr, field, value.as_ptr()));
        }
        // CPython on Windows also searches a zip beside `python3XY.dll`, the
        // stand-in's directory and paths in the registry, so the search path
        // names only the archive's directories.
        #[cfg(windows)]
        {
            config.module_search_paths_set = 1;
            for path in [&format!("{dir}{MAIN_SEPARATOR}DLLs"), &stdlib] {
                let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
                check(ffi::PyWideStringList_Append(
                    &raw mut config.module_search_paths,
                    path.as_ptr(),
                ));
            }
        }
        check(ffi::Py_InitializeFromConfig(&raw const config));
        ffi::PyConfig_Clear(config_ptr);
        if !worker {
            let arguments = ffi::PySys_GetObject(c"argv".as_ptr());
            if ffi::PyList_SetItem(arguments, 0, first_arg()) < 0 {
                ffi::PyErr_Print();
            }
            // Under PYTHONSAFEPATH, Py_RunMain skips the script directory.
            // Only add the bundled modules, never the working directory.
            // Workers need no change: fork copies `sys.path`, and spawn and
            // forkserver send the parent's in their preparation data.
            let py = Python::assume_attached();
            if let Err(error) = ensure_program_path(py, &program) {
                error.print(py);
                process::exit(1);
            }
        }
        set(c"executable", exe);
        set(c"_base_executable", exe);
    }
}

unsafe fn set(name: &CStr, value: &str) {
    unsafe {
        let value = text(value);
        let failed = ffi::PySys_SetObject(name.as_ptr(), value) < 0;
        ffi::Py_DecRef(value);
        if failed {
            ffi::PyErr_Print();
        }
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

// Set the arguments, with `first` in place of the binary if given.
#[cfg(unix)]
unsafe fn set_argv(config: *mut ffi::PyConfig, args: &[CString], first: Option<&str>) {
    let first = first.map(|first| CString::new(first).unwrap_or_default());
    let mut pointers: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
    if let (Some(first), Some(pointer)) = (&first, pointers.first_mut()) {
        *pointer = first.as_ptr();
    }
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
unsafe fn set_argv(config: *mut ffi::PyConfig, _: &[CString], first: Option<&str>) {
    use std::os::windows::ffi::OsStrExt as _;

    let mut args: Vec<Vec<u16>> = env::args_os()
        .map(|arg| arg.encode_wide().chain([0]).collect())
        .collect();
    if let (Some(first), Some(arg)) = (first, args.first_mut()) {
        *arg = first.encode_utf16().chain([0]).collect();
    }
    let mut pointers: Vec<*const u16> = args.iter().map(Vec::as_ptr).collect();
    let count = ffi::Py_ssize_t::try_from(pointers.len()).unwrap_or(0);
    unsafe {
        check(ffi::PyConfig_SetArgv(config, count, pointers.as_mut_ptr()));
    }
}

// The binary as invoked, which `sys.argv[0]` names.
#[cfg(unix)]
unsafe fn first_arg() -> *mut ffi::PyObject {
    use std::os::unix::ffi::OsStrExt as _;

    let first = env::args_os().next().unwrap_or_default();
    let bytes = first.as_bytes();
    unsafe {
        ffi::PyUnicode_DecodeFSDefaultAndSize(
            bytes.as_ptr().cast(),
            ffi::Py_ssize_t::try_from(bytes.len()).unwrap_or(0),
        )
    }
}

#[cfg(windows)]
unsafe fn first_arg() -> *mut ffi::PyObject {
    use std::os::windows::ffi::OsStrExt as _;

    let first: Vec<u16> = env::args_os()
        .next()
        .unwrap_or_default()
        .encode_wide()
        .collect();
    unsafe {
        ffi::PyUnicode_FromWideChar(
            first.as_ptr(),
            ffi::Py_ssize_t::try_from(first.len()).unwrap_or(0),
        )
    }
}
