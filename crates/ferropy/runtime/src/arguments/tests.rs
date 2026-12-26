use crate::{Exception, PyDict, PyInt, Value, raise};

use super::{Keywords, Kind, Parameter};

const PARAMETERS: [Parameter; 3] = [
    Parameter::new("a", Kind::PositionalOnly, true),
    Parameter::new("b", Kind::Positional, true),
    Parameter::new("c", Kind::KeywordOnly, true),
];

fn keywords(names: &[&str]) -> Keywords {
    let pairs = names
        .iter()
        .map(|name| (Value::Str((*name).to_owned()), Value::Int(PyInt::from(1))))
        .collect();
    let mut keywords = Keywords::new("m.f");
    keywords
        .unpack(&PyDict::from_pairs(pairs).unwrap())
        .unwrap();
    keywords
}

fn bind(names: &[&str], given: [bool; 3]) -> Exception {
    keywords(names).bind("f", &PARAMETERS, &given).unwrap_err()
}

#[test]
fn errors_name_the_arguments() {
    assert_eq!(
        bind(&["x"], [true, true, true]),
        raise!(TypeError, "f() got an unexpected keyword argument 'x'")
    );
    assert_eq!(
        bind(&["x"], [false, false, false]),
        raise!(TypeError, "f() got an unexpected keyword argument 'x'")
    );
    assert_eq!(
        bind(&["x", "a"], [true, true, true]),
        raise!(
            TypeError,
            "f() got some positional-only arguments passed as keyword arguments: 'a'"
        )
    );
    assert_eq!(
        bind(&["b"], [true, true, true]),
        raise!(TypeError, "f() got multiple values for argument 'b'")
    );
    assert_eq!(
        bind(&[], [false, false, false]),
        raise!(
            TypeError,
            "f() missing 2 required positional arguments: 'a' and 'b'"
        )
    );
    assert_eq!(
        bind(&["b"], [true, false, false]),
        raise!(
            TypeError,
            "f() missing 1 required keyword-only argument: 'c'"
        )
    );
    let mut repeated = keywords(&["b"]);
    assert_eq!(
        repeated.named(&["b"]).unwrap_err(),
        raise!(
            TypeError,
            "m.f got multiple values for keyword argument 'b'"
        )
    );
}
