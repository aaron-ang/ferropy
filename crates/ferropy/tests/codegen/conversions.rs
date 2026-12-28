use crate::differential;

#[test]
fn objects_convert_with_their_methods() {
    differential::compare(include_str!("../fixtures/conversions.py"));
}

#[test]
fn objects_convert_raise_what_their_methods_raise() {
    differential::compare_error(include_str!("../fixtures/conversions_raises.py"));
}
