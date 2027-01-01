//! Calls of a class that a variable, a container or a function value holds,
//! which take tagged arguments and check them when they run.

use std::array;

use crate::{
    Class, Complex64, Encoding, Errors, Exception, ExceptionKind, PyBytes, PyDict, PyFrozenSet,
    PyInt, PyList, PyNumber, PyRange, PySet, PySlice, PyTuple, Result, Source, Truth, TryTruth,
    Value, WeakRef,
    arguments::{Arguments, Kind, Parameter},
    function::{self, Passed},
    identity, lazy, object, parse, raise,
};

const OPTIONAL: Kind = Kind::PositionalOnly;

impl Class {
    /// Call the class with positional arguments, as `cls(*arguments)` does.
    ///
    /// # Errors
    ///
    /// Raises what making the object raises, and a type error for arguments
    /// that the class does not take.
    pub fn call(self, arguments: &mut [Value]) -> Result<Value> {
        self.create(arguments.into())
    }

    /// Call the class with positional arguments, then keyword arguments whose
    /// values follow them and whose names are `names`.
    ///
    /// # Errors
    ///
    /// Raises what [`Class::call`] raises.
    pub fn call_named(self, arguments: &mut [Value], names: &[&str]) -> Result<Value> {
        self.create(Passed::new(arguments, names))
    }

    /// Call the class with arguments that a call merged from starred and `**`
    /// arguments.
    ///
    /// # Errors
    ///
    /// Raises what [`Class::call`] raises.
    pub fn call_unpacked(self, arguments: Arguments) -> Result<Value> {
        arguments.passed(|passed| self.create(passed))
    }

    /// Call `type.__call__` on the class with positional arguments, bypassing
    /// a metaclass's `__call__`.
    ///
    /// # Errors
    ///
    /// Raises what [`Class::call`] raises.
    pub fn call_type(self, arguments: &mut [Value]) -> Result<Value> {
        self.create_plain(arguments.into())
    }

    /// Call `type.__call__` on the class with positional and named keyword
    /// arguments, bypassing a metaclass's `__call__`.
    ///
    /// # Errors
    ///
    /// Raises what [`Class::call`] raises.
    pub fn call_type_named(self, arguments: &mut [Value], names: &[&str]) -> Result<Value> {
        self.create_plain(Passed::new(arguments, names))
    }

    /// Call `type.__call__` on the class with merged starred and `**`
    /// arguments, bypassing a metaclass's `__call__`.
    ///
    /// # Errors
    ///
    /// Raises what [`Class::call`] raises.
    pub fn call_type_unpacked(self, arguments: Arguments) -> Result<Value> {
        arguments.passed(|passed| self.create_plain(passed))
    }

    fn create_plain(self, arguments: Passed<'_>) -> Result<Value> {
        if let Self::Program(class) = self
            && let Some(construct) = class.type_construct
        {
            return construct(arguments);
        }
        self.create(arguments)
    }

    pub(crate) fn create(self, arguments: Passed<'_>) -> Result<Value> {
        let name = self.name();
        // A class whose only parameter is positional and has a default.
        let optional = |arguments| -> Result<Option<Value>> {
            let [value] = bind(name, [("object", OPTIONAL)], arguments)?;
            Ok(value)
        };
        Ok(match self {
            Self::NoneType => {
                let [] = function::exact(name, [], arguments)?;
                Value::None
            }
            Self::Object => {
                let [] = function::exact(name, [], arguments)?;
                Value::Object(object::plain())
            }
            Self::Type => {
                if let [Value::Str(_), Value::Tuple(_), Value::Dict(_)] = arguments.leading() {
                    return Err(raise!(
                        NotImplementedError,
                        "creating a class with `type` is not supported"
                    ));
                }
                let [value] =
                    function::exact(name, ["object"], function::unnamed(name, arguments)?)?;
                value.class_of().into()
            }
            Self::EnumType => {
                return Err(raise!(
                    NotImplementedError,
                    "creating a class with `EnumType` is not supported"
                ));
            }
            Self::Iterator(&"zip") => {
                let iterables = function::unnamed(name, arguments)?;
                let passes = iterables.positional().into_iter().map(object::iterate);
                lazy::zip(passes.collect::<Result<_>>()?, false).into()
            }
            Self::Function
            | Self::BuiltinFunction
            | Self::Method
            | Self::Coroutine
            | Self::AsyncGenerator
            | Self::Generator
            | Self::Iterator(_)
            | Self::DictKeys
            | Self::DictValues
            | Self::DictItems => {
                return Err(raise!(TypeError, "cannot create '{name}' instances"));
            }
            Self::Bool => optional(arguments)?
                .map_or(Ok(false), |value| value.try_truth())?
                .into(),
            Self::Int => {
                let parameters = [("x", OPTIONAL), ("base", Kind::Positional)];
                let [value, base] = bind(name, parameters, arguments)?;
                int(value, base)?.into()
            }
            Self::Float => optional(arguments)?
                .map_or(Ok(PyNumber::Float(0.0)), |value| float(&value))?
                .into(),
            Self::Complex => {
                let parameters = [("real", Kind::Positional), ("imag", Kind::Positional)];
                let [real, imaginary] = bind(name, parameters, arguments)?;
                complex(real, imaginary)?.into()
            }
            Self::Str => {
                let parameters = ["object", "encoding", "errors"];
                let [value, encoding, errors] = bind(
                    name,
                    parameters.map(|parameter| (parameter, Kind::Positional)),
                    arguments,
                )?;
                string(value, encoding, errors)?.into()
            }
            Self::Bytes => {
                let parameters = ["source", "encoding", "errors"];
                let [value, encoding, errors] = bind(
                    name,
                    parameters.map(|parameter| (parameter, Kind::Positional)),
                    arguments,
                )?;
                bytes(value, encoding, errors)?.into()
            }
            Self::List => PyList::from_source(source(optional(arguments)?)?)?.into(),
            Self::Tuple => PyTuple::from_source(source(optional(arguments)?)?)?.into(),
            Self::Set => PySet::from_source(source(optional(arguments)?)?)?.into(),
            Self::FrozenSet => PyFrozenSet::from_source(source(optional(arguments)?)?)?.into(),
            Self::Dict => dict(arguments)?.into(),
            Self::WeakRef => weakref(arguments)?.into(),
            Self::Slice => slice(arguments)?.into(),
            Self::Range => create_range(arguments)?,
            Self::Program(class) => {
                if let Some(construct) = class.construct {
                    return construct(arguments);
                }
                let Some(kind) = ExceptionKind::named(class) else {
                    return Err(raise!(TypeError, "cannot create '{name}' instances"));
                };
                Exception::called(kind, name, &arguments)?.into()
            }
        })
    }
}

// Create a `range` instance from positional arguments.
fn create_range(arguments: Passed<'_>) -> Result<Value> {
    let unnamed = function::unnamed("range", arguments)?;
    let range = match unnamed.leading() {
        [] => {
            return Err(raise!(
                TypeError,
                "range expected at least 1 argument, got 0"
            ));
        }
        [end] => PyRange::from_stop(index(end)?),
        [start, end] => PyRange::from_bounds(index(start)?, index(end)?),
        [start, end, step] => PyRange::new(index(start)?, index(end)?, index(step)?)?,
        args => {
            return Err(raise!(
                TypeError,
                "range expected at most 3 arguments, got {}",
                args.len()
            ));
        }
    };
    Ok(range.into())
}

// Take the arguments of a class whose `parameters` all have defaults.
fn slice(arguments: Passed<'_>) -> Result<PySlice> {
    let arguments = function::unnamed("slice", arguments)?;
    let mut positional = arguments.positional().into_iter();
    let count = positional.len();
    match (positional.next(), positional.next(), positional.next()) {
        (Some(upper), None, None) => Ok(PySlice::new(Value::None, upper, Value::None)),
        (Some(lower), Some(upper), None) => Ok(PySlice::new(lower, upper, Value::None)),
        (Some(lower), Some(upper), Some(step)) if count == 3 => {
            Ok(PySlice::new(lower, upper, step))
        }
        _ if count == 0 => Err(raise!(
            TypeError,
            "slice expected at least 1 argument, got 0"
        )),
        _ => Err(raise!(
            TypeError,
            "slice expected at most 3 arguments, got {count}"
        )),
    }
}

// Take the arguments of a class whose `parameters` all have defaults.
fn bind<const N: usize>(
    class: &'static str,
    parameters: [(&'static str, Kind); N],
    arguments: Passed<'_>,
) -> Result<[Option<Value>; N]> {
    let parameters = parameters.map(|(name, kind)| Parameter::new(name, kind, false));
    let mut bound =
        function::collect(class, arguments)?.bind(class, &parameters, &[false; N], 0)?;
    Ok(array::from_fn(|index| bound.take(index)))
}

fn source(value: Option<Value>) -> Result<Source> {
    value.map_or_else(|| Ok(PyTuple::new(Vec::new()).into()), Source::from_value)
}

fn weakref(arguments: Passed<'_>) -> Result<WeakRef> {
    let parameters = [
        Parameter::new("object", OPTIONAL, true),
        Parameter::new("callback", OPTIONAL, false),
    ];
    let mut bound =
        function::collect("ref", arguments)?.bind("ref", &parameters, &[false, false], 0)?;
    let object = bound.take(0).expect("required argument");
    let callback = bound.take(1);
    WeakRef::new(object, callback)
}

fn index(value: &Value) -> Result<PyInt> {
    let index = match value {
        Value::Object(object) => object.index()?,
        Value::Bool(_) | Value::Int(_) => Some(value.to_number()?.integer()?),
        _ => None,
    };
    index.map_or_else(|| object::no_index(value.type_name()), Ok)
}

fn int(value: Option<Value>, base: Option<Value>) -> Result<PyInt> {
    let Some(base) = base else {
        let Some(value) = value else {
            return Ok(PyInt::from(0));
        };
        let ten = PyInt::from(10);
        return match &value {
            Value::Str(text) => parse::int(text, &ten),
            Value::Bytes(text) => parse::int_bytes(text, &ten),
            Value::Object(object) => match object.int()? {
                Some(number) => Ok(number),
                None => match object.index()? {
                    Some(number) => Ok(number),
                    None => object::no_int(value.type_name()),
                },
            },
            _ => match value.as_number() {
                Some(number) => number.truncate(),
                None => object::no_int(value.type_name()),
            },
        };
    };
    let Some(value) = value else {
        return Err(raise!(TypeError, "int() missing string argument"));
    };
    let base = index(&base)?;
    match &value {
        Value::Str(text) => parse::int(text, &base),
        Value::Bytes(text) => parse::int_bytes(text, &base),
        _ => Err(raise!(
            TypeError,
            "int() can't convert non-string with explicit base"
        )),
    }
}

fn float(value: &Value) -> Result<PyNumber> {
    Ok(match value {
        Value::Str(text) => PyNumber::Float(parse::float(text)?),
        Value::Bytes(text) => PyNumber::Float(parse::float_bytes(text)?),
        _ => real(value)?,
    })
}

// The float that `float` makes of a value that is not text.
fn real(value: &Value) -> Result<PyNumber> {
    if let Value::Object(object) = value {
        if let Some(number) = object.float()? {
            return Ok(number);
        }
        if let Some(number) = object.index()? {
            return Ok(PyNumber::Float(number.float()?));
        }
    }
    match value.as_number() {
        Some(number) if !matches!(number, PyNumber::Complex(_)) => {
            Ok(PyNumber::Float(number.float()?))
        }
        _ => object::no_float(value.type_name()),
    }
}

fn complex(first: Option<Value>, second: Option<Value>) -> Result<Complex64> {
    let part = |value: &Value| match value {
        Value::Complex(z) => Ok(PyNumber::Complex(*z)),
        _ => real(value),
    };
    match (first, second) {
        (None, None) => Ok(identity::fresh(Complex64::default())),
        (Some(Value::Str(text)), None) => parse::complex(&text),
        (Some(Value::Str(_)), Some(_)) => Err(raise!(
            TypeError,
            "complex() can't take second arg if first is a string"
        )),
        (_, Some(Value::Str(_))) => {
            Err(raise!(TypeError, "complex() second arg can't be a string"))
        }
        (Some(value), None) => part(&value)?.complex(),
        (first, Some(second)) => {
            let first = first.map_or(Ok(PyNumber::Float(0.0)), |first| part(&first))?;
            first.pair(&part(&second)?)
        }
    }
}

// The names of an encoding and an error handler that the arguments of `str` or
// `bytes` give. Python looks a name up only once a conversion needs it.
struct Codec {
    encoding: Option<String>,
    errors: Option<String>,
}

impl Codec {
    // Check that each name is text without a null character. Return `None`
    // where there are none.
    fn named(encoding: Option<Value>, errors: Option<Value>) -> Result<Option<Self>> {
        let name = |name: Value| {
            let name = name.string()?;
            if name.contains('\0') {
                return Err(raise!(ValueError, "embedded null character"));
            }
            Ok(name)
        };
        let encoding = encoding.map(name).transpose()?;
        let errors = errors.map(name).transpose()?;
        Ok((encoding.is_some() || errors.is_some()).then_some(Self { encoding, errors }))
    }

    // Convert with `run`, which takes the encoding and what to do where it
    // fails.
    fn convert<T>(&self, run: impl Fn(Encoding, Errors) -> Result<T>) -> Result<T> {
        let encoding = match &self.encoding {
            Some(name) => Encoding::named(name)?,
            None => Encoding::Utf8,
        };
        run(encoding, Errors::Strict).or_else(|error| match &self.errors {
            Some(name) => run(encoding, Errors::named(name)?),
            None => Err(error),
        })
    }
}

fn string(value: Option<Value>, encoding: Option<Value>, errors: Option<Value>) -> Result<String> {
    let codec = Codec::named(encoding, errors)?;
    match (value, codec) {
        (None, _) => Ok(String::new()),
        (Some(value), None) => value.to_str(),
        (Some(Value::Bytes(bytes)), Some(_)) if !bytes.truth() => Ok(String::new()),
        (Some(Value::Bytes(bytes)), Some(codec)) => {
            codec.convert(|encoding, errors| bytes.decode(encoding, errors))
        }
        (Some(value), Some(_)) => Err(raise!(
            TypeError,
            "decoding to str: need a bytes-like object, {} found",
            value.type_name()
        )),
    }
}

// Unlike `str`, `bytes` has no default encoding.
fn bytes(value: Option<Value>, encoding: Option<Value>, errors: Option<Value>) -> Result<PyBytes> {
    let codec = Codec::named(encoding, errors)?;
    match (value, codec) {
        (None, None) => Ok(PyBytes::default()),
        (Some(value), None) => PyBytes::from_value(value),
        (Some(Value::Str(text)), Some(codec)) if codec.encoding.is_some() => {
            codec.convert(|encoding, errors| PyBytes::encode(&text, encoding, errors))
        }
        (_, Some(_)) => Err(raise!(TypeError, "`bytes` needs a string with an encoding")),
    }
}

// Make a dict from a mapping or the pairs of an iterable, then the keyword
// arguments.
fn dict(arguments: Passed<'_>) -> Result<PyDict> {
    let parameters = [
        Parameter::new("object", OPTIONAL, false),
        Parameter::new("kwargs", Kind::Keywords, false),
    ];
    let mut bound =
        function::collect("dict", arguments)?.bind("dict", &parameters, &[false; 2], 0)?;
    let dict = PyDict::new();
    match bound.take(0) {
        None => {}
        Some(Value::Object(object)) if object.merge(&dict)? => {}
        Some(source) => dict.update_pairs(Source::from_value(source)?)?,
    }
    if let Some(Value::Dict(keywords)) = bound.take(1) {
        dict.update(&keywords)?;
    }
    Ok(dict)
}
