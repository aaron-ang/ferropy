//! Integer operations of the runtime, sized for CPU simulation. The
//! `native` benchmark measures the code that ferropy emits for programs.

use ferropy_runtime::{self as rt, Allocator, PyInt};

// The allocator that strict binaries install.
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn main() {
    divan::main();
}

/// The first addition that allocates a big integer.
#[divan::bench]
fn promote_integer() -> PyInt {
    PyInt::from(divan::black_box(i64::MAX)) + PyInt::from(1)
}

/// Copy an integer just beyond the inline range.
#[divan::bench]
fn clone_big_integer(bencher: divan::Bencher) {
    let big = PyInt::from(i64::MAX) + PyInt::from(1);
    bencher.bench_local(|| divan::black_box(&big).clone());
}

#[divan::bench]
fn factorial() -> PyInt {
    let mut product = PyInt::from(1i64);
    for item in rt::range(PyInt::from(1i64), divan::black_box(PyInt::from(500i64)), 1) {
        product = product.clone() * item;
    }
    product
}
