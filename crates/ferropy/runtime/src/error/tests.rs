use super::{Error, Exception, ExceptionKind, Raisable, Repr};
use crate::{Attribute, Description, Instance, Object, PyInt, PyTuple, Value};

// Python compares exceptions by identity, and tests by what they say.
impl PartialEq for Exception {
    fn eq(&self, other: &Self) -> bool {
        self.class() == other.class() && self.message() == other.message()
    }
}

static CONFIG_ERROR: Description = Description {
    name: "ConfigError",
    module: "settings",
    bases: &[
        ExceptionKind::KeyError.class(),
        ExceptionKind::LookupError.class(),
        ExceptionKind::Exception.class(),
        ExceptionKind::BaseException.class(),
    ],
};

#[derive(Default)]
struct ConfigError {
    raisable: Raisable,
    line: Attribute<PyInt>,
}

impl Instance for ConfigError {
    const CLASS: &'static Description = &CONFIG_ERROR;

    fn raisable(&self) -> Option<&Raisable> {
        Some(&self.raisable)
    }

    fn release(&self, values: &mut Vec<Value>) {
        self.raisable.release(values);
        self.line.release(values);
    }
}

fn text(text: &str) -> Value {
    Value::Str(text.to_owned())
}

fn int(value: i64) -> Value {
    Value::Int(value.into())
}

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
fn str_and_repr_follow_the_arguments() {
    use ExceptionKind::{ImportError, KeyError, SyntaxError, SystemExit, ValueError};

    for (kind, arguments, str, repr) in [
        (ValueError, vec![], "", "ValueError()"),
        (ValueError, vec![text("")], "", "ValueError('')"),
        (ValueError, vec![text("a")], "a", "ValueError('a')"),
        (
            ValueError,
            vec![int(1), text("a")],
            "(1, 'a')",
            "ValueError(1, 'a')",
        ),
        (KeyError, vec![text("a")], "'a'", "KeyError('a')"),
        (KeyError, vec![Value::None], "None", "KeyError(None)"),
        (ImportError, vec![text("a")], "a", "ImportError('a')"),
        (SyntaxError, vec![], "None", "SyntaxError()"),
        (SyntaxError, vec![int(3)], "3", "SyntaxError(3)"),
        (
            SystemExit,
            vec![Value::Bool(true)],
            "True",
            "SystemExit(True)",
        ),
    ] {
        let raised = Exception::raised(kind, arguments);
        assert_eq!(raised.to_str().unwrap(), str);
        let shared = raised.shared();
        assert_eq!(shared.to_str().unwrap(), str);
        assert_eq!(Value::from(shared).repr().unwrap(), repr);
    }
}

#[test]
fn only_an_argument_other_than_a_string_needs_an_object() {
    let light = Exception::raised(ExceptionKind::ValueError, [text("a")]);
    assert!(matches!(light.0, Repr::Owned(..)));
    let full = Exception::raised(ExceptionKind::ValueError, [int(1)]);
    assert!(matches!(full.0, Repr::Object(_)));
}

#[test]
fn a_shared_exception_keeps_its_identity_and_attributes() {
    let raised = Exception::raised(ExceptionKind::ValueError, [text("a")]).shared();
    let other = raised.clone();
    assert!(raised.same(&other));
    assert!(raised.same(&other.clone().shared()));
    let cause = Exception::raised(ExceptionKind::KeyError, [text("k")]);
    let other = other.caused_by(Some(cause));
    let state = raised.raisable().unwrap();
    assert_eq!(state.cause().unwrap().message(), "'k'");
    other
        .raisable()
        .unwrap()
        .set_args(PyTuple::new(vec![text("b")]));
    assert_eq!(raised.message(), "b");
}

#[test]
fn an_exception_that_holds_itself_has_no_text() {
    let raised = Exception::raised(ExceptionKind::ValueError, []).shared();
    let state = raised.raisable().unwrap();
    state.set_args(PyTuple::new(vec![raised.clone().into()]));
    assert_eq!(
        raised.to_str().unwrap_err().kind(),
        ExceptionKind::RecursionError
    );
    let repr = Value::from(raised.clone()).repr();
    assert_eq!(repr.unwrap_err().kind(), ExceptionKind::RecursionError);
    assert_eq!(raised.to_string(), "ValueError: <exception str() failed>");
    state.set_args(PyTuple::new(vec![raised.clone().into(), int(1)]));
    let repr = Value::from(raised.clone()).repr();
    assert_eq!(repr.unwrap(), "ValueError(ValueError(...), 1)");
    state.set_args(PyTuple::new(Vec::new()));
}

#[test]
fn a_class_of_the_program_derives_from_the_built_in_ones() {
    let object = Object::new(ConfigError::default());
    let arguments = vec![text("port")];
    object
        .raisable
        .initialize(ExceptionKind::KeyError, arguments);
    object.line.set(3.into());
    let raised = Exception::from(object.clone());
    assert!(raised.inherits(&CONFIG_ERROR));
    assert!(raised.is(ExceptionKind::LookupError));
    assert!(!raised.is(ExceptionKind::ValueError));
    assert_eq!(raised.kind(), ExceptionKind::KeyError);
    assert_eq!(raised.to_string(), "settings.ConfigError: 'port'");
    let found = raised.object::<Object<ConfigError>>().unwrap();
    assert!(found.is(&object));
    let other = Exception::raised(ExceptionKind::KeyError, []);
    assert!(other.object::<Object<ConfigError>>().is_err());
}

#[test]
fn an_error_leaves_the_thread() {
    fn check<T: Send + Sync>(value: T) -> T {
        value
    }
    let error = check(Error::from(Exception::from(Object::new(
        ConfigError::default(),
    ))));
    assert_eq!(error.class_name(), "ConfigError");
    assert_eq!(error.kind(), ExceptionKind::KeyError);
    assert_eq!(error.message(), "");
}

#[test]
fn the_code_of_a_system_exit_decides_the_status() {
    let ending =
        |arguments: Vec<Value>| Exception::raised(ExceptionKind::SystemExit, arguments).ending();
    let status = |text: &str| ending(vec![Value::Int(text.parse::<PyInt>().unwrap())]);
    assert_eq!(status("7"), (7, None));
    let truncated = if cfg!(windows) { -1 } else { 2 };
    assert_eq!(status("4294967298"), (truncated, None));
    assert_eq!(status("1180591620717411303424"), (-1, None));
    assert_eq!(ending(vec![]), (0, None));
    assert_eq!(ending(vec![Value::None]), (0, None));
    assert_eq!(ending(vec![Value::Bool(true)]), (1, None));
    assert_eq!(ending(vec![text("bye")]), (1, Some("bye".to_owned())));
    let both = ending(vec![text("a"), int(1)]);
    assert_eq!(both, (1, Some("('a', 1)".to_owned())));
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
