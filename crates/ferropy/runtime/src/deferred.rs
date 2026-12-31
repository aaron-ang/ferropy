//! Drop values that hold others to any depth without recursing.

use std::cell::RefCell;

use crate::{function, generator::Frame};

/// What waits for the value being dropped.
#[expect(
    dead_code,
    reason = "nothing reads a value that only waits to be dropped"
)]
pub(crate) enum Waiting {
    Function(function::Object),
    Frame(Frame),
}

thread_local! {
    static PENDING: RefCell<Option<Vec<Waiting>>> = const { RefCell::new(None) };
}

/// Drop `value`, or leave it to the drop that is running.
pub(crate) fn release(value: Waiting) {
    let mut value = Some(value);
    // Once the thread has dropped the queue, `value` drops here.
    let _ = PENDING.try_with(|pending| {
        if let Some(waiting) = pending.borrow_mut().as_mut() {
            waiting.extend(value.take());
            return;
        }
        pending.replace(Some(Vec::new()));
        while let Some(next) = value.take() {
            drop(next);
            value = pending.borrow_mut().as_mut().and_then(Vec::pop);
        }
        pending.replace(None);
    });
}

/// Run `code`, in which values drop at once even while another value is being
/// dropped. The code of the program that a drop runs needs this, since what it
/// drops must be finalized before it goes on.
pub(crate) fn undeferred<T>(code: impl FnOnce() -> T) -> T {
    let waiting = PENDING.try_with(RefCell::take);
    let result = code();
    // Once the thread has dropped the queue, no value waits.
    let _ = PENDING.try_with(|pending| pending.replace(waiting.unwrap_or_default()));
    result
}
