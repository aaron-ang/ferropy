use crate::differential;

#[test]
fn objects_as_indexes_call_their_index_method() {
    differential::compare(include_str!("../fixtures/indexes.py"));
}

#[test]
fn objects_as_indexes_raise_what_their_index_method_raises() {
    differential::compare_error(include_str!("../fixtures/indexes_raises.py"));
}

#[test]
fn objects_repeat_a_sequence_after_their_methods_give_up() {
    differential::compare(include_str!("../fixtures/repetition.py"));
}

#[test]
fn builtins_convert_objects_with_their_index_method() {
    differential::compare(include_str!("../fixtures/index_arguments.py"));
}
