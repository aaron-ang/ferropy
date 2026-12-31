use std::{cell::RefCell, rc::Rc, time::Instant};

use super::{Future, create_task, event_loop, gather, run, sleep};
use crate::{Coroutine, ExceptionKind, Python, Result, Value};

type Log = Rc<RefCell<Vec<&'static str>>>;

fn pause(delay: f64) -> Coroutine {
    sleep(Value::Float(delay), Value::None, Python::V3_14)
}

fn raised(result: Result<impl Sized>) -> Option<ExceptionKind> {
    result.err().map(|error| error.kind())
}

// Log `name` before and after each of two pauses.
fn logs(log: &Log, name: &'static str) -> Coroutine {
    let log = log.clone();
    Coroutine::new("logs", move |yields| async move {
        for _ in 0..2 {
            log.borrow_mut().push(name);
            yields.coroutine(pause(0.0)).await?;
        }
        log.borrow_mut().push(name);
        Ok(Value::None)
    })
}

#[test]
fn tasks_take_turns() {
    let log = Log::default();
    let coroutines = vec![logs(&log, "a").into(), logs(&log, "b").into()];
    let main = Coroutine::new("main", |yields| async move {
        yields
            .future(gather(coroutines, false, Python::V3_14)?)
            .await
    });
    assert!(run(main).is_ok());
    assert_eq!(*log.borrow(), ["a", "b", "a", "b", "a", "b"]);
}

#[test]
fn a_loop_exists_only_while_it_runs() {
    assert_eq!(
        raised(create_task(pause(0.0))),
        Some(ExceptionKind::RuntimeError)
    );
    let main = Coroutine::new("main", |_| async { run(pause(0.0)) });
    assert_eq!(raised(run(main)), Some(ExceptionKind::RuntimeError));
    assert!(run(pause(0.0)).is_ok());
}

#[test]
fn a_run_cancels_the_tasks_that_are_left() {
    let left: Rc<RefCell<Option<Future>>> = Rc::default();
    let kept = left.clone();
    let main = Coroutine::new("main", |yields| async move {
        kept.replace(Some(create_task(pause(3600.0))?));
        yields.coroutine(pause(0.0)).await
    });
    let started = Instant::now();
    assert!(run(main).is_ok());
    assert!(started.elapsed().as_secs() < 60);
    assert!(left.borrow().as_ref().is_some_and(Future::is_cancelled));
}

#[test]
fn a_nan_delay_raises_from_3_13_on() {
    let wait = |python| run(sleep(Value::Float(f64::NAN), Value::None, python));
    assert!(wait(Python::V3_12).is_ok());
    assert_eq!(raised(wait(Python::V3_13)), Some(ExceptionKind::ValueError));
}

#[test]
fn a_cancellation_passes_through_a_long_chain_of_tasks() {
    let main = Coroutine::new("main", |yields| async move {
        let mut last = create_task(pause(3600.0))?;
        for _ in 0..100_000 {
            let awaited = last.clone();
            last = create_task(Coroutine::new("wait", |yields| async move {
                yields.future(awaited).await
            }))?;
        }
        yields.coroutine(pause(0.0)).await?;
        assert!(last.cancel(None)?);
        yields.future(last).await
    });
    assert_eq!(raised(run(main)), Some(ExceptionKind::CancelledError));
}

#[test]
fn timers_of_cancelled_tasks_do_not_pile_up() {
    let main = Coroutine::new("main", |yields| async move {
        let _first = create_task(pause(3600.0))?;
        for _ in 0..1000 {
            let later = create_task(pause(7200.0))?;
            yields.coroutine(pause(0.0)).await?;
            assert!(later.cancel(None)?);
            assert!(yields.future(later).await.is_err());
        }
        assert!(event_loop::running()?.timers() < 10);
        Ok(Value::None)
    });
    assert!(run(main).is_ok());
}
