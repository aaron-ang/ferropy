use std::cell::RefCell;
use std::iter;
use std::rc::Rc;

use crate::{Generator, PyInt, Value};

use super::{enumerate, zip};

fn ints(values: &[i64]) -> Generator {
    let items: Vec<_> = values.iter().map(|&n| Ok(Value::Int(n.into()))).collect();
    Generator::new(&"iterator", items.into_iter())
}

#[test]
fn enumerate_pairs_each_item_with_its_index() {
    let mut items = enumerate(ints(&[7, 8]), PyInt::from(-1));
    assert!(matches!(items.next(), Some(Ok(Value::Tuple(_)))));
    assert!(matches!(items.next(), Some(Ok(Value::Tuple(_)))));
    assert!(items.next().is_none());
}

#[test]
fn zip_ends_at_the_first_pass_that_ends() {
    let mut items = zip(vec![ints(&[1, 2, 3]), ints(&[4])], false);
    assert!(matches!(items.next(), Some(Ok(Value::Tuple(_)))));
    assert!(items.next().is_none());
}

#[test]
fn zip_without_passes_is_empty() {
    assert!(zip(Vec::new(), true).next().is_none());
}

#[test]
fn zip_reports_a_strict_length_mismatch() {
    let mut items = zip(vec![ints(&[1]), ints(&[2, 3])], true);
    assert!(matches!(items.next(), Some(Ok(_))));
    assert!(matches!(items.next(), Some(Err(_))));
}

#[test]
fn zip_asks_the_passes_in_order_and_stops_at_the_first_end() {
    let order = Rc::new(RefCell::new(Vec::new()));
    let record = |name: &'static str| {
        let order = order.clone();
        Generator::new(
            &"iterator",
            iter::from_fn(move || {
                order.borrow_mut().push(name);
                None
            }),
        )
    };
    let mut items = zip(vec![record("a"), record("b")], false);
    assert!(items.next().is_none());
    assert_eq!(*order.borrow(), ["a"]);
}
