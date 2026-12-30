#[cfg(unix)]
use std::{ffi::OsString, os::unix::ffi::OsStringExt as _};

#[cfg(unix)]
use super::decode;
use super::{MAXSIZE, exit};
use crate::{ExceptionKind, Value};

#[test]
fn maxsize_is_the_largest_signed_size() {
    assert_eq!(MAXSIZE, isize::MAX as i64);
}

#[test]
fn exit_raises_system_exit_for_every_status() {
    for status in [None, Some(Value::None), Some(Value::Bool(true))] {
        assert!(exit(status).unwrap_err().is(ExceptionKind::SystemExit));
    }
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_unicode_raises_value_error() {
    let arguments = [OsString::from("ok"), OsString::from_vec(vec![0xff])];
    let error = decode(arguments.into_iter()).unwrap_err();
    assert!(error.is(ExceptionKind::ValueError));
}
