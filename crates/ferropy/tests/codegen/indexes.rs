use indoc::indoc;

use crate::differential;

#[test]
fn objects_as_indexes_call_their_index_method() {
    differential::compare(include_str!("../fixtures/indexes.py"));
}

#[test]
fn a_union_of_an_integer_and_an_object_converts_either_as_an_index() {
    differential::compare(include_str!("../fixtures/union_indexes.py"));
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

// No direct use of `__index__` makes the emitter write the inherited method.
#[test]
fn an_inherited_index_method_needs_no_direct_use() {
    differential::compare(indoc! {"
        class Base:
            def __index__(self) -> int:
                return 65


        class Child(Base):
            pass


        items: list[Base] = [Base(), Child()]
        print(bytes(items))
    "});
}
