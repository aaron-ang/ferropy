//! Programs from the `programs` directory, which the build script
//! emits as libraries, called at sizes that CPU simulation measures quickly.

use ferropy_runtime::{Allocator, PyInt, PyList, PyNumber, Value};

macro_rules! program {
    ($name:ident) => {
        #[allow(warnings, clippy::all, clippy::pedantic, clippy::absolute_paths)]
        mod $name {
            include!(concat!(env!("OUT_DIR"), "/", stringify!($name), ".rs"));
        }
    };
}

program!(numeric);
program!(calls);
program!(strings);
program!(containers);
program!(lists);
program!(arguments);
program!(sets);

// The allocator that strict binaries install.
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn main() {
    divan::main();
}

fn int(value: i64) -> PyNumber {
    PyNumber::from(PyInt::from(value))
}

/// `collatz_steps` in `numeric.py`: small-int arithmetic, comparison and
/// floor division and modulo.
#[divan::bench]
fn numeric() -> PyNumber {
    numeric::collatz_steps(divan::black_box(int(1000))).unwrap()
}

/// `fib` in `calls.py`: 21,891 recursive calls, half of which only compare
/// and return.
#[divan::bench]
fn calls() -> PyNumber {
    calls::fib(divan::black_box(int(20))).unwrap()
}

/// `build` in `strings.py`: concatenation, `split` and `len`.
#[divan::bench]
fn strings() -> PyNumber {
    strings::build(divan::black_box(int(1000))).unwrap()
}

/// `histogram` in `containers.py`: list appends and iteration, dict lookups
/// and stores of int keys, then dropping both.
#[divan::bench]
fn containers() {
    let counts = containers::histogram(divan::black_box(int(10_000))).unwrap();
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
    bencher.bench_local(|| lists::total(divan::black_box(xs.clone()), int(3)).unwrap());
}

/// `pass_containers` in `arguments.py`: building a list, a dict and a tuple
/// and passing each to a function that reads one element and drops its
/// shared handle.
#[divan::bench]
fn arguments() -> PyNumber {
    arguments::pass_containers(divan::black_box(int(1000))).unwrap()
}

/// `distinct` in `sets.py`: adding int elements, membership tests and
/// iterating a set.
#[divan::bench]
fn sets() -> PyNumber {
    sets::distinct(divan::black_box(int(10_000))).unwrap()
}
