//! Hashable values as dict keys and set elements.

use std::{hash::BuildHasher, result};

use foldhash::fast::RandomState;

use crate::{Exception, Result, Value, compare, hash, raise};

/// A hashable dict key or set element with its Python hash, which a `__hash__`
/// computes only once.
#[derive(Debug, Clone)]
pub(crate) struct Key {
    value: Value,
    hash: i64,
}

impl Key {
    /// Hash `value`, or report why that fails.
    #[inline]
    pub(crate) fn checked(value: Value) -> result::Result<Self, Refusal> {
        let hash = hash::hash(&value)?;
        Ok(Self { value, hash })
    }

    /// Hash `value` to store it as `role`. The unhashable error names the
    /// type of `value`.
    #[inline]
    pub(crate) fn stored(value: Value, role: &str) -> Result<Self> {
        if let Value::Int(n) = &value {
            let hash = hash::int(n);
            return Ok(Self { value, hash });
        }
        Self::stored_other(value, role)
    }

    fn stored_other(value: Value, role: &str) -> Result<Self> {
        let name = value.type_name();
        Self::checked(value).map_err(|refusal| match refusal {
            Refusal::Unhashable(part) => raise!(
                TypeError,
                "cannot use '{name}' as {role} (unhashable type: '{part}')"
            ),
            Refusal::Raised(error) => error,
        })
    }

    pub(crate) fn value(&self) -> &Value {
        &self.value
    }

    pub(crate) fn into_value(self) -> Value {
        self.value
    }

    pub(crate) fn hash(&self) -> i64 {
        self.hash
    }

    /// Report whether a stored key and `other` match by identity or equality,
    /// as in the lookups of `CPython`. If an `__eq__` has to decide, set
    /// `undecided` instead.
    #[inline]
    pub(crate) fn matches(&self, other: &Self, undecided: &mut bool) -> bool {
        match (&self.value, &other.value) {
            (Value::Int(x), Value::Int(y)) => x == y,
            _ if self.hash != other.hash => false,
            (a, b) => compare::key_equal(a, b).unwrap_or_else(|| {
                *undecided = true;
                false
            }),
        }
    }
}

/// Spread a Python hash over the buckets of a set under a key fixed for the
/// thread, so that sets agree on where each element goes.
#[inline]
pub(crate) fn spread(hash: i64) -> u64 {
    thread_local! {
        static STATE: RandomState = RandomState::default();
    }
    STATE.with(|state| state.hash_one(hash))
}

/// Why a value has no hash.
#[derive(Debug, Clone)]
pub(crate) enum Refusal {
    /// The type of an unhashable object, possibly inside a tuple.
    Unhashable(&'static str),
    /// What a `__hash__` raised.
    Raised(Exception),
}

impl From<Refusal> for Exception {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Unhashable(name) => raise!(TypeError, "unhashable type: '{name}'"),
            Refusal::Raised(error) => error,
        }
    }
}

/// A table lookup reached a key that only an `__eq__` can compare, which must
/// not run while the table is borrowed.
#[derive(Debug)]
pub(crate) struct Undecided;

/// Find a key in a table with `find`, which passes its argument to
/// [`Key::matches`]. Fail if an `__eq__` has to decide.
#[inline]
pub(crate) fn probe(
    find: impl FnOnce(&mut bool) -> Option<usize>,
) -> result::Result<Option<usize>, Undecided> {
    let mut undecided = false;
    match find(&mut undecided) {
        None if undecided => Err(Undecided),
        found => Ok(found),
    }
}

/// The stored keys with the hash of a key and their positions, in a table that
/// had changed `changes` times.
pub(crate) struct Candidates {
    pub(crate) keys: Vec<(usize, Key)>,
    pub(crate) changes: u64,
}

/// Find the position of `key` in a table by running `__eq__` where one has to
/// decide. `probe` looks for the key without that. If an `__eq__` changes the
/// table, as `changes` then tells, the lookup starts again.
///
/// # Errors
/// Raises what an `__eq__` raises.
#[cold]
pub(crate) fn find(
    key: &Key,
    probe: impl Fn() -> result::Result<Option<usize>, Candidates>,
    changes: impl Fn() -> u64,
) -> Result<Option<usize>> {
    'lookup: loop {
        let candidates = match probe() {
            Ok(found) => return Ok(found),
            Err(candidates) => candidates,
        };
        for (position, stored) in candidates.keys {
            let equal = compare::matches(&stored.value, &key.value)?;
            if changes() != candidates.changes {
                continue 'lookup;
            }
            if equal {
                return Ok(Some(position));
            }
        }
        return Ok(None);
    }
}
