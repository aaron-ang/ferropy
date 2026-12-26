use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::{Result, RuntimeError, Value};

use super::{Generator, chained, generate, skipped, yielded};

fn int(n: i64) -> Value {
    Value::Int(n.into())
}

#[test]
fn steps_run_as_items_are_pulled() {
    let steps = Rc::new(Cell::new(0));
    let seen = steps.clone();
    let mut items = (0..3).flat_map(move |n| {
        let seen = seen.clone();
        generate(move || {
            seen.set(seen.get() + 1);
            Ok(if n == 1 { skipped() } else { yielded(int(n)) })
        })
    });
    assert_eq!(steps.get(), 0);
    assert!(items.next().is_some());
    assert_eq!(steps.get(), 1);
    assert!(items.next().is_some());
    assert_eq!(steps.get(), 3);
    assert!(items.next().is_none());
}

#[test]
fn an_error_is_the_last_item_of_its_step() {
    let items: Vec<Result<Value>> = generate(|| {
        Ok(chained(
            [Ok(int(1)), Err(RuntimeError::new("ValueError: boom"))].into_iter(),
        ))
    })
    .chain(generate(|| Err(RuntimeError::new("KeyError: 'k'"))))
    .collect();
    let errors: Vec<String> = items
        .iter()
        .filter_map(|item| item.as_ref().err().map(ToString::to_string))
        .collect();
    assert_eq!(errors, ["ValueError: boom", "KeyError: 'k'"]);
}

#[test]
fn handles_share_one_pass() {
    let mut first = Generator::new((0..3).map(|n| Ok(int(n))));
    let mut second = first.clone();
    assert!(matches!(first.next(), Some(Ok(Value::Int(_)))));
    assert_eq!(second.by_ref().count(), 2);
    assert!(first.next().is_none());
}

#[test]
fn an_error_finishes_the_generator() {
    let items = [Err(RuntimeError::new("ValueError: boom")), Ok(int(1))];
    let mut generator = Generator::new(items.into_iter());
    assert!(matches!(generator.next(), Some(Err(_))));
    assert!(generator.next().is_none());
}

#[test]
fn a_generator_that_advances_itself_raises() {
    let slot: Rc<RefCell<Option<Generator>>> = Rc::default();
    let inner = slot.clone();
    let generator = Generator::new((0..2).map(move |_| {
        let mut own = inner.borrow().clone().expect("the generator is stored");
        own.next().expect("an item")
    }));
    *slot.borrow_mut() = Some(generator.clone());
    let error = generator.clone().next().expect("an item").unwrap_err();
    assert_eq!(error.to_string(), "ValueError: generator already executing");
    assert!(generator.clone().next().is_none());
    slot.borrow_mut().take();
}
