use super::{Error, Exception, ExceptionKind, Raisable, Repr};
use crate::{Attribute, Description, Instance, Object, PyInt, PyList, PyTuple, Unhandled, Value};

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
    construct: None,
    members: None,
    ..Description::PLAIN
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

fn exception(kind: ExceptionKind, argument: Value) -> Value {
    Value::from(Exception::raised(kind, [argument]).shared())
}

fn group(kind: ExceptionKind, message: &str, items: Vec<Value>) -> Exception {
    Exception::group(kind, [text(message), Value::List(PyList::new(items))]).unwrap()
}

fn members(split: &PyTuple) -> [Value; 2] {
    split.unpack::<2>().unwrap()
}

#[test]
fn a_group_checks_its_arguments_in_cpythons_order() {
    use ExceptionKind::{BaseExceptionGroup, ExceptionGroup, SystemExit, TypeError, ValueError};

    let one = exception(ValueError, int(1));
    let list = |items: Vec<Value>| Value::List(PyList::new(items));
    let cases = [
        (vec![text("m")], TypeError),
        (vec![text("m"), list(vec![one.clone()]), int(3)], TypeError),
        (vec![int(1), list(vec![one.clone()])], TypeError),
        (vec![text("m"), int(1)], TypeError),
        (vec![text("m"), text("")], ValueError),
        (vec![text("m"), text("ab")], ValueError),
        (vec![text("m"), list(vec![])], ValueError),
        (vec![text("m"), list(vec![int(1)])], ValueError),
        (vec![text("m"), list(vec![one.clone(), int(1)])], ValueError),
        (
            vec![text("m"), list(vec![exception(SystemExit, int(1)), int(3)])],
            ValueError,
        ),
    ];
    for (arguments, kind) in cases {
        let error = Exception::group(ExceptionGroup, arguments).unwrap_err();
        assert_eq!(error.kind(), kind);
    }
    let system = list(vec![exception(SystemExit, int(1))]);
    let error = Exception::group(ExceptionGroup, [text("m"), system.clone()]).unwrap_err();
    assert_eq!(error.kind(), TypeError);
    let base = Exception::group(BaseExceptionGroup, [text("m"), system]).unwrap();
    assert_eq!(base.raisable().unwrap().args().values().len(), 2);
    assert!(base.is(BaseExceptionGroup));
    assert!(!base.is(ExceptionGroup));
    let narrowed = Exception::group(BaseExceptionGroup, [text("m"), list(vec![one])]).unwrap();
    assert_eq!(narrowed.class().name, "ExceptionGroup");
    assert!(narrowed.is(ExceptionGroup));
}

#[test]
fn a_group_says_its_message_and_exceptions() {
    let one = exception(ExceptionKind::ValueError, int(1));
    let made = group(ExceptionKind::ExceptionGroup, "g", vec![one.clone()]);
    assert_eq!(made.group_message().unwrap(), "g");
    let exceptions = made.exceptions().unwrap();
    assert_eq!(exceptions.values().len(), 1);
    assert!(exceptions.values()[0].is(&one));
    let plain = Exception::raised(ExceptionKind::ValueError, []);
    assert_eq!(
        plain.group_message().unwrap_err().kind(),
        ExceptionKind::TypeError
    );
    assert_eq!(
        plain.exceptions().unwrap_err().kind(),
        ExceptionKind::TypeError
    );
}

#[test]
fn a_group_reads_as_its_message_and_count() {
    let one = exception(ExceptionKind::ValueError, int(1));
    let two = exception(ExceptionKind::TypeError, int(2));
    let pair = group(ExceptionKind::ExceptionGroup, "g", vec![one.clone(), two]);
    assert_eq!(pair.to_str().unwrap(), "g (2 sub-exceptions)");
    let single = group(ExceptionKind::ExceptionGroup, "g", vec![one.clone()]);
    assert_eq!(single.to_str().unwrap(), "g (1 sub-exception)");
    let outer = Exception::raised(ExceptionKind::ValueError, [Value::from(single)]);
    assert_eq!(outer.to_str().unwrap(), "g (1 sub-exception)");
}

#[test]
fn a_group_reprs_its_exceptions_in_the_brackets_of_its_arguments() {
    let one = exception(ExceptionKind::ValueError, int(1));
    let list = group(ExceptionKind::ExceptionGroup, "g", vec![one.clone()]);
    assert_eq!(
        Value::from(list).repr().unwrap(),
        "ExceptionGroup('g', [ValueError(1)])"
    );
    let tuple = Exception::group(
        ExceptionKind::BaseExceptionGroup,
        [text("t"), Value::Tuple(PyTuple::new(vec![one.clone()]))],
    )
    .unwrap();
    assert_eq!(
        Value::from(tuple).repr().unwrap(),
        "ExceptionGroup('t', (ValueError(1),))"
    );
    let pair = Exception::group(
        ExceptionKind::ExceptionGroup,
        [
            text("t"),
            Value::Tuple(PyTuple::new(vec![
                one,
                exception(ExceptionKind::TypeError, int(2)),
            ])),
        ],
    )
    .unwrap();
    assert_eq!(
        Value::from(pair).repr().unwrap(),
        "ExceptionGroup('t', (ValueError(1), TypeError(2)))"
    );
}

#[test]
fn an_exception_that_holds_a_group_that_holds_it_has_no_repr() {
    let inner = Exception::raised(ExceptionKind::ValueError, []).shared();
    let outer = group(
        ExceptionKind::ExceptionGroup,
        "g",
        vec![inner.clone().into()],
    );
    let state = inner.raisable().unwrap();
    state.set_args(PyTuple::new(vec![outer.clone().into()]));
    let repr = Value::from(outer).repr();
    assert_eq!(repr.unwrap_err().kind(), ExceptionKind::RecursionError);
}

#[test]
fn a_group_displays_its_nested_exceptions_indented() {
    let value = exception(ExceptionKind::ValueError, text("a\nb"));
    let inner = group(
        ExceptionKind::ExceptionGroup,
        "n\nm",
        vec![exception(ExceptionKind::TypeError, int(2))],
    );
    let outer = group(
        ExceptionKind::ExceptionGroup,
        "g",
        vec![value, inner.into()],
    );
    assert_eq!(
        outer.to_string(),
        "ExceptionGroup: g (2 sub-exceptions)\n  ValueError: a\n  b\n  ExceptionGroup: n\n  m (1 sub-exception)\n    TypeError: 2"
    );
}

#[test]
fn split_keeps_the_message_cause_and_shape() {
    use ExceptionKind::{KeyError, TypeError, ValueError};

    let nested = group(
        ExceptionKind::ExceptionGroup,
        "n",
        vec![exception(TypeError, int(2)), exception(ValueError, int(3))],
    );
    let cause = Exception::raised(KeyError, [text("k")]).shared();
    let whole = group(
        ExceptionKind::ExceptionGroup,
        "g",
        vec![
            exception(ValueError, int(1)),
            nested.into(),
            exception(KeyError, int(4)),
        ],
    )
    .caused_by(Some(cause.clone()));
    let [matched, rest] = members(&whole.split(|e| e.is(ValueError)).unwrap());
    let matched = matched.exception().unwrap();
    let rest = rest.exception().unwrap();
    assert_eq!(
        Value::from(matched.clone()).repr().unwrap(),
        "ExceptionGroup('g', [ValueError(1), ExceptionGroup('n', [ValueError(3)])])"
    );
    assert_eq!(
        Value::from(rest.clone()).repr().unwrap(),
        "ExceptionGroup('g', [ExceptionGroup('n', [TypeError(2)]), KeyError(4)])"
    );
    assert!(matched.raisable().unwrap().cause().unwrap().same(&cause));
    assert!(rest.raisable().unwrap().cause().unwrap().same(&cause));
}

#[test]
fn a_whole_match_is_the_same_group() {
    let whole = group(
        ExceptionKind::ExceptionGroup,
        "g",
        vec![exception(ExceptionKind::ValueError, int(1))],
    );
    let [matched, rest] = members(&whole.split(|_| true).unwrap());
    assert!(matched.exception().unwrap().same(&whole));
    assert!(matches!(rest, Value::None));
    let subgroup = whole.subgroup(|e| e.is(ExceptionKind::KeyError)).unwrap();
    assert!(subgroup.is_none());
}

#[test]
fn a_group_nested_deeply_splits_and_drops_without_recursion() {
    const DEPTH: usize = 100_000;

    let mut deep = exception(ExceptionKind::ValueError, int(1))
        .exception()
        .unwrap();
    for _ in 0..DEPTH {
        deep = group(ExceptionKind::ExceptionGroup, "d", vec![deep.into()]);
    }
    let [matched, rest] = members(&deep.split(|e| e.is(ExceptionKind::ValueError)).unwrap());
    assert!(matches!(matched, Value::Object(_)));
    assert!(matches!(rest, Value::None));
    drop(matched);
    drop(deep);
}

#[test]
fn split_needs_a_group() {
    let plain = Exception::raised(ExceptionKind::ValueError, [int(1)]);
    assert!(plain.split(|_| true).is_err());
}

fn two_kinds() -> Exception {
    group(
        ExceptionKind::ExceptionGroup,
        "g",
        vec![
            exception(ExceptionKind::ValueError, int(1)),
            exception(ExceptionKind::TypeError, int(2)),
        ],
    )
}

fn repr(exception: Exception) -> String {
    Value::from(exception).repr().unwrap()
}

#[test]
fn a_bare_raise_merges_back_into_the_original_shape() {
    let mut handled = Unhandled::new(two_kinds());
    let found = handled
        .matched(|e| e.is(ExceptionKind::ValueError))
        .unwrap()
        .unwrap();
    assert_eq!(repr(found.clone()), "ExceptionGroup('g', [ValueError(1)])");
    handled.raised(found);
    let error = handled.finish().unwrap_err();
    assert_eq!(
        repr(error),
        "ExceptionGroup('g', [ValueError(1), TypeError(2)])"
    );
}

#[test]
fn a_raise_with_a_new_mark_stands_beside_the_rest() {
    let mut handled = Unhandled::new(two_kinds());
    let found = handled
        .matched(|e| e.is(ExceptionKind::ValueError))
        .unwrap()
        .unwrap();
    handled.raised(found.raised_anew());
    let error = handled.finish().unwrap_err();
    assert_eq!(
        repr(error),
        "ExceptionGroup('', [ExceptionGroup('g', [ValueError(1)]), ExceptionGroup('g', [TypeError(2)])])"
    );
}

#[test]
fn one_new_exception_with_nothing_left_is_not_wrapped() {
    let original = two_kinds();
    let mut handled = Unhandled::new(original.clone());
    let found = handled.matched(|_| true).unwrap().unwrap();
    assert!(found.same(&original));
    handled.raised(Exception::raised(ExceptionKind::RuntimeError, [text("r")]));
    let error = handled.finish().unwrap_err();
    assert_eq!(error.to_string(), "RuntimeError: r");
}

#[test]
fn an_unmatched_exception_that_is_not_a_group_comes_back_as_it_was() {
    let original = Exception::raised(ExceptionKind::ValueError, [int(1)]).shared();
    let mut handled = Unhandled::new(original.clone());
    assert!(
        handled
            .matched(|e| e.is(ExceptionKind::TypeError))
            .unwrap()
            .is_none()
    );
    let error = handled.finish().unwrap_err();
    assert!(error.same(&original));
}

#[test]
fn a_matched_exception_that_is_not_a_group_is_wrapped_in_a_group() {
    let original = Exception::raised(ExceptionKind::ValueError, [int(1)]).shared();
    let mut handled = Unhandled::new(original);
    let wrapped = handled
        .matched(|e| e.is(ExceptionKind::ValueError))
        .unwrap()
        .unwrap();
    assert_eq!(repr(wrapped), "ExceptionGroup('', (ValueError(1),))");
    assert!(handled.finish().is_ok());
}

#[test]
fn a_changed_cause_makes_a_group_new() {
    let mut handled = Unhandled::new(two_kinds());
    let found = handled
        .matched(|e| e.is(ExceptionKind::ValueError))
        .unwrap()
        .unwrap();
    let cause = Exception::raised(ExceptionKind::KeyError, [text("k")]).shared();
    found.raisable().unwrap().set_cause(Some(cause));
    handled.raised(found);
    let error = handled.finish().unwrap_err();
    assert_eq!(
        repr(error),
        "ExceptionGroup('', [ExceptionGroup('g', [ValueError(1)]), ExceptionGroup('g', [TypeError(2)])])"
    );
}
