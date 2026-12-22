use std::cell::Cell;
use std::rc::Rc;

use crate::{Result, RuntimeError, Value};

use super::{chained, generate, skipped, yielded};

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
