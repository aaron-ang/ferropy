//! What `enum.Enum` gives the classes that inherit from it.

use std::thread::LocalKey;

use crate::{
    Exception, ExceptionKind, Global, Handle, Instance, Object, PyTuple, Python, Result, Value,
    compare, raise,
};

/// The name that holds a member of the enumeration `T`.
pub type Member<T> = &'static LocalKey<Global<Object<T>>>;

/// Format the member `name` as the `__repr__` of `Enum` does.
///
/// # Errors
///
/// Raises what formatting the member's value raises.
pub fn repr(class: &str, name: &str, value: &Value) -> Result<String> {
    Ok(format!("<{class}.{name}: {}>", value.repr()?))
}

/// The objects that `members` hold, which a pass over the class gives.
#[must_use]
pub fn members<T: Instance>(members: &[Member<T>]) -> PyTuple {
    let objects = members.iter().map(|member| Global::get(member));
    PyTuple::new(objects.map(Value::from).collect())
}

/// Find the member with the name `key`, as a subscript of the class does.
///
/// # Errors
///
/// Raises `KeyError` if no member or alias has the name.
pub fn by_name<T: Instance>(names: &[(&str, Member<T>)], key: &str) -> Result<Object<T>> {
    let found = names.iter().find(|(name, _)| *name == key);
    let (_, member) = found
        .ok_or_else(|| Exception::raised(ExceptionKind::KeyError, [Value::from(key.to_owned())]))?;
    Ok(Global::get(member))
}

/// Find the member whose value, which `read` gives, equals `value`, as a call
/// of the class does. A member finds itself. `names` holds the member of each
/// name, so an alias repeats one.
///
/// # Errors
///
/// Raises `ValueError` if no member has the value, and what comparing,
/// hashing or formatting an object raises.
pub fn by_value<T: Instance>(
    members: &[Member<T>],
    names: &[Member<T>],
    value: &Value,
    read: impl Fn(&Object<T>) -> Result<Value>,
    python: Python,
) -> Result<Object<T>> {
    if let Value::Object(object) = value
        && let Some(member) = Object::downcast(object)
    {
        return Ok(member);
    }
    // Python looks the value up in a dict, and ignores a `KeyError` of the
    // value's own methods. After a `TypeError`, it tries each name.
    let found = match by_hash(members, value, &read) {
        Err(error) if error.is(ExceptionKind::KeyError) => None,
        Err(error) if error.is(ExceptionKind::TypeError) => {
            by_equality(names, value, read, python)?
        }
        found => found?,
    };
    found.map_or_else(|| Err(invalid::<T>(value)?), Ok)
}

fn by_hash<T: Instance>(
    members: &[Member<T>],
    value: &Value,
    read: impl Fn(&Object<T>) -> Result<Value>,
) -> Result<Option<Object<T>>> {
    // Only the hash of an object can disagree with its `__eq__`.
    let hash = match value {
        Value::Object(_) | Value::Tuple(_) | Value::Slice(_) => Some(value.hash()?),
        _ => None,
    };
    for member in members {
        let member = Global::get(member);
        let own = read(&member)?;
        if let Some(hash) = &hash
            && own.hash()? != *hash
        {
            continue;
        }
        if compare::matches(&own, value)? {
            return Ok(Some(member));
        }
    }
    Ok(None)
}

fn by_equality<T: Instance>(
    names: &[Member<T>],
    value: &Value,
    read: impl Fn(&Object<T>) -> Result<Value>,
    python: Python,
) -> Result<Option<Object<T>>> {
    for member in names {
        let member = Global::get(member);
        let own = read(&member)?;
        let equal = if python >= Python::V3_13 {
            compare::equal(value, &own)?
        } else {
            compare::equal(&own, value)?
        };
        if equal {
            return Ok(Some(member));
        }
    }
    Ok(None)
}

fn invalid<T: Instance>(value: &Value) -> Result<Exception> {
    let (value, class) = (value.repr()?, T::CLASS.name);
    Ok(raise!(ValueError, "{value} is not a valid {class}"))
}

#[cfg(test)]
mod tests;
