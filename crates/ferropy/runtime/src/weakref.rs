//! Weak references to objects of the program's classes (`weakref.ref`).
//!
//! A weak reference holds a non-owning pointer to its referent, so it does not
//! keep the referent alive. Once the last strong handle drops and `__del__`
//! does not keep the object, calling the reference returns `None` and any
//! registered callback runs with the dead reference.

use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::{Rc, Weak},
    result,
};

use crate::{
    AnyObject, Class, Function, Result, Value, compare, deferred, eprintln, function, hash,
    key::Refusal, object::Erased, raise,
};

/// Weak references registered on one object, which run their callbacks when
/// the object drops.
#[derive(Default)]
pub struct WeakRefs {
    plain: RefCell<Option<Weak<Inner>>>,
    callbacks: RefCell<Vec<Weak<Inner>>>,
}

impl WeakRefs {
    /// Drop the plain reference cache and invoke every live callback in
    /// last-registered-first order. Called from `Body::drop`, after the strong
    /// count has reached zero so every reference already sees `None`.
    pub(crate) fn clear(&self) {
        self.plain.replace(None);
        let mut callbacks = self.callbacks.take();
        while let Some(entry) = callbacks.pop() {
            let Some(inner) = entry.upgrade() else {
                continue;
            };
            let Some(callback) = inner.callback.take() else {
                continue;
            };
            let reference = WeakRef(inner);
            if let Err(error) =
                deferred::undeferred(|| callback.call(&mut [Value::WeakRef(reference)]))
            {
                eprintln!("Exception ignored in weakref callback: {error}");
            }
        }
    }
}

enum Target {
    Object(Weak<dyn Erased>),
    Class(Class),
}

struct Inner {
    target: Target,
    callback: RefCell<Option<Function>>,
    hash: Cell<Option<i64>>,
}

/// A weak reference to a Python object, as `weakref.ref` creates.
#[derive(Clone)]
pub struct WeakRef(Rc<Inner>);

impl WeakRef {
    /// Create a weak reference to `object`, with an optional `callback` that
    /// runs once `object` is finalized and dropped.
    ///
    /// # Errors
    ///
    /// Raises `TypeError` if `object` cannot be weakly referenced, or if
    /// `callback` is neither `None` nor callable.
    pub fn new(object: Value, callback: Option<Value>) -> Result<Self> {
        let callback = match callback {
            None | Some(Value::None) => None,
            Some(value) => Some(value.function()?),
        };
        match object {
            Value::Object(object) => {
                let Some(weakrefs) = object.weakrefs() else {
                    return Err(unsupported(object.class().name));
                };
                if callback.is_none()
                    && let Some(existing) = weakrefs.plain.borrow().as_ref().and_then(Weak::upgrade)
                {
                    return Ok(Self(existing));
                }
                let inner = Rc::new(Inner {
                    target: Target::Object(object.downgrade()),
                    callback: RefCell::new(callback),
                    hash: Cell::new(None),
                });
                if inner.callback.borrow().is_some() {
                    weakrefs.callbacks.borrow_mut().push(Rc::downgrade(&inner));
                } else {
                    weakrefs.plain.replace(Some(Rc::downgrade(&inner)));
                }
                Ok(Self(inner))
            }
            Value::Class(class) => Ok(Self(Rc::new(Inner {
                target: Target::Class(class),
                callback: RefCell::new(callback),
                hash: Cell::new(None),
            }))),
            other => Err(unsupported(other.type_name())),
        }
    }

    /// Return the referent if it is still alive, or `None` once it is gone.
    #[must_use]
    pub fn get(&self) -> Option<Value> {
        match &self.0.target {
            Target::Object(weak) => AnyObject::upgrade(weak).map(Value::Object),
            Target::Class(class) => Some(Value::Class(*class)),
        }
    }

    /// Call the weak reference with no arguments, returning the referent or
    /// `None`.
    #[must_use]
    pub fn call(&self) -> Value {
        self.get().unwrap_or(Value::None)
    }

    /// The callback registered on this reference, or `None` if there is none
    /// or the referent is already gone.
    #[must_use]
    pub fn callback(&self) -> Option<Function> {
        self.0.callback.borrow().clone()
    }

    /// Report whether both handles refer to the same weakref object (`is`).
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Compare two weak references as Python's `==` does: identical references
    /// are equal, two live references compare their referents, and a dead
    /// reference equals only itself.
    ///
    /// # Errors
    ///
    /// Raises what comparing the referents raises.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        if self.ptr_eq(other) {
            return Ok(true);
        }
        match (self.get(), other.get()) {
            (Some(left), Some(right)) => compare::matches(&left, &right),
            _ => Ok(false),
        }
    }

    /// Hash the weak reference by hashing its referent and caching the result.
    ///
    /// # Errors
    ///
    /// Raises `TypeError` if the referent is unhashable or has already gone
    /// away without a cached hash.
    pub(crate) fn hash(&self) -> result::Result<i64, Refusal> {
        if let Some(cached) = self.0.hash.get() {
            return Ok(cached);
        }
        let Some(referent) = self.get() else {
            return Err(Refusal::Raised(raise!(
                TypeError,
                "weak object has gone away"
            )));
        };
        let value = hash::hash(&referent)?;
        self.0.hash.set(Some(value));
        Ok(value)
    }

    /// Format the weak reference as `repr` does.
    #[must_use]
    pub fn repr(&self) -> String {
        let addr = Rc::as_ptr(&self.0);
        match self.get() {
            Some(Value::Object(object)) => format!(
                "<weakref at {addr:p}; to '{}' at {:p}>",
                object.class().name,
                object.id()
            ),
            Some(Value::Class(class)) => {
                format!("<weakref at {addr:p}; to 'type' ({})>", class.name())
            }
            Some(other) => format!("<weakref at {addr:p}; to '{}'>", other.type_name()),
            None => format!("<weakref at {addr:p}; dead>"),
        }
    }

    /// Wrap the weak reference as a [`Function`] for dynamic calls.
    pub(crate) fn as_function(&self) -> Function {
        let reference = self.clone();
        Function::new("weakref", move |passed| {
            let [] = function::exact("weakref", [], passed)?;
            Ok(reference.call())
        })
    }
}

impl fmt::Debug for WeakRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

fn unsupported(name: &str) -> crate::Exception {
    raise!(TypeError, "cannot create weak reference to '{name}' object")
}

#[cfg(test)]
mod tests;
