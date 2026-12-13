//! Python object identity for NaN floats, kept in the NaN payload bits.
//!
//! `CPython` compares container elements by identity before `==`, so the same
//! NaN object matches itself in `in`, container equality and dict lookup, while
//! a distinct NaN does not. Floats stay native `f64` here, and copies, moves and
//! boxing preserve every bit, so the payload can carry the object's identity.
//! Only NaN needs it: other floats that are bit-identical are also equal.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Complex64, PyNumber};

const SIGN: u64 = 1 << 63;
const QUIET_NAN: u64 = 0x7ff8_0000_0000_0000;
// Payloads below this bit come from the counter. Constant sites set it.
const CONSTANT: u64 = 1 << 50;
const ID: u64 = CONSTANT - 1;

// A plain static needs `Sync`. A relaxed atomic add compiles to an ordinary add.
static NEXT: AtomicU64 = AtomicU64::new(1);

fn tag(value: f64, id: u64) -> f64 {
    if value.is_nan() {
        f64::from_bits(value.to_bits() & SIGN | QUIET_NAN | id)
    } else {
        value
    }
}

fn next_id() -> u64 {
    // Zero marks an untagged NaN, so the counter skips it when it wraps.
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed) & ID;
        if id != 0 {
            return id;
        }
    }
}

/// Report whether two floats are the same Python object, as far as that is
/// observable. A NaN that no operation tagged, such as `f64::NAN`, is never
/// identical to anything.
pub(crate) fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() && (!a.is_nan() || a.to_bits() & (CONSTANT | ID) != 0)
}

/// A numeric value whose NaN parts can carry a Python object identity.
pub trait Identity: private::Tag {}

impl Identity for f64 {}
impl Identity for Complex64 {}
impl Identity for PyNumber {}

mod private {
    use crate::{Complex64, PyNumber};

    // Keep tagging private, so only this module chooses identities.
    pub trait Tag: Sized {
        fn tag(self, id: u64) -> Self;

        // Only NaN parts carry an identity.
        fn has_nan(&self) -> bool;
    }

    impl Tag for f64 {
        fn tag(self, id: u64) -> Self {
            super::tag(self, id)
        }

        fn has_nan(&self) -> bool {
            self.is_nan()
        }
    }

    impl Tag for Complex64 {
        fn tag(self, id: u64) -> Self {
            Self::new(self.re.tag(id), self.im.tag(id))
        }

        fn has_nan(&self) -> bool {
            self.re.is_nan() || self.im.is_nan()
        }
    }

    impl Tag for PyNumber {
        fn tag(self, id: u64) -> Self {
            match self {
                Self::Float(f) => Self::Float(f.tag(id)),
                Self::Complex(z) => Self::Complex(z.tag(id)),
                other => other,
            }
        }

        fn has_nan(&self) -> bool {
            match self {
                Self::Float(f) => f.has_nan(),
                Self::Complex(z) => z.has_nan(),
                _ => false,
            }
        }
    }
}

/// Mark a float or complex result as a new Python object, as every `CPython`
/// operation that allocates a float does.
#[must_use]
pub fn fresh<T: Identity>(value: T) -> T {
    // Values without a NaN cannot observe identity, so they skip the counter.
    if value.has_nan() {
        value.tag(next_id())
    } else {
        value
    }
}

/// Mark the value of a constant expression that `CPython` folds at compile
/// time. Each source site is one constant object, so every evaluation of the
/// site yields the same identity.
#[must_use]
pub fn constant<T: Identity>(value: T, site: u32) -> T {
    value.tag(CONSTANT | u64::from(site))
}
