//! Hashable values as dict keys and set elements.

use std::{
    convert::Infallible,
    hash::{self, BuildHasher, Hash, Hasher},
    mem, result,
};

use foldhash::fast::RandomState;
use num_bigint::BigInt;
use num_traits::FromPrimitive;

use crate::{Exception, PyInt, PyTuple, Result, Value, compare, raise};

/// A hashable dict key or set element. Equal keys hash equally across
/// `bool`, `int`, `float` and `complex`, as in Python.
#[derive(Debug, Clone)]
pub(crate) struct Key(pub(crate) Value);

impl Key {
    /// Wrap `value`, or name the type of its first unhashable part.
    pub(crate) fn checked(value: Value) -> result::Result<Self, Unhashable> {
        walk(&value, |value| match value {
            Value::List(_) | Value::Dict(_) | Value::Set(_) => Err(Unhashable(value.type_name())),
            _ => Ok(()),
        })?;
        Ok(Self(value))
    }

    /// Wrap `value` to store it as `role`. The unhashable error names the
    /// type of `value`.
    pub(crate) fn stored(value: Value, role: &str) -> Result<Self> {
        let name = value.type_name();
        Self::checked(value).map_err(|error| {
            raise!(
                TypeError,
                "cannot use '{name}' as {role} (unhashable type: '{}')",
                error.0
            )
        })
    }

    /// The hash that every set and `hash` use.
    pub(crate) fn shared_hash(&self) -> u64 {
        shared_hash(self)
    }
}

/// Hash `value` under a key fixed for the thread, so that sets agree on
/// where each element goes.
pub(crate) fn shared_hash(value: &impl Hash) -> u64 {
    thread_local! {
        static STATE: RandomState = RandomState::default();
    }
    STATE.with(|state| state.hash_one(value))
}

/// The type of an object that cannot be hashed, as `unhashable type` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unhashable(pub(crate) &'static str);

pub(crate) fn unhashable(Unhashable(name): Unhashable) -> Exception {
    raise!(TypeError, "unhashable type: '{name}'")
}

// Visit `value` and its nested tuple elements in preorder, stopping at the
// first error. A heap stack keeps deep keys from overflowing.
fn walk<'a, E>(
    value: &'a Value,
    mut visit: impl FnMut(&'a Value) -> result::Result<(), E>,
) -> result::Result<(), E> {
    visit(value)?;
    match value {
        Value::Tuple(tuple) => walk_items(tuple, visit),
        _ => Ok(()),
    }
}

// Out of line to keep non-tuple keys fast.
#[inline(never)]
fn walk_items<'a, E>(
    tuple: &'a PyTuple,
    mut visit: impl FnMut(&'a Value) -> result::Result<(), E>,
) -> result::Result<(), E> {
    let mut entered = Vec::new();
    let mut items = tuple.values().iter();
    loop {
        let Some(item) = items.next() else {
            match entered.pop() {
                Some(outer) => {
                    items = outer;
                    continue;
                }
                None => return Ok(()),
            }
        };
        visit(item)?;
        if let Value::Tuple(inner) = item {
            // Entering a last element saves no place, so `((x,),)` never
            // allocates.
            let rest = mem::replace(&mut items, inner.values().iter());
            if !rest.as_slice().is_empty() {
                entered.push(rest);
            }
        }
    }
}

// An integral number hashes as the equal integer. Other values hash their bits.
fn hash_real<H: Hasher>(f: f64, state: &mut H) {
    if f.is_finite() && f.fract() == 0.0 {
        let n = BigInt::from_f64(f).expect("finite integral floats convert exactly");
        PyInt::from(n).hash(state);
    } else {
        f.to_bits().hash(state);
    }
}

// Hash text or bytes with SipHash under a key fixed for the thread, as CPython
// does, so input cannot be crafted to collide. foldhash then mixes the
// result like any number.
fn keyed_hash(value: &(impl Hash + ?Sized)) -> u64 {
    thread_local! {
        static SIP: hash::RandomState = hash::RandomState::new();
    }
    SIP.with(|sip| sip.hash_one(value))
}

// Hash a key's values in preorder. Each tuple adds its length, so
// `((1,), 2)` and `((1, 2),)` hash apart.
fn hash_value<H: Hasher>(value: &Value, state: &mut H) {
    let Ok(()) = walk(value, |value| {
        hash_one(value, state);
        Ok::<(), Infallible>(())
    });
}

// Integer keys bypass the tuple walk but must hash like equal numeric keys.
const NUMBER_TAG: u8 = 3;

fn hash_one<H: Hasher>(value: &Value, state: &mut H) {
    match value {
        Value::None => 0_u8.hash(state),
        Value::Str(s) => {
            1_u8.hash(state);
            keyed_hash(s).hash(state);
        }
        Value::Bytes(bytes) => {
            5_u8.hash(state);
            keyed_hash(bytes.contents()).hash(state);
        }
        Value::Tuple(tuple) => {
            2_u8.hash(state);
            tuple.values().len().hash(state);
        }
        Value::FrozenSet(set) => {
            4_u8.hash(state);
            set.hash().hash(state);
        }
        Value::Object(object) => {
            5_u8.hash(state);
            object.id().hash(state);
        }
        Value::Function(function) => {
            6_u8.hash(state);
            function.hash(state);
        }
        number => {
            NUMBER_TAG.hash(state);
            match number {
                Value::Bool(b) => PyInt::from(i64::from(*b)).hash(state),
                Value::Int(n) => n.hash(state),
                Value::Float(f) => hash_real(*f, state),
                Value::Complex(z) if z.im == 0.0 => hash_real(z.re, state),
                Value::Complex(z) => {
                    z.re.to_bits().hash(state);
                    z.im.to_bits().hash(state);
                }
                // Lists, dicts and sets are unhashable, so they never become
                // keys.
                _ => {}
            }
        }
    }
}

impl Hash for Key {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        if let Value::Int(n) = &self.0 {
            NUMBER_TAG.hash(state);
            n.hash(state);
        } else {
            hash_value(&self.0, state);
        }
    }
}

// Keys match by identity or equality, as `CPython`'s dict lookup does.
impl PartialEq for Key {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Value::Int(x), Value::Int(y)) => x == y,
            (a, b) => compare::key_equal(a, b),
        }
    }
}

impl Eq for Key {}
