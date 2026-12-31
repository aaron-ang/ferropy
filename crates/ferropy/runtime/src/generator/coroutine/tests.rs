use std::{cell::RefCell, rc::Rc};

use super::Coroutine;
use crate::{Exception, ExceptionKind, Result, Value, Yields, raise};

type Log = Rc<RefCell<Vec<ExceptionKind>>>;

fn int(n: i64) -> Value {
    Value::Int(n.into())
}

fn is_int(value: &Value, n: i64) -> bool {
    matches!(value, Value::Int(value) if *value == n.into())
}

// Suspend with 1 and return what the driver sends.
fn asks() -> Coroutine {
    Coroutine::new("asks", |yields| async move { yields.sent(int(1)).await })
}

fn awaits(inner: &Coroutine) -> Coroutine {
    let inner = inner.clone();
    Coroutine::new(
        "awaits",
        |yields| async move { yields.coroutine(inner).await },
    )
}

fn exit() -> Exception {
    Exception::new(ExceptionKind::GeneratorExit, "")
}

// Suspend, log each exception that the driver raises there, and suspend `again`
// times more before returning.
async fn catches(yields: &Yields, log: &Log, again: usize) -> Result<Value> {
    for _ in 0..=again {
        if let Err(error) = yields.sent(int(1)).await {
            log.borrow_mut().push(error.kind());
        }
    }
    Ok(int(2))
}

// Await `catches` in place and log how the await ends.
fn encloses(log: &Log, again: usize) -> Coroutine {
    let log = log.clone();
    Coroutine::new("encloses", move |yields| async move {
        let result = yields.awaited(catches(&yields, &log, again)).await;
        if let Err(error) = &result {
            log.borrow_mut().push(error.kind());
        }
        result
    })
}

fn returned(result: Result<Value>, n: i64) -> bool {
    result.is_err_and(|stop| {
        stop.is(ExceptionKind::StopIteration)
            && stop
                .shared()
                .raisable()
                .is_ok_and(|stop| is_int(&stop.kept(), n))
    })
}

fn raised(result: Result<impl Sized>) -> Option<ExceptionKind> {
    result.err().map(|error| error.kind())
}

#[test]
fn sending_drives_the_body_to_its_result() {
    let coroutine = asks();
    assert_eq!(
        raised(coroutine.send(int(3))),
        Some(ExceptionKind::TypeError)
    );
    assert!(is_int(&coroutine.send(Value::None).unwrap(), 1));
    assert!(returned(coroutine.send(int(5)), 5));
}

#[test]
fn a_finished_coroutine_runs_no_more() {
    let coroutine = asks();
    let error = coroutine.throw(raise!(ValueError, "boom")).unwrap_err();
    assert_eq!(error, raise!(ValueError, "boom"));
    assert_eq!(
        raised(coroutine.send(Value::None)),
        Some(ExceptionKind::RuntimeError)
    );
    assert_eq!(
        raised(coroutine.throw(exit())),
        Some(ExceptionKind::RuntimeError)
    );
    assert_eq!(
        raised(awaits(&coroutine).send(Value::None)),
        Some(ExceptionKind::RuntimeError)
    );
    assert!(coroutine.close().is_ok());
}

#[test]
fn stop_iteration_from_a_body_becomes_runtime_error() {
    let coroutine = Coroutine::new("stops", |_yields| async {
        Err(raise!(StopIteration, "done"))
    });
    let error = coroutine.send(Value::None).unwrap_err();
    assert_eq!(
        error,
        raise!(RuntimeError, "coroutine raised StopIteration")
    );
}

#[test]
fn stop_iteration_from_an_awaited_body_becomes_runtime_error() {
    let coroutine = Coroutine::new("outer", |yields| async move {
        let body = async { Err::<(), _>(raise!(StopIteration, "done")) };
        let error = yields.awaited(body).await.unwrap_err();
        assert!(error.is(ExceptionKind::RuntimeError));
        Ok(int(1))
    });
    assert!(returned(coroutine.send(Value::None), 1));
}

#[test]
fn awaiting_forwards_to_the_coroutine() {
    let inner = asks();
    let outer = awaits(&inner);
    assert!(is_int(&outer.send(Value::None).unwrap(), 1));
    assert_eq!(
        raised(awaits(&inner).send(Value::None)),
        Some(ExceptionKind::RuntimeError)
    );
    assert!(returned(outer.send(int(7)), 7));

    let outer = awaits(&asks());
    outer.send(Value::None).unwrap();
    let error = outer.throw(raise!(ValueError, "boom")).unwrap_err();
    assert_eq!(error, raise!(ValueError, "boom"));
}

#[test]
fn a_coroutine_that_awaits_itself_is_running() {
    let itself = Rc::new(RefCell::new(None::<Coroutine>));
    let seen = itself.clone();
    let coroutine = Coroutine::new("itself", |yields| async move {
        let inner = seen.take().unwrap();
        yields.coroutine(inner).await
    });
    itself.replace(Some(coroutine.clone()));
    assert_eq!(
        raised(coroutine.send(Value::None)),
        Some(ExceptionKind::ValueError)
    );
}

#[test]
fn closing_finishes_the_awaited_coroutine_first() {
    let inner = asks();
    let outer = awaits(&inner);
    outer.send(Value::None).unwrap();
    assert!(outer.close().is_ok());
    assert_eq!(
        raised(inner.send(Value::None)),
        Some(ExceptionKind::RuntimeError)
    );
}

#[test]
fn closing_goes_on_after_an_awaited_body_catches_the_exit() {
    for thrown in [false, true] {
        let log = Log::default();
        let coroutine = encloses(&log, 0);
        coroutine.send(Value::None).unwrap();
        if thrown {
            let error = coroutine.throw(Exception::new(ExceptionKind::GeneratorExit, "mine"));
            assert_eq!(error.unwrap_err().to_string(), "GeneratorExit: mine");
        } else {
            assert!(coroutine.close().is_ok());
        }
        assert_eq!(*log.borrow(), [ExceptionKind::GeneratorExit; 2]);
    }
}

#[test]
fn an_awaited_body_that_suspends_again_while_closing_raises() {
    let log = Log::default();
    let coroutine = encloses(&log, 1);
    coroutine.send(Value::None).unwrap();
    assert_eq!(raised(coroutine.close()), Some(ExceptionKind::RuntimeError));
    assert_eq!(
        *log.borrow(),
        [
            ExceptionKind::GeneratorExit,
            ExceptionKind::GeneratorExit,
            ExceptionKind::RuntimeError,
        ]
    );
}

#[test]
fn other_exceptions_reach_an_awaited_body_unchanged() {
    let log = Log::default();
    let coroutine = encloses(&log, 0);
    coroutine.send(Value::None).unwrap();
    assert!(returned(coroutine.throw(raise!(ValueError, "boom")), 2));
    assert_eq!(*log.borrow(), [ExceptionKind::ValueError]);
}

#[test]
fn dropping_the_last_handle_closes_the_coroutine() {
    let log = Log::default();
    let coroutine = encloses(&log, 0);
    coroutine.send(Value::None).unwrap();
    drop(coroutine);
    assert_eq!(*log.borrow(), [ExceptionKind::GeneratorExit; 2]);
}

#[test]
fn a_coroutine_equals_and_hashes_as_itself() {
    let (first, second) = (asks(), asks());
    let kept = first.clone();
    assert_eq!(first, kept);
    assert_ne!(first, second);
    let (first, second) = (Value::Coroutine(first), Value::Coroutine(second));
    let kept = Value::Coroutine(kept);
    assert!(first.is(&kept) && !first.is(&second));
    assert_eq!(first.hash().unwrap(), kept.hash().unwrap());
    assert_eq!(asks().repr(), "<coroutine object asks>");
}

#[test]
fn awaiting_a_value_needs_an_awaitable() {
    let awaits = |value: Value| {
        Coroutine::new(
            "awaits",
            |yields| async move { yields.awaitable(value).await },
        )
    };
    let coroutine = awaits(Value::Coroutine(asks()));
    assert!(is_int(&coroutine.send(Value::None).unwrap(), 1));
    assert!(returned(coroutine.send(int(5)), 5));
    assert_eq!(
        raised(awaits(int(1)).send(Value::None)),
        Some(ExceptionKind::TypeError)
    );
}

#[test]
fn stop_iteration_thrown_before_the_start_was_replaced() {
    let stop = || raise!(StopIteration, "done");
    assert_eq!(asks().throw(stop()).unwrap_err(), stop());
    assert_eq!(
        raised(asks().throw_replacing_stop(stop())),
        Some(ExceptionKind::RuntimeError)
    );
    let started = Coroutine::new("catches", |yields| async move {
        yields.sent(int(1)).await.or_else(|error| {
            assert!(error.is(ExceptionKind::StopIteration));
            Ok(int(2))
        })
    });
    started.send(Value::None).unwrap();
    assert!(returned(started.throw_replacing_stop(stop()), 2));
}
