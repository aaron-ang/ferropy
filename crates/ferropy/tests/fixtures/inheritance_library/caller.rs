use libt::rt::{self, PyInt, PyNumber};

fn main() {
    let total = libt::run(PyNumber::from(PyInt::from(1))).unwrap();
    rt::println!("{}", PyNumber::from(total).to_str().unwrap());
}
