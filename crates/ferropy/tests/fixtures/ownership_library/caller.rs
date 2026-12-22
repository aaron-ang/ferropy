use libt::rt::{self, PyDict, PyInt, PyList, PyNumber, Python, Value};

fn main() {
    let xs = PyList::new(vec![Value::from(PyInt::from(1))]);
    let table = PyDict::new(Python::V3_12);
    for value in [PyNumber::from(PyInt::from(2)), PyNumber::from(true)] {
        let result = libt::update(xs.clone(), table.clone(), value).unwrap();
        rt::println!("{}", result.to_str().unwrap());
    }
    rt::println!(
        "{} {} {} {} {}",
        xs.length().to_str().unwrap(),
        xs.get(&PyInt::from(0)).unwrap().number().unwrap().to_str().unwrap(),
        xs.get(&PyInt::from(1)).unwrap().number().unwrap().to_str().unwrap(),
        xs.get(&PyInt::from(2)).unwrap().number().unwrap().to_str().unwrap(),
        table.get(Value::from(String::from("count"))).unwrap().number().unwrap().to_str().unwrap()
    );
    for value in [PyNumber::from(PyInt::from(2)), PyNumber::from(true)] {
        let result = libt::inspect(value.clone(), String::from("native"), None).unwrap();
        rt::println!("{}", PyNumber::from(result).to_str().unwrap());
        let result = libt::forward(value, Some(PyNumber::from(true))).unwrap();
        rt::println!("{}", PyNumber::from(result).to_str().unwrap());
    }
}
