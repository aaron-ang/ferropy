//! The runtime's hot paths, called as generated code calls them.
//!
//! Each benchmark repeats the loops that ferropy emits for a program in
//! `crates/ferropy/benches/programs`, at a size that CPU simulation measures
//! quickly. The functions take and return native ints rather than the
//! emitted `PyNumber` conversions, which run once per call. When the emitted
//! loops change, regenerate them with `ferropy check` and copy them here.

// The bodies keep the shape of emitted code, which these lints flag.
#![allow(
    clippy::absolute_paths,
    clippy::manual_string_new,
    clippy::needless_late_init,
    clippy::needless_pass_by_value
)]

use ferropy_runtime::{self as rt, Op, PyDict, PyInt, PyList, PyNumber, Python, Value};

fn main() {
    divan::main();
}

const PYTHON: Python = Python::V3_12;

/// `collatz_steps` in `numeric.py`: small-int arithmetic, comparison and
/// floor division and modulo.
#[divan::bench]
fn numeric() -> PyInt {
    collatz_steps(divan::black_box(PyInt::from(1000i64))).unwrap()
}

/// `build` in `strings.py`: concatenation, `split` and `len`.
#[divan::bench]
fn strings() -> PyInt {
    build(divan::black_box(PyInt::from(1000i64))).unwrap()
}

/// `histogram` in `containers.py`: list appends and iteration, dict lookups
/// and stores of int keys, then dropping both.
#[divan::bench]
fn containers() {
    let counts = histogram(divan::black_box(PyInt::from(10_000i64))).unwrap();
    drop(divan::black_box(counts));
}

/// `total` in `lists.py`: iterating a list of ints, multiplying and summing.
#[divan::bench]
fn lists(bencher: divan::Bencher) {
    let xs = PyList::new(
        (0..10_000i64)
            .map(|i| Value::from(PyInt::from(i % 1000)))
            .collect(),
    );
    bencher.bench_local(|| total(divan::black_box(xs.clone()), PyInt::from(3i64)).unwrap());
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

/// The product of `1..n`: big-int multiplication.
#[divan::bench]
fn factorial() -> PyInt {
    let mut product = PyInt::from(1i64);
    for item in rt::range(PyInt::from(1i64), divan::black_box(PyInt::from(500i64)), 1) {
        product = product.clone() * item;
    }
    product
}

fn collatz_steps(limit: PyInt) -> rt::Result<PyInt> {
    let mut v1: PyInt;
    let mut v2: PyInt;
    let mut v3: PyInt;
    v1 = PyInt::from(0i64);
    for item in rt::range(PyInt::from(1i64), limit, 1) {
        v2 = item;
        v3 = v2.clone();
        while v3 != PyInt::from(1i64) {
            if v3.clone().modulo(PyInt::from(2i64), PYTHON)? == PyInt::from(0i64) {
                v3 = v3.clone().divmod(PyInt::from(2i64), PYTHON)?.0;
            } else {
                v3 = (PyInt::from(3i64) * v3.clone()) + PyInt::from(1i64);
            }
            v1 = v1.clone() + PyInt::from(1i64);
        }
    }
    Ok(v1)
}

fn build(rows: PyInt) -> rt::Result<PyInt> {
    let mut v1: PyInt;
    let mut v3: String;
    let mut v4: PyInt;
    let mut v5: PyList;
    v1 = PyInt::from(0i64);
    for _ in rt::range(PyInt::from(0), rows, 1) {
        v3 = String::from("");
        for item in rt::range(PyInt::from(0), PyInt::from(30i64), 1) {
            v4 = item;
            if v4.clone().modulo(PyInt::from(3i64), PYTHON)? == PyInt::from(0i64) {
                v3 = v3.clone() + &String::from("fizz,");
            } else {
                v3 = v3.clone() + &String::from("é,");
            }
        }
        v5 = rt::strings::split(&v3, Some(&String::from(",")))?;
        v1 = v1.clone() + (rt::strings::length(&v3) + v5.length());
    }
    Ok(v1)
}

fn total(xs: PyList, k: PyInt) -> rt::Result<PyNumber> {
    let mut v2: PyNumber;
    let mut v3: PyNumber;
    v2 = PyNumber::from(PyInt::from(0i64));
    for item in xs.clone().iter_with(Value::to_number) {
        let item = item?;
        v3 = item;
        v2 = v2.clone().binary(
            Op::Add,
            v3.clone()
                .binary(Op::Mul, PyNumber::from(k.clone()), PYTHON)?,
            PYTHON,
        )?;
    }
    Ok(v2)
}

fn histogram(n: PyInt) -> rt::Result<PyDict> {
    let v1: PyList;
    let mut v2: PyInt;
    let v3: PyDict;
    let mut v4: PyNumber;
    v1 = PyList::new(vec![]);
    for item in rt::range(PyInt::from(0), n, 1) {
        v2 = item;
        v1.append(Value::from(
            (v2.clone() * PyInt::from(7919i64)).modulo(PyInt::from(1000i64), PYTHON)?,
        ));
    }
    v3 = PyDict::new();
    for item in v1.clone().iter_with(Value::to_number) {
        let item = item?;
        v4 = item;
        {
            let value = Value::from(
                v3.get_or(Value::from(v4.clone()), Value::from(PyInt::from(0i64)))?
                    .number()?
                    .binary(Op::Add, PyNumber::from(PyInt::from(1i64)), PYTHON)?,
            );
            v3.set(Value::from(v4.clone()), value)?;
        }
    }
    Ok(v3)
}
