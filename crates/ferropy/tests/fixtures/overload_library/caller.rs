use libt::rt::{self, PyInt, PyNumber, Value};

fn main() {
    let number = libt::echo(Value::from(PyInt::from(3))).unwrap();
    let text = libt::echo(Value::from(String::from("a"))).unwrap();
    let total = libt::total(PyNumber::from(PyInt::from(2))).unwrap();
    rt::println!(
        "{} {} {total}",
        number.to_str().unwrap(),
        text.to_str().unwrap()
    );
}
