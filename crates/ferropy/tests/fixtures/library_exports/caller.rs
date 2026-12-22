fn main() {
    println!("{}", libt::greet(String::from("Ada")).unwrap());
    println!("{}", libt::_chosen().unwrap());
    println!("{}", libt::_aliased().unwrap());
}
