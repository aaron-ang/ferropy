//! The host for programs that run in the embedded `CPython` interpreter.
//!
//! ferropy stores two zip archives in a section of the program's binary. The
//! first holds the standard library laid out as in a `CPython` installation.
//! The second holds the entry file as `__main__.py` in its bundled directory,
//! the other modules, and the installed distributions in one directory for
//! each entry of `sys.path` they come from. The host unpacks both archives
//! into the cache and starts `CPython` there. It runs the entry
//! file as `python <file>` runs a script, or runs a
//! worker of `multiprocessing` or IDLE as `python -c` does.
//!
//! A program without native code is a copy of this crate's binary. A mixed
//! program's binary calls [`main`] with the functions whose bodies run
//! natively, which calls from Python then reach.

#![warn(missing_docs)]
#![allow(unsafe_code)]

mod cache;
#[cfg(unix)]
mod environment;
mod inittab;
mod layout;
mod unpack;
mod worker;

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt as _;
use std::{
    env,
    ffi::{CStr, CString, OsStr, c_int},
    fs,
    mem::MaybeUninit,
    path::{MAIN_SEPARATOR, MAIN_SEPARATOR_STR, Path},
    process::{self, ExitCode},
};
#[cfg(unix)]
use std::{
    ffi::c_char,
    os::unix::ffi::{OsStrExt as _, OsStringExt as _},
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
    /// The code that the module's source compiles the definition to, as
    /// `marshal.dumps` writes it with the interpreter of this release.
    pub reference: &'static [u8],
    /// The vectorcall entry that runs the body.
    pub entry: ffi::vectorcallfunc,
}

impl Function {
    /// The function as calls from Python find it once the program's
    /// directory is `root`. The table lives as long as the process, so the
    /// filename is leaked.
    #[must_use]
    pub fn under(&self, root: &str) -> functions::Function {
        let file = self.file.replace('/', MAIN_SEPARATOR_STR);
        functions::Function {
            filename: Box::leak(format!("{root}{MAIN_SEPARATOR}{file}").into_boxed_str()),
            qualname: self.qualname,
            line: self.line,
            args: self.args,
            reference: self.reference,
            entry: self.entry,
        }
    }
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
    let args = argv();
    // SAFETY: the host has not started any other thread.
    let (worker, inherited) = unsafe { worker::take(&exe, &args) };
    let cache = match inherited.map_or_else(cache::root, Ok) {
        Ok(cache) => cache,
        Err(error) => return fatal(&error),
    };
    let dir = match unpack::directories(&cache) {
        Ok(dir) => dir,
        Err(error) => return fatal(&error),
    };
    let worker = worker || worker::is_idle_shell(&args, &dir.home);
    let program = match layout::program(&dir.run) {
        Ok(program) => program,
        Err(error) => return fatal(&format!("cannot locate the program: {error}")),
    };
    // SAFETY: the interpreter is configured and started once, on this thread,
    // before any other call into it or any other thread.
    unsafe {
        initialize(&exe, &program, &dir.home, &args, worker);
        let py = Python::assume_attached();
        if let Err(error) = add_sites(py, &dir.run) {
            error.print(py);
            process::exit(1);
        }
        attach(&program, functions);
        // `os.environ` copied the environment during startup, so only the
        // processes the program starts see the token and cache path.
        env::set_var(worker::TOKEN, exe);
        env::set_var(worker::CACHE, cache);
        process::exit(ffi::Py_RunMain());
    }
}

// Native entries require UTF-8 paths matching the source code filenames.
unsafe fn attach(program: &Path, functions: &[Function]) {
    if functions.is_empty() {
        return;
    }
    let mut roots = vec![program.to_path_buf()];
    if let Ok(real) = fs::canonicalize(program)
        && real != program
    {
        roots.push(real);
    }
    let table: Vec<_> = roots
        .iter()
        .filter_map(|root| root.to_str())
        .flat_map(|root| functions.iter().map(move |function| function.under(root)))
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

fn ensure_program_path(py: Python<'_>, program: &OsStr) -> PyResult<()> {
    let sys = py.import("sys")?;
    if sys.getattr("flags")?.getattr("safe_path")?.is_truthy()? {
        sys.getattr("path")?.call_method1("insert", (0, program))?;
    }
    Ok(())
}

// Workers add the entries too, as `site` does in every interpreter.
fn add_sites(py: Python<'_>, run: &Path) -> PyResult<()> {
    let path = py.import("sys")?.getattr("path")?;
    let sites = run.join(layout::SITES);
    for number in 0_usize.. {
        let site = sites.join(number.to_string());
        if !site.is_dir() {
            break;
        }
        path.call_method1("append", (site.into_os_string(),))?;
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

// Start inside the bundled home to avoid adopting a nearby pyvenv.cfg.
// Explicit prefixes avoid treating the cache path as a path-list setting.
// Restore sys.executable to the binary after interpreter initialization.
unsafe fn initialize(exe: &Path, program: &Path, home: &Path, args: &[CString], worker: bool) {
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
        let main = program.join("__main__.py");
        // CPython puts the directory of the first argument first on
        // `sys.path`, so the script stands in for the binary until it starts.
        let script = (!worker).then_some(main.as_os_str());
        set_argv(config_ptr, args, script);
        let stand_in = home.join("bin").join("python");
        let mut fields = vec![
            (&raw mut config.executable, stand_in.as_os_str()),
            (&raw mut config.prefix, home.as_os_str()),
            (&raw mut config.base_prefix, home.as_os_str()),
            (&raw mut config.exec_prefix, home.as_os_str()),
            (&raw mut config.base_exec_prefix, home.as_os_str()),
            (&raw mut config.base_executable, stand_in.as_os_str()),
            (&raw mut config.pythonpath_env, OsStr::new("")),
        ];
        let delimiter = if cfg!(windows) { ';' } else { ':' };
        let delimited_home = home.to_string_lossy().contains(delimiter);
        if !delimited_home {
            fields.push((&raw mut config.home, home.as_os_str()));
        }
        // The archive keeps the standard library in `lib` and, on Windows,
        // extension modules in `DLLs`, whatever `PYTHONPLATLIBDIR` names.
        let platlibdir = if cfg!(windows) { "DLLs" } else { "lib" };
        fields.push((&raw mut config.platlibdir, OsStr::new(platlibdir)));
        if !worker {
            fields.push((&raw mut config.run_filename, main.as_os_str()));
        }
        // Setting the search path below skips CPython's computation of the
        // standard library directory, which gives frozen modules their
        // `__file__`, so name it here. Python 3.11 and 3.12 ignore this name,
        // so on Windows their frozen modules have no `__file__`.
        #[cfg(windows)]
        let stdlib = home.join("Lib");
        #[cfg(windows)]
        fields.push((&raw mut config.stdlib_dir, stdlib.as_os_str()));
        // `python` takes paths as bytes on Unix and as UTF-16 on Windows.
        for (field, value) in fields {
            #[cfg(unix)]
            let value = CString::new(value.as_bytes()).unwrap_or_default();
            #[cfg(unix)]
            check(ffi::PyConfig_SetBytesString(
                config_ptr,
                field,
                value.as_ptr(),
            ));
            #[cfg(windows)]
            let value: Vec<u16> = value.encode_wide().chain([0]).collect();
            #[cfg(windows)]
            check(ffi::PyConfig_SetString(config_ptr, field, value.as_ptr()));
        }
        // CPython on Windows also searches a zip beside `python3XY.dll`, the
        // stand-in's directory and paths in the registry, so the search path
        // names only the archive's directories.
        #[cfg(windows)]
        {
            config.module_search_paths_set = 1;
            for path in [home.join("DLLs"), stdlib] {
                let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
                check(ffi::PyWideStringList_Append(
                    &raw mut config.module_search_paths,
                    path.as_ptr(),
                ));
            }
        }
        // getpath gives PYTHONHOME precedence over explicit prefixes, and
        // launcher overrides can redirect its neighboring-file probes.
        // SAFETY: initialization runs before Python or user threads can start.
        #[cfg(unix)]
        let saved = environment::take(delimited_home);
        check(ffi::Py_InitializeFromConfig(&raw const config));
        #[cfg(unix)]
        {
            let py = Python::assume_attached();
            if let Err(error) = environment::restore(py, saved) {
                error.print(py);
                process::exit(1);
            }
        }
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
            if let Err(error) = ensure_program_path(py, program.as_os_str()) {
                error.print(py);
                process::exit(1);
            }
        }
        set(c"executable", exe.as_os_str());
        set(c"_base_executable", exe.as_os_str());
    }
}

unsafe fn set(name: &CStr, value: &OsStr) {
    unsafe {
        let value = text(value);
        let failed = ffi::PySys_SetObject(name.as_ptr(), value) < 0;
        ffi::Py_DecRef(value);
        if failed {
            ffi::PyErr_Print();
        }
    }
}

#[cfg(unix)]
fn argv() -> Vec<CString> {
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
unsafe fn set_argv(config: *mut ffi::PyConfig, args: &[CString], first: Option<&OsStr>) {
    let first = first.map(|first| CString::new(first.as_bytes()).unwrap_or_default());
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
unsafe fn set_argv(config: *mut ffi::PyConfig, _: &[CString], first: Option<&OsStr>) {
    let mut args: Vec<Vec<u16>> = env::args_os()
        .map(|arg| arg.encode_wide().chain([0]).collect())
        .collect();
    if let (Some(first), Some(arg)) = (first, args.first_mut()) {
        *arg = first.encode_wide().chain([0]).collect();
    }
    let mut pointers: Vec<*const u16> = args.iter().map(Vec::as_ptr).collect();
    let count = ffi::Py_ssize_t::try_from(pointers.len()).unwrap_or(0);
    unsafe {
        check(ffi::PyConfig_SetArgv(config, count, pointers.as_mut_ptr()));
    }
}

unsafe fn first_arg() -> *mut ffi::PyObject {
    unsafe { text(&env::args_os().next().unwrap_or_default()) }
}

#[cfg(unix)]
unsafe fn text(value: &OsStr) -> *mut ffi::PyObject {
    let bytes = value.as_bytes();
    unsafe {
        ffi::PyUnicode_DecodeFSDefaultAndSize(
            bytes.as_ptr().cast(),
            ffi::Py_ssize_t::try_from(bytes.len()).unwrap_or(0),
        )
    }
}

#[cfg(windows)]
unsafe fn text(value: &OsStr) -> *mut ffi::PyObject {
    let wide: Vec<u16> = value.encode_wide().collect();
    unsafe {
        ffi::PyUnicode_FromWideChar(
            wide.as_ptr(),
            ffi::Py_ssize_t::try_from(wide.len()).unwrap_or(0),
        )
    }
}
