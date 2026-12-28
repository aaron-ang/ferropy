use indoc::indoc;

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

#[test]
fn a_float_beside_a_nested_target_is_no_object_to_unpack() {
    differential::compare(indoc! {"
        class Lookup:
            def __getitem__(self, key: int) -> int:
                return key


        rows = [((1, 2), 1.5)]
        for (a, b), value in rows:
            print(a, b, value)
    "});
}
