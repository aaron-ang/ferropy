use super::{Exception, ExceptionKind, Repr};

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
