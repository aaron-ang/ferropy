//! `except*` clauses as `CPython`'s eval loop runs them.

use std::mem;

use pyo3::{
    Bound, PyAny, PyErr, PyResult, Python,
    exceptions::PyTypeError,
    ffi, intern,
    types::{
        PyAnyMethods as _, PyList, PyListMethods as _, PyTraceback, PyTuple, PyTupleMethods as _,
    },
};

use crate::{
    capi,
    entry::Frame,
    errors::{self, Handled},
};

/// The state of a `try` statement whose `except*` clauses handle an
/// exception.
pub struct Groups<'py> {
    original: Bound<'py, PyAny>,
    /// What no clause has matched yet, or `None` once nothing is left.
    rest: Bound<'py, PyAny>,
    /// The exceptions that the clauses raised.
    raised: Bound<'py, PyList>,
    /// The site of the last clause.
    site: usize,
}

/// Run `clauses`, a `try` statement's `except*` clauses, for the exception
/// `err`, then raise what no clause matched together with what they raised,
/// if anything.
///
/// # Errors
///
/// Returns that exception, or the error of a clause's class.
pub fn handle<'py>(
    frame: &Frame<'py>,
    err: PyErr,
    clauses: impl FnOnce(&mut Groups<'py>) -> PyResult<()>,
) -> PyResult<()> {
    let py = frame.globals.py();
    let err = errors::normalize(py, err);
    // `CPython` drops the exception while the last match is still handled, so
    // the groups, which own it, end before this.
    let _handled = Handled::enter(py, &err);
    let original = err.into_value(py).into_bound(py).into_any();
    let mut groups = Groups {
        rest: original.clone(),
        original,
        raised: PyList::empty(py),
        site: 0,
    };
    clauses(&mut groups)
        .and_then(|()| groups.finish(frame))
        .map_err(|err| errors::normalize(py, err))
}

impl<'py> Groups<'py> {
    /// The group that a clause for `class` handles, a class or a tuple of
    /// classes, which this takes from the rest, or `None` if the clause does
    /// not run. A group becomes the handled exception, and stays so until
    /// another clause runs, as `CHECK_EG_MATCH` at site `site` leaves it.
    ///
    /// # Errors
    ///
    /// Raises `TypeError` if a class cannot be caught, and what a group's
    /// own `split` raises.
    pub fn take(
        &mut self,
        frame: &Frame<'py>,
        class: &Bound<'py, PyAny>,
        site: usize,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.site = site;
        let found = frame.at(self.split(frame, class, site), site)?;
        if let Some(group) = &found {
            // SAFETY: the GIL is held, and the call takes its own reference.
            unsafe { ffi::PyErr_SetHandledException(group.as_ptr()) };
        }
        Ok(found)
    }

    // `_PyEval_CheckExceptStarTypeValid`, then `_PyEval_ExceptionGroupMatch`.
    fn split(
        &mut self,
        frame: &Frame<'py>,
        class: &Bound<'py, PyAny>,
        site: usize,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        let py = class.py();
        errors::catchable(class)?;
        // SAFETY: the interpreter owns the exception classes, which are types.
        let base = unsafe { Bound::from_borrowed_ptr(py, ffi::PyExc_BaseExceptionGroup) };
        let catches_groups = match class.cast::<PyTuple>() {
            Ok(classes) => {
                let mut found = false;
                for class in classes.iter() {
                    if is_subclass(&class, &base)? {
                        found = true;
                        break;
                    }
                }
                found
            }
            Err(_) => is_subclass(class, &base)?,
        };
        if catches_groups {
            return Err(errors::new::<PyTypeError>(
                py,
                "catching ExceptionGroup with except* is not allowed. Use except instead.",
            ));
        }
        if self.rest.is_none() {
            return Ok(None);
        }
        // SAFETY: the GIL is held and `base` is a type.
        let is_group =
            unsafe { ffi::PyObject_TypeCheck(self.rest.as_ptr(), base.as_ptr().cast()) != 0 };
        // SAFETY: the GIL is held and both are live references.
        let matches =
            unsafe { ffi::PyErr_GivenExceptionMatches(self.rest.as_ptr(), class.as_ptr()) != 0 };
        if matches {
            let rest = mem::replace(&mut self.rest, py.None().into_bound(py));
            if is_group {
                return Ok(Some(rest));
            }
            let group = base.call1(("", (rest,)))?;
            let group = frame.place(PyErr::from_value(group), site);
            return Ok(Some(group.into_value(py).into_bound(py).into_any()));
        }
        if !is_group {
            return Ok(None);
        }
        let pair = self.rest.call_method1(intern!(py, "split"), (class,))?;
        let pair = pair.cast_exact::<PyTuple>().map_err(|_| {
            errors::new::<PyTypeError>(py, "the `split` of an exception group must return a tuple")
        })?;
        if pair.len() < 2 {
            return Err(errors::new::<PyTypeError>(
                py,
                "the `split` of an exception group must return a 2-tuple",
            ));
        }
        self.rest = pair.get_item(1)?;
        Ok(Some(pair.get_item(0)?).filter(|group| !group.is_none()))
    }

    /// Record that a clause raised `err`, while the group it handled is
    /// still the handled exception.
    ///
    /// # Errors
    ///
    /// Raises `MemoryError` if the list cannot grow.
    pub fn raised(&self, py: Python<'py>, err: PyErr) -> PyResult<()> {
        self.raised
            .append(errors::normalize(py, err).into_value(py))
    }

    fn finish(self, frame: &Frame<'py>) -> PyResult<()> {
        let py = self.original.py();
        if self.raised.is_empty() && self.rest.is_none() {
            return Ok(());
        }
        self.raised.append(&self.rest)?;
        let placeholder = self.placeholder(frame);
        // SAFETY: the GIL is held and both are live references. The call
        // returns a new reference, or null with an exception set.
        let raises = unsafe {
            Bound::from_owned_ptr_or_err(
                py,
                capi::PyUnstable_Exc_PrepReraiseStar(self.original.as_ptr(), self.raised.as_ptr()),
            )
        };
        if let Some(traceback) = placeholder {
            self.remove(&traceback, raises.as_ref().ok());
        }
        let raises = raises?;
        if raises.is_none() {
            Ok(())
        } else {
            Err(PyErr::from_value(raises))
        }
    }

    // The C API rejects an exception without a traceback, which a clause can
    // clear. The eval loop does not, and compares the tracebacks of the
    // exceptions raised with the original's. A traceback shared by all that
    // have none keeps that comparison's result.
    fn placeholder(&self, frame: &Frame<'py>) -> Option<Bound<'py, PyTraceback>> {
        let py = self.original.py();
        let original = PyErr::from_value(self.original.clone());
        if original.traceback(py).is_some() {
            return None;
        }
        let traceback = frame.place(original, self.site).traceback(py);
        for exc in self.raised.iter().filter(|exc| !exc.is_none()) {
            let exc = PyErr::from_value(exc);
            if exc.traceback(py).is_none() {
                exc.set_traceback(py, traceback.clone());
            }
        }
        traceback
    }

    fn remove(&self, traceback: &Bound<'py, PyTraceback>, raises: Option<&Bound<'py, PyAny>>) {
        let py = traceback.py();
        let mut holders: Vec<_> = self.raised.iter().collect();
        holders.push(self.original.clone());
        if let Some(raises) = raises {
            holders.push(raises.clone());
            // The result can hold a new group of what the clauses raised
            // again.
            let nested = raises.getattr(intern!(py, "exceptions"));
            if let Ok(Ok(nested)) = nested.map(Bound::cast_into::<PyTuple>) {
                holders.extend(nested.iter());
            }
        }
        for exc in holders.into_iter().filter(|exc| !exc.is_none()) {
            let exc = PyErr::from_value(exc);
            if exc.traceback(py).is_some_and(|found| found.is(traceback)) {
                exc.set_traceback(py, None);
            }
        }
    }
}

fn is_subclass(class: &Bound<'_, PyAny>, base: &Bound<'_, PyAny>) -> PyResult<bool> {
    // SAFETY: the GIL is held and both are live references.
    match unsafe { ffi::PyObject_IsSubclass(class.as_ptr(), base.as_ptr()) } {
        -1 => Err(PyErr::fetch(class.py())),
        found => Ok(found != 0),
    }
}
