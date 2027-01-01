use super::Class;
use crate::{
    Description, ExceptionKind, Function, Instance, Object, Order, PyBytes, PyDict, PyInt, PyList,
    PySet, PyTuple, Python, Value, compare, raise,
};

static A: Description = Description {
    name: "A",
    module: "__main__",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

// Same name as `A`, but a different class.
static B: Description = Description {
    name: "A",
    module: "__main__",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

static SUB: Description = Description {
    name: "Sub",
    module: "__main__",
    bases: &[&A],
    construct: None,
    members: None,
    ..Description::PLAIN
};

static POINT: Description = Description {
    name: "Point",
    module: "__main__",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

#[derive(Default)]
struct Point;

impl Instance for Point {
    const CLASS: &'static Description = &POINT;
}

fn int(value: i64) -> Value {
    Value::from(PyInt::from(value))
}

fn function() -> Value {
    Value::Function(Function::new("f", |_| Ok(Value::None)))
}

#[test]
fn classes_fit_in_two_words() {
    assert!(size_of::<Class>() <= 2 * size_of::<usize>());
}

#[test]
fn builtin_classes_have_names_modules_and_reprs() {
    assert_eq!(Class::Int.name(), "int");
    assert_eq!(Class::Int.module(), "builtins");
    assert_eq!(Class::Int.repr(), "<class 'int'>");
    assert_eq!(Class::NoneType.repr(), "<class 'NoneType'>");
    assert_eq!(Class::Object.repr(), "<class 'object'>");
    assert_eq!(Class::Type.repr(), "<class 'type'>");
    assert_eq!(Class::Function.repr(), "<class 'function'>");
    assert_eq!(
        Class::BuiltinFunction.repr(),
        "<class 'builtin_function_or_method'>"
    );
    assert_eq!(Class::Method.repr(), "<class 'method'>");
}

#[test]
fn built_in_exceptions_have_no_module_prefix() {
    let class = Class::Program(ExceptionKind::ValueError.class());
    assert_eq!(class.name(), "ValueError");
    assert_eq!(class.module(), "builtins");
    assert_eq!(class.repr(), "<class 'ValueError'>");
}

#[test]
fn program_classes_show_their_module() {
    let class = Class::Program(&A);
    assert_eq!(class.name(), "A");
    assert_eq!(class.module(), "__main__");
    assert_eq!(class.repr(), "<class '__main__.A'>");
}

#[test]
fn classes_are_equal_only_to_themselves() {
    assert_eq!(Class::Int, Class::Int);
    assert_ne!(Class::Int, Class::Bool);
    assert_ne!(Class::Object, Class::Type);
    assert_eq!(Class::Program(&A), Class::Program(&A));
    assert_ne!(Class::Program(&A), Class::Program(&B));
    assert_ne!(Class::Program(&A), Class::Program(&SUB));
    assert_ne!(Class::Program(&A), Class::Int);
    assert_ne!(
        Class::Program(ExceptionKind::Exception.class()),
        Class::Object
    );
}

#[test]
fn bool_is_a_subclass_of_int_and_everything_of_object() {
    assert!(Class::Bool.is_subclass(&[Class::Int]));
    assert!(!Class::Int.is_subclass(&[Class::Bool]));
    assert!(Class::Bool.is_subclass(&[Class::Bool]));
    assert!(Class::Int.is_subclass(&[Class::Object]));
    assert!(Class::Program(&A).is_subclass(&[Class::Object]));
    assert!(Class::Type.is_subclass(&[Class::Object]));
    assert!(!Class::Object.is_subclass(&[Class::Int]));
    assert!(!Class::Int.is_subclass(&[Class::Str, Class::Float]));
    assert!(Class::Int.is_subclass(&[Class::Str, Class::Int]));
    assert!(!Class::Program(&A).is_subclass(&[Class::Int]));
    assert!(!Class::Int.is_subclass(&[Class::Program(&A)]));
}

#[test]
fn program_classes_are_subclasses_of_their_bases() {
    assert!(Class::Program(&SUB).is_subclass(&[Class::Program(&A)]));
    assert!(!Class::Program(&A).is_subclass(&[Class::Program(&SUB)]));
    assert!(!Class::Program(&SUB).is_subclass(&[Class::Program(&B)]));
    assert!(
        Class::Program(ExceptionKind::ValueError.class())
            .is_subclass(&[Class::Program(ExceptionKind::Exception.class())])
    );
}

#[test]
fn values_hold_classes_and_unbox_them() {
    let value = Value::from(Class::Int);
    assert_eq!(value.type_name(), "type");
    assert_eq!(value.clone().class(), Ok(Class::Int));
    assert_eq!(
        int(1).class().unwrap_err(),
        raise!(TypeError, "expected a class, got int")
    );
}

#[test]
fn class_of_gives_the_type_of_every_kind() {
    assert_eq!(Value::None.class_of(), Class::NoneType);
    assert_eq!(Value::Bool(true).class_of(), Class::Bool);
    assert_eq!(int(1).class_of(), Class::Int);
    assert_eq!(Value::Str(String::new()).class_of(), Class::Str);
    assert_eq!(Value::Tuple(PyTuple::new(vec![])).class_of(), Class::Tuple);
    assert_eq!(function().class_of(), Class::Function);
    assert_eq!(Value::from(Class::Int).class_of(), Class::Type);
    let object = Value::from(Object::new(Point));
    assert_eq!(object.class_of(), Class::Program(&POINT));
}

#[test]
fn isinstance_tests_the_class_of_each_value() {
    assert!(Value::None.is_instance(&[Class::NoneType]));
    assert!(Value::None.is_instance(&[Class::Object]));
    assert!(!Value::None.is_instance(&[Class::Int]));
    assert!(Value::Bool(true).is_instance(&[Class::Int]));
    assert!(!int(1).is_instance(&[Class::Bool]));
    assert!(Value::from(Class::Int).is_instance(&[Class::Type]));
    assert!(Value::from(Class::Int).is_instance(&[Class::Object]));
    assert!(!Value::from(Class::Int).is_instance(&[Class::Int]));
    assert!(function().is_instance(&[Class::Function]));
    let object = Value::from(Object::new(Point));
    assert!(object.is_instance(&[Class::Program(&POINT)]));
    assert!(object.is_instance(&[Class::Object]));
    assert!(!object.is_instance(&[Class::Program(&A)]));
}

#[test]
fn equal_classes_are_the_same_object_for_is() {
    assert!(Value::from(Class::Int).is(&Value::from(Class::Int)));
    assert!(!Value::from(Class::Int).is(&Value::from(Class::Bool)));
    assert!(!Value::from(Class::Program(&A)).is(&Value::from(Class::Program(&B))));
    assert!(!Value::from(Class::Int).is(&Value::None));
}

#[test]
fn classes_compare_by_identity() {
    assert!(
        Value::from(Class::Int)
            .equals(&Value::from(Class::Int))
            .unwrap()
    );
    assert!(
        !Value::from(Class::Int)
            .equals(&Value::from(Class::Bool))
            .unwrap()
    );
    assert!(!Value::from(Class::Int).equals(&int(1)).unwrap());
    assert!(
        Value::from(Class::Program(&A))
            .not_equals(&Value::from(Class::Program(&B)))
            .unwrap()
    );
}

#[test]
fn classes_do_not_order_or_take_length_or_iteration() {
    let class = Value::from(Class::Int);
    assert_eq!(
        compare::order(&class, &class, Order::Lt).unwrap_err(),
        raise!(
            TypeError,
            "'<' not supported between instances of 'type' and 'type'"
        )
    );
    assert_eq!(
        class.length().unwrap_err(),
        raise!(TypeError, "object of type 'type' has no len()")
    );
    assert_eq!(
        class.clone().iterable().err().unwrap(),
        raise!(TypeError, "expected an iterable, got type")
    );
}

#[test]
fn classes_format_as_their_repr_and_reject_a_format_spec() {
    let class = Value::from(Class::Int);
    assert_eq!(class.repr().unwrap(), "<class 'int'>");
    assert_eq!(class.to_str().unwrap(), "<class 'int'>");
    assert_eq!(
        Value::from(Class::Program(&A)).repr().unwrap(),
        "<class '__main__.A'>"
    );
    assert_eq!(class.format("", Python::V3_14).unwrap(), "<class 'int'>");
    assert_eq!(
        class.format("x", Python::V3_14).unwrap_err(),
        raise!(
            TypeError,
            "unsupported format string passed to type.__format__"
        )
    );
    let list = Value::List(PyList::new(vec![class]));
    assert_eq!(list.repr().unwrap(), "[<class 'int'>]");
}

#[test]
fn classes_are_always_true() {
    assert!(Value::from(Class::NoneType).truth());
    assert!(Value::from(Class::Program(&A)).truth());
}

#[test]
fn classes_hash_by_identity_and_key_dicts_and_sets() {
    assert_eq!(
        Value::from(Class::Program(&A)).hash().unwrap(),
        Value::from(Class::Program(&A)).hash().unwrap()
    );
    let dict = PyDict::new();
    dict.set(Value::from(Class::Program(&A)), int(1)).unwrap();
    dict.set(Value::from(Class::Program(&B)), int(2)).unwrap();
    dict.set(Value::from(Class::Int), int(3)).unwrap();
    assert_eq!(dict.length(), PyInt::from(3_i64));
    assert_eq!(
        dict.get(Value::from(Class::Program(&A)))
            .unwrap()
            .repr()
            .unwrap(),
        "1"
    );
    assert_eq!(
        dict.get(Value::from(Class::Program(&B)))
            .unwrap()
            .repr()
            .unwrap(),
        "2"
    );
    let set = PySet::new();
    set.add(Value::from(Class::Int)).unwrap();
    set.add(Value::from(Class::Int)).unwrap();
    set.add(Value::from(Class::Bool)).unwrap();
    assert_eq!(set.len(), 2);
    assert!(set.contains(&Value::from(Class::Int)).unwrap());
    assert!(!set.contains(&Value::from(Class::Program(&A))).unwrap());
}

fn call(class: Class, arguments: &mut [Value]) -> String {
    match class.call(arguments) {
        Ok(value) => value.repr().unwrap(),
        Err(error) => error.to_string(),
    }
}

fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

#[test]
fn builtin_classes_convert_their_argument() {
    let int = |n: i64| Value::Int(n.into());
    assert_eq!(call(Class::Int, &mut [text(" 12 ")]), "12");
    assert_eq!(call(Class::Int, &mut [text("ff"), int(16)]), "255");
    assert_eq!(call(Class::Int, &mut [Value::Float(2.9)]), "2");
    assert_eq!(call(Class::Float, &mut [Value::Bool(true)]), "1.0");
    assert_eq!(call(Class::Bool, &mut [text("")]), "False");
    assert_eq!(call(Class::Complex, &mut [int(1), int(2)]), "(1+2j)");
    assert_eq!(call(Class::Str, &mut [int(3)]), "'3'");
    assert_eq!(call(Class::Bytes, &mut [int(2)]), "b'\\x00\\x00'");
    assert_eq!(call(Class::List, &mut [text("ab")]), "['a', 'b']");
    assert_eq!(call(Class::Type, &mut [int(1)]), "<class 'int'>");
    assert_eq!(call(Class::NoneType, &mut []), "None");
}

#[test]
fn builtin_classes_without_arguments_are_empty() {
    let empty = [
        (Class::Int, "0"),
        (Class::Float, "0.0"),
        (Class::Bool, "False"),
        (Class::Complex, "0j"),
        (Class::Str, "''"),
        (Class::Bytes, "b''"),
        (Class::List, "[]"),
        (Class::Tuple, "()"),
        (Class::Dict, "{}"),
        (Class::Set, "set()"),
        (Class::FrozenSet, "frozenset()"),
    ];
    for (class, expected) in empty {
        assert_eq!(call(class, &mut []), expected);
    }
}

#[test]
fn dict_takes_pairs_and_keywords() {
    let pair = |key: &str, value: i64| {
        Value::Tuple(PyTuple::new(vec![text(key), Value::Int(value.into())]))
    };
    let pairs = Value::List(PyList::new(vec![pair("a", 1), pair("b", 2)]));
    let made = Class::Dict
        .call_named(&mut [pairs, Value::None], &["b"])
        .unwrap();
    assert_eq!(made.repr().unwrap(), "{'a': 1, 'b': None}");
    let short = Value::List(PyList::new(vec![text("a")]));
    assert_eq!(
        call(Class::Dict, &mut [short]),
        "ValueError: dictionary update sequence element #0 has length 1; 2 is required"
    );
}

#[test]
fn names_of_codecs_reach_str_and_bytes() {
    let bytes = Value::Bytes(PyBytes::new(b"\xe9"));
    let mut arguments = [bytes, text("Latin-1")];
    assert_eq!(
        Class::Str
            .call_named(&mut arguments, &["encoding"])
            .unwrap()
            .repr()
            .unwrap(),
        "'\u{e9}'"
    );
    assert_eq!(
        call(Class::Bytes, &mut [text("a"), text("rot13")]),
        "LookupError: unknown encoding: rot13"
    );
}

#[test]
fn wrong_arguments_raise_a_type_error() {
    let mut classes = [
        call(Class::Int, &mut [Value::None]),
        call(Class::Float, &mut [Value::None]),
        call(Class::List, &mut [Value::None]),
        call(Class::Bool, &mut [Value::None, Value::None]),
        call(Class::Function, &mut []),
        call(Class::Program(&A), &mut []),
    ];
    classes.sort();
    for error in classes {
        assert!(error.starts_with("TypeError: "), "{error}");
    }
}

#[test]
fn a_builtin_exception_keeps_its_arguments() {
    let class = Class::Program(ExceptionKind::ValueError.class());
    assert_eq!(
        call(class, &mut [text("x"), Value::None]),
        "ValueError('x', None)"
    );
}

#[test]
fn a_function_that_calls_a_class_is_the_class() {
    let function = Function::from(Class::Int);
    assert_eq!(function, Function::from(Class::Int));
    assert_ne!(function, Function::from(Class::Str));
    assert_ne!(function, Function::builtin("int", |_| Ok(Value::None)));
    assert_eq!(function.repr(), "<class 'int'>");
    assert_eq!(
        function.call(&mut [text("7")]).unwrap().repr().unwrap(),
        "7"
    );
    assert!(matches!(Value::from(function), Value::Class(Class::Int)));
}

#[test]
fn object_makes_an_object_of_its_own() {
    let made = Class::Object.call(&mut []).unwrap();
    assert_eq!(made.class_of(), Class::Object);
    assert!(made.is(&made.clone()));
    assert!(!made.is(&Class::Object.call(&mut []).unwrap()));
}

fn exception(kind: ExceptionKind) -> Value {
    Class::Program(kind.class()).into()
}

fn tuple(items: Vec<Value>) -> Value {
    Value::Tuple(PyTuple::new(items))
}

#[test]
fn class_tests_reach_into_nested_tuples() {
    let classes = tuple(vec![
        Class::Str.into(),
        tuple(vec![Class::Program(&A).into()]),
        Value::None,
    ]);
    assert_eq!(Class::Program(&SUB).is_subclass_of(&classes), Ok(true));
    assert_eq!(text("a").is_instance_of(&classes), Ok(true));
    assert_eq!(int(1).is_instance_of(&tuple(vec![])), Ok(false));
    // Only a test that reaches the item that is not a class raises.
    let error = raise!(
        TypeError,
        "a class test needs a class or a tuple of classes"
    );
    assert_eq!(int(1).is_instance_of(&classes), Err(error));
}

#[test]
fn except_clauses_take_exception_classes_and_flat_tuples_of_them() {
    let classes = tuple(vec![
        exception(ExceptionKind::KeyError),
        exception(ExceptionKind::OSError),
    ]);
    assert_eq!(Class::matched(&classes).unwrap().len(), 2);
    for other in [
        Class::Int.into(),
        Class::Program(&A).into(),
        Value::None,
        tuple(vec![classes]),
    ] {
        assert!(Class::matched(&other).is_err());
    }
    let group = exception(ExceptionKind::ExceptionGroup);
    assert!(Class::matched(&group).is_ok());
    assert!(Class::matched_in_group(&group).is_err());
    assert!(Class::matched_in_group(&exception(ExceptionKind::Exception)).is_ok());
}

#[test]
fn a_held_exception_class_checks_what_it_takes() {
    let call = |kind: ExceptionKind, arguments: &mut [Value]| {
        call(Class::Program(kind.class()), arguments)
    };
    let errors = Value::List(PyList::new(vec![
        Class::Program(ExceptionKind::KeyError.class())
            .call(&mut [int(1)])
            .unwrap(),
    ]));
    assert_eq!(
        call(ExceptionKind::ExceptionGroup, &mut [text("m"), errors]),
        "ExceptionGroup('m', [KeyError(1)])"
    );
    assert!(call(ExceptionKind::ExceptionGroup, &mut [text("m")]).starts_with("TypeError"));
    assert_eq!(
        call(ExceptionKind::FileNotFoundError, &mut [int(2), text("x")]),
        "NotImplementedError: creating `FileNotFoundError` with several arguments"
    );
    assert!(call(ExceptionKind::UnicodeDecodeError, &mut []).starts_with("TypeError"));
}

#[test]
fn a_held_type_refuses_to_create_a_class() {
    let call = |arguments: &mut [Value]| Class::Type.call(arguments).unwrap_err();
    let (bases, body) = (PyTuple::new(Vec::new()), PyDict::new());
    assert_eq!(
        call(&mut [text("A"), bases.into(), body.into()]),
        raise!(
            NotImplementedError,
            "creating a class with `type` is not supported"
        )
    );
    assert_eq!(
        call(&mut [int(1), int(2), int(3)]).kind(),
        ExceptionKind::TypeError
    );
}

#[test]
fn a_held_exception_class_rejects_keywords() {
    let call = |kind: ExceptionKind| {
        let class = Class::Program(kind.class());
        class.call_named(&mut [text("a")], &["name"]).unwrap_err()
    };
    assert_eq!(
        call(ExceptionKind::NameError),
        raise!(
            NotImplementedError,
            "creating `NameError` with the keyword argument 'name'"
        )
    );
    assert_eq!(
        call(ExceptionKind::ValueError),
        raise!(TypeError, "ValueError() got an unexpected keyword argument")
    );
}

#[test]
fn metaclass_class_of_is_subclass_and_creating_stack() {
    static META: Description = Description {
        name: "Meta",
        module: "__main__",
        bases: &[],
        is_metaclass: true,
        ..Description::PLAIN
    };
    static WITH_META: Description = Description {
        name: "WithMeta",
        module: "__main__",
        bases: &[],
        metaclass: Some(&META),
        ..Description::PLAIN
    };
    let meta = Class::Program(&META);
    let cls = Class::Program(&WITH_META);

    assert_eq!(cls.class_of(), meta);
    assert_eq!(meta.class_of(), Class::Type);
    assert!(meta.is_subclass(&[Class::Type]));
    assert!(Value::Class(cls).is_instance(&[meta]));
    assert!(Value::Class(cls).is_instance(&[Class::Type]));

    assert!(Class::creating().is_err());
    let created = cls.creating_class(Class::creating).unwrap();
    assert_eq!(created, cls);
    assert!(Class::creating().is_err());
}
