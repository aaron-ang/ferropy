fn main() {
    println!("{}", libt::greet("Ada".into()).unwrap());
    println!("{}", libt::_chosen().unwrap());
    println!("{}", libt::_aliased().unwrap());
}
