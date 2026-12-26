use libt::rt::{self, PyInt, PyNumber};

fn main() {
    for value in [PyNumber::from(PyInt::from(2)), PyNumber::from(true)] {
        rt::println!(
            "{} {} {}",
            PyNumber::from(libt::outer(value.clone()).unwrap()).to_str().unwrap(),
            PyNumber::from(libt::derived(value.clone()).unwrap()).to_str().unwrap(),
            PyNumber::from(libt::passthrough(value).unwrap()).to_str().unwrap()
        );
    }
    for maybe in [None, Some(PyNumber::from(PyInt::from(2))), Some(PyNumber::from(true))] {
        rt::println!("{}", libt::optional(maybe).unwrap());
    }
}
