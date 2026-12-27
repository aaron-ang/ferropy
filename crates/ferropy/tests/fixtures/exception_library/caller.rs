use std::thread;

use libt::rt::{self, ExceptionKind, PyInt, PyNumber};

fn int(value: i64) -> PyNumber {
    PyNumber::from(PyInt::from(value))
}

fn main() {
    let [checked, recovered] = [libt::check(int(3)), libt::recover(int(-3))]
        .map(|result| PyNumber::from(result.unwrap()).to_str().unwrap());
    rt::println!("{checked} {recovered}");
    for value in [-1, 0, 10] {
        let error = libt::check(int(value)).unwrap_err();
        let report = move || {
            let kind = error.kind();
            let arithmetic = kind.is(ExceptionKind::ArithmeticError);
            let arithmetic = if arithmetic { "True" } else { "False" };
            rt::println!("{} {kind} {arithmetic}", error.class_name());
            if value != 0 {
                rt::println!("{}", error.message());
            }
        };
        thread::spawn(report).join().unwrap();
    }
}
