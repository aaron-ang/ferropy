use super::{Class, RustType, Union};

fn class(index: usize, bases: Vec<&'static Class>) -> &'static Class {
    Box::leak(Box::new(Class {
        index,
        name: format!("C{index}"),
        bases,
        extended: false,
        exception: false,
        metaclass: false,
    }))
}

#[test]
fn union_covers_a_member_and_its_subclasses() {
    let base = class(0, vec![]);
    let child = class(1, vec![base]);
    let other = class(2, vec![]);
    let union = Union::intern(vec![base, other]);
    assert_eq!(
        RustType::Union(union).join(RustType::Object(child)),
        RustType::Union(union)
    );
    assert_eq!(
        RustType::Object(child).join(RustType::Union(union)),
        RustType::Union(union)
    );
}

#[test]
fn class_covers_a_union_of_its_subclasses() {
    let base = class(0, vec![]);
    let left = class(1, vec![base]);
    let right = class(2, vec![base]);
    let union = Union::intern(vec![left, right]);
    assert_eq!(
        RustType::Object(base).join(RustType::Union(union)),
        RustType::Object(base)
    );
    assert_eq!(
        RustType::Union(union).join(RustType::Object(base)),
        RustType::Object(base)
    );
}

#[test]
fn union_joins_unrelated_classes_to_value() {
    let left = class(0, vec![]);
    let right = class(1, vec![]);
    let other = class(2, vec![]);
    let union = Union::intern(vec![left, right]);
    assert_eq!(
        RustType::Union(union).join(RustType::Object(other)),
        RustType::Value
    );
}

#[test]
fn unions_cover_each_other() {
    let base = class(0, vec![]);
    let left = class(1, vec![base]);
    let right = class(2, vec![base]);
    let small = Union::intern(vec![left]);
    let large = Union::intern(vec![left, right]);
    assert_eq!(
        RustType::Union(small).join(RustType::Union(large)),
        RustType::Union(large)
    );
    assert_eq!(
        RustType::Union(large).join(RustType::Union(small)),
        RustType::Union(large)
    );
}
