use crate::differential;

#[test]
fn objects_convert_with_their_methods() {
    differential::compare(include_str!("../fixtures/conversions.py"));
}

#[test]
fn objects_convert_raise_what_their_methods_raise() {
    differential::compare_error(include_str!("../fixtures/conversions_raises.py"));
}

#[test]
fn int_converts_text_bytes_and_numbers() {
    differential::compare(include_str!("../fixtures/int_of_text.py"));
}

#[test]
fn int_raise_what_their_text_raises() {
    differential::compare_error(include_str!("../fixtures/int_of_text_raises.py"));
}

#[test]
fn float_converts_text_bytes_and_numbers() {
    differential::compare(include_str!("../fixtures/float_of_text.py"));
}

#[test]
fn float_raises_what_its_text_raises() {
    differential::compare_error(include_str!("../fixtures/float_of_text_raises.py"));
}
