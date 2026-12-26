use super::{Exception, ExceptionKind, Repr};
use crate::{PyInt, Value};

#[test]
fn display_writes_the_class_before_the_message() {
    let name = "x";
    let error = raise!(NameError, "name '{name}' is not defined");
    assert_eq!(error.to_string(), "NameError: name 'x' is not defined");
    let memory = Exception::new(ExceptionKind::MemoryError, "");
    assert_eq!(memory.to_string(), "MemoryError");
}

#[test]
fn messages_without_arguments_are_borrowed() {
    assert!(matches!(
        raise!(ValueError, "empty separator").0,
        Repr::Static(ExceptionKind::ValueError, "empty separator")
    ));
    let count = 2;
    assert!(matches!(
        raise!(ValueError, "expected {count}").0,
        Repr::Owned(ExceptionKind::ValueError, _)
    ));
}

#[test]
fn raised_exceptions_keep_the_text_of_their_argument() {
    use ExceptionKind::{KeyError, SystemExit, ValueError};

    let key = || Some(Value::from("a".to_owned()));
    for (kind, argument, expected) in [
        (ValueError, None, "ValueError"),
        (ValueError, key(), "ValueError: a"),
        (KeyError, key(), "KeyError: 'a'"),
        (KeyError, Some(Value::None), "KeyError: None"),
        (SystemExit, Some(Value::Bool(true)), "SystemExit: True"),
    ] {
        assert_eq!(Exception::raised(kind, argument).to_string(), expected);
    }
}

#[test]
fn an_integer_status_that_does_not_fit_is_minus_one() {
    let status = |text: &str| {
        let status = text.parse::<PyInt>().unwrap();
        Exception::raised(ExceptionKind::SystemExit, Some(Value::Int(status))).ending()
    };
    assert_eq!(status("7"), (7, None));
    let truncated = if cfg!(windows) { -1 } else { 2 };
    assert_eq!(status("4294967298"), (truncated, None));
    assert_eq!(status("1180591620717411303424"), (-1, None));
}

#[test]
fn a_kind_is_an_instance_of_its_base_classes() {
    use ExceptionKind::{
        BaseException, ConnectionResetError, Exception, KeyError, LookupError, OSError, SystemExit,
    };

    for class in [KeyError, LookupError, Exception, BaseException] {
        assert!(KeyError.is(class));
    }
    assert!(ConnectionResetError.is(OSError));
    assert!(!KeyError.is(OSError));
    assert!(!LookupError.is(KeyError));
    assert!(!SystemExit.is(Exception));
}
