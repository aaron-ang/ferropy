use crate::differential;

#[test]
fn items_of_objects_call_their_methods() {
    differential::compare(include_str!("../fixtures/items.py"));
}

#[test]
fn items_of_objects_raise_what_their_methods_raise() {
    differential::compare_error(include_str!("../fixtures/items_raises.py"));
}

#[test]
fn items_and_in_accept_self_from_any_caller() {
    differential::compare(include_str!("../fixtures/items_self.py"));
}
