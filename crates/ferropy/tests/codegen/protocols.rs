use crate::differential;

#[test]
fn truth_and_length_of_objects_call_their_methods() {
    differential::compare(include_str!("../fixtures/protocols_truth.py"));
}

#[test]
fn truth_and_length_raise_what_their_methods_raise() {
    differential::compare_error(include_str!("../fixtures/protocols_truth_raises.py"));
}

#[test]
fn temporaries_of_a_class_with_subclasses_call_their_methods() {
    differential::compare(include_str!("../fixtures/protocols_temporaries.py"));
}
