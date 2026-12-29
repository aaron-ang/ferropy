use std::cell::{Cell, RefCell};
use std::{iter, rc::Rc};

use crate::{
    AnyObject, Description, Exception, ExceptionKind, Instance, Iterable, Object, Result, Value,
    raise,
};

use super::{Generator, Yields, chained, generate, skipped, yielded};

fn int(n: i64) -> Value {
    Value::Int(n.into())
}

fn is_int(item: Option<Result<Value>>, n: i64) -> bool {
    matches!(item, Some(Ok(Value::Int(value))) if value == n.into())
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
            [Ok(int(1)), Err(raise!(ValueError, "boom"))].into_iter(),
        ))
    })
    .chain(generate(|| Err(raise!(KeyError, "'k'"))))
    .collect();
    let errors: Vec<&Exception> = items
        .iter()
        .filter_map(|item| item.as_ref().err())
        .collect();
    assert_eq!(
        errors,
        [&raise!(ValueError, "boom"), &raise!(KeyError, "'k'")]
    );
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
    let items = [Err(raise!(ValueError, "boom")), Ok(int(1))];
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
    assert_eq!(error, raise!(ValueError, "generator already executing"));
    assert!(generator.clone().next().is_none());
    slot.borrow_mut().take();
}

#[test]
fn stop_iteration_from_a_step_becomes_runtime_error() {
    let mut items = generate(|| Err(raise!(StopIteration, "done")));
    let error = items.next().expect("an item").unwrap_err();
    assert_eq!(
        error,
        raise!(RuntimeError, "generator raised StopIteration")
    );
    let cause = error.raisable().expect("an object").cause();
    assert_eq!(cause, Some(raise!(StopIteration, "done")));
    assert!(items.next().is_none());
}

#[test]
fn stop_iteration_from_a_body_becomes_runtime_error() {
    let mut generator = Generator::suspended(|_yields: Yields| async {
        Err::<(), _>(raise!(StopIteration, "done"))
    });
    let error = generator.next().expect("an item").unwrap_err();
    assert_eq!(
        error,
        raise!(RuntimeError, "generator raised StopIteration")
    );
    assert_eq!(
        error.raisable().expect("an object").cause(),
        Some(raise!(StopIteration, "done"))
    );
    assert!(generator.next().is_none());
}

#[test]
fn other_errors_from_a_body_pass_unchanged() {
    let mut generator =
        Generator::suspended(|_yields: Yields| async { Err::<(), _>(raise!(ValueError, "boom")) });
    let error = generator.next().expect("an item").unwrap_err();
    assert_eq!(error, raise!(ValueError, "boom"));
}

// Yield 1 and 2, and log the exception that leaves a `yield`.
async fn logged(yields: &Yields, log: &RefCell<Vec<ExceptionKind>>) -> Result<()> {
    for n in 1..3 {
        yields
            .item(int(n))
            .await
            .inspect_err(|error| log.borrow_mut().push(error.kind()))?;
    }
    Ok(())
}

#[test]
fn a_body_runs_between_items() {
    let steps = Rc::new(Cell::new(0));
    let seen = steps.clone();
    let mut generator = Generator::suspended(|yields| async move {
        for n in 0..2 {
            seen.set(seen.get() + 1);
            yields.item(int(n)).await?;
        }
        Ok(())
    });
    assert_eq!(steps.get(), 0);
    assert!(generator.next().is_some());
    assert_eq!(steps.get(), 1);
    assert_eq!(generator.clone().count(), 1);
    assert!(generator.next().is_none());
}

#[test]
fn closing_raises_at_the_yield_that_suspends_the_body() {
    let log = Rc::<RefCell<Vec<_>>>::default();
    let seen = log.clone();
    let mut generator = Generator::suspended(|yields| async move { logged(&yields, &seen).await });
    assert!(generator.next().is_some());
    generator.close().expect("the body lets the exception out");
    assert_eq!(*log.borrow(), [ExceptionKind::GeneratorExit]);
    assert!(generator.next().is_none());
}

#[test]
fn dropping_the_last_handle_closes_the_generator() {
    let log = Rc::<RefCell<Vec<_>>>::default();
    let seen = log.clone();
    let mut generator = Generator::suspended(|yields| async move { logged(&yields, &seen).await });
    assert!(generator.next().is_some());
    let last = generator.clone();
    drop(generator);
    assert!(log.borrow().is_empty());
    drop(last);
    assert_eq!(*log.borrow(), [ExceptionKind::GeneratorExit]);
}

#[test]
fn closing_a_generator_that_has_not_started_runs_nothing() {
    let log = Rc::<RefCell<Vec<_>>>::default();
    let seen = log.clone();
    let generator = Generator::suspended(|yields| async move {
        seen.borrow_mut().push(ExceptionKind::Exception);
        logged(&yields, &seen).await
    });
    generator.close().expect("nothing runs");
    assert!(log.borrow().is_empty());
}

#[test]
fn closing_a_generator_that_yields_again_raises() {
    let mut generator = Generator::suspended(|yields| async move {
        let _ = yields.item(int(1)).await;
        yields.item(int(2)).await
    });
    assert!(generator.next().is_some());
    let error = generator.close().unwrap_err();
    assert_eq!(
        error,
        raise!(RuntimeError, "generator ignored GeneratorExit")
    );
}

#[test]
fn closing_closes_the_generator_that_the_body_delegates_to() {
    let log = Rc::<RefCell<Vec<_>>>::default();
    let seen = log.clone();
    let inner = Generator::suspended(|yields| async move { logged(&yields, &seen).await });
    let mut kept = inner.clone();
    let mut outer =
        Generator::suspended(|yields| async move { yields.all(Iterable::from(inner)).await });
    assert!(outer.next().is_some());
    outer.close().expect("both bodies let the exception out");
    assert_eq!(*log.borrow(), [ExceptionKind::GeneratorExit]);
    assert!(kept.next().is_none());
}

static FEED: Description = Description {
    name: "Feed",
    module: "chain",
    bases: &[],
};

// An iterator that gives `left` items, and raises ValueError once when `fail`
// is set.
struct Feed {
    left: Cell<i64>,
    fail: Cell<bool>,
}

impl Instance for Feed {
    const CLASS: &'static Description = &FEED;

    fn next(object: &Object<Self>) -> Result<Option<Value>> {
        if object.fail.replace(false) {
            return Err(raise!(ValueError, "feed failed"));
        }
        if object.left.get() == 0 {
            return Err(raise!(StopIteration, "done"));
        }
        object.left.set(object.left.get() - 1);
        Ok(Some(int(object.left.get())))
    }
}

fn feed(left: i64) -> (Object<Feed>, Generator) {
    let object = Object::new(Feed {
        left: Cell::new(left),
        fail: Cell::new(false),
    });
    let generator = Generator::stepping(AnyObject::from(object.clone()));
    (object, generator)
}

#[test]
fn stepping_takes_items_until_next_stops() {
    let (_, items) = feed(3);
    assert_eq!(items.count(), 3);
}

#[test]
fn an_error_from_next_leaves_the_generator_open() {
    let (object, mut items) = feed(2);
    object.fail.set(true);
    assert!(items.next().is_some_and(|item| item.is_err()));
    assert!(items.next().is_some_and(|item| item.is_ok()));
    assert_eq!(items.count(), 1);
}

static RESTARTS: Description = Description {
    name: "Restarts",
    module: "chain",
    bases: &[],
};

// An iterator whose `__iter__` counts the passes that start over it. Each pass
// yields the count, and `__next__` is never called.
struct Restarts {
    passes: Cell<i64>,
}

impl Instance for Restarts {
    const CLASS: &'static Description = &RESTARTS;

    fn iter(object: &Object<Self>) -> Result<Option<Generator>> {
        object.passes.set(object.passes.get() + 1);
        Ok(Some(Generator::new(iter::once(Ok(int(object
            .passes
            .get()))))))
    }

    fn next(_: &Object<Self>) -> Result<Option<Value>> {
        Err(raise!(StopIteration, "done"))
    }
}

#[test]
fn restart_starts_a_pass_over_a_stepping_generator_with_iter() {
    let object = Object::new(Restarts {
        passes: Cell::new(0),
    });
    let generator = Generator::stepping(AnyObject::from(object.clone()));
    let mut first = generator.restart().unwrap();
    assert_eq!(object.passes.get(), 1);
    assert!(is_int(first.next(), 1));
    let mut second = generator.restart().unwrap();
    assert_eq!(object.passes.get(), 2);
    assert!(is_int(second.next(), 2));
}

#[test]
fn restart_of_other_generators_is_the_same_generator() {
    let generator = Generator::new([Ok(int(1)), Ok(int(2))].into_iter());
    let mut first = generator.restart().unwrap();
    assert!(is_int(first.next(), 1));
    let mut second = generator.restart().unwrap();
    assert!(is_int(second.next(), 2));
    assert!(generator.clone().next().is_none());
}

// An iterator whose `__next__` pulls from the generator that steps it, a
// given number of times.
struct Reentry {
    generator: RefCell<Option<Generator>>,
    left: Cell<i64>,
}

static REENTRY: Description = Description {
    name: "Reentry",
    module: "chain",
    bases: &[],
};

impl Instance for Reentry {
    const CLASS: &'static Description = &REENTRY;

    fn next(object: &Object<Self>) -> Result<Option<Value>> {
        if object.left.get() == 0 {
            return Err(raise!(StopIteration, "done"));
        }
        object.left.set(object.left.get() - 1);
        let mut generator = object.generator.borrow().clone().expect("set before use");
        match generator.next() {
            Some(item) => item.map(Some),
            None => Err(raise!(StopIteration, "done")),
        }
    }
}

#[test]
fn next_of_a_stepping_generator_can_reach_the_generator_again() {
    let object = Object::new(Reentry {
        generator: RefCell::new(None),
        left: Cell::new(3),
    });
    let generator = Generator::stepping(AnyObject::from(object.clone()));
    *object.generator.borrow_mut() = Some(generator.clone());
    let mut items = generator;
    assert!(items.next().is_none());
    assert_eq!(object.left.get(), 0);
}

#[test]
fn next_item_takes_items_then_raises_stop_iteration() {
    let generator = Generator::new(vec![Ok(int(1))].into_iter());
    assert!(matches!(generator.next_item(), Ok(Value::Int(n)) if n == 1.into()));
    assert!(matches!(
        generator.next_item(),
        Err(error) if error.is(ExceptionKind::StopIteration)
    ));
}

#[test]
fn next_or_returns_the_default_only_at_the_end() {
    let generator = Generator::new(vec![Ok(int(1))].into_iter());
    assert!(matches!(generator.next_or(int(9)), Ok(Value::Int(n)) if n == 1.into()));
    assert!(matches!(generator.next_or(int(9)), Ok(Value::Int(n)) if n == 9.into()));
}

#[test]
fn next_or_passes_other_errors() {
    let generator = Generator::new(vec![Err(raise!(ValueError, "bad"))].into_iter());
    assert!(matches!(
        generator.next_or(int(9)),
        Err(error) if error.is(ExceptionKind::ValueError)
    ));
}

#[test]
fn a_lazy_generator_asks_its_step_again_after_an_error_or_the_end() {
    let calls = Rc::new(Cell::new(0));
    let counter = calls.clone();
    let mut generator = Generator::lazy(move || {
        counter.set(counter.get() + 1);
        match counter.get() {
            1 => Some(Err(raise!(ValueError, "once"))),
            2 => None,
            n => Some(Ok(int(n))),
        }
    });
    assert!(matches!(generator.next(), Some(Err(_))));
    assert!(generator.next().is_none());
    assert!(is_int(generator.next(), 3));
    assert_eq!(calls.get(), 3);
}
