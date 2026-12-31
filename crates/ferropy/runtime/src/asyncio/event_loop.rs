//! The event loop: what is ready to run, and when the rest will be.

use std::{
    cell::{Cell, RefCell},
    cmp::Ordering,
    collections::{BTreeMap, BinaryHeap, VecDeque},
    ops::Deref,
    rc::{Rc, Weak},
    thread,
    time::{Duration, Instant},
};

use super::{
    future::{Future, Watcher},
    gathering, task,
};
use crate::{
    AsyncGenerator, Coroutine, Exception, Result, Value,
    generator::{Hooks, WeakGenerator},
    raise,
};

// CPython wakes up at least once a day, as some systems accept no longer wait.
const LONGEST_WAIT: f64 = 24.0 * 3600.0;

thread_local! {
    static RUNNING: RefCell<Option<Rc<EventLoop>>> = const { RefCell::new(None) };
}

/// Something that is ready to run.
pub(super) enum Turn {
    // Resume a task, raising the exception in it.
    Step(Future, Option<Exception>),
    // Tell the watcher that the future is done.
    Done(Future, Watcher),
    // End the wait for a timer.
    Elapsed(Weak<Pause>),
    // Close a generator that the program dropped.
    Close(AsyncGenerator),
}

/// What a `sleep` waits for.
pub(super) struct Pause {
    pub(super) future: Future,
    // What the future gives once the time has passed.
    pub(super) result: Value,
}

struct Timer {
    // In seconds since the loop started.
    when: f64,
    // Timers of the same time fire in the order of their creation.
    order: u64,
    // Gone once the `sleep` that waits for it ends.
    pause: Weak<Pause>,
}

impl Ord for Timer {
    // The heap gives the greatest first, which is the earliest.
    fn cmp(&self, other: &Self) -> Ordering {
        let earlier = other.when.total_cmp(&self.when);
        earlier.then_with(|| other.order.cmp(&self.order))
    }
}

impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Timer {}

pub(super) struct EventLoop {
    this: Weak<EventLoop>,
    started: Instant,
    ready: RefCell<VecDeque<Turn>>,
    timers: RefCell<BinaryHeap<Timer>>,
    // How many timers the loop has had.
    timed: Cell<u64>,
    // The tasks that are not done, by their number.
    tasks: RefCell<BTreeMap<u64, Future>>,
    created: Cell<u64>,
    // The asynchronous generators that started in the loop.
    generators: RefCell<Vec<WeakGenerator>>,
    // The future that the loop runs for, until it is done.
    target: RefCell<Option<Future>>,
}

/// The loop that `asyncio.run` started, which ends when this drops.
pub(super) struct Active(Rc<EventLoop>);

impl Deref for Active {
    type Target = EventLoop;

    fn deref(&self) -> &EventLoop {
        &self.0
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        // What the loop still holds drops without a running loop.
        Hooks::install(None);
        let running = RUNNING.with(RefCell::take);
        drop(running);
    }
}

/// Start a loop, which must be the only one of the thread.
pub(super) fn enter() -> Result<Active> {
    if RUNNING.with_borrow(Option::is_some) {
        let message = "asyncio.run() cannot be called from a running event loop";
        return Err(raise!(RuntimeError, "{message}"));
    }
    let active = Rc::new_cyclic(|this| EventLoop {
        this: this.clone(),
        started: Instant::now(),
        ready: RefCell::default(),
        timers: RefCell::default(),
        timed: Cell::new(0),
        tasks: RefCell::default(),
        created: Cell::new(0),
        generators: RefCell::default(),
        target: RefCell::default(),
    });
    RUNNING.set(Some(Rc::clone(&active)));
    Hooks::install(Some(Hooks {
        started: |generator| {
            if let Ok(active) = running() {
                active.keep(generator);
            }
        },
        dropped: |generator| {
            if let Ok(active) = running() {
                active.soon(Turn::Close(generator));
            }
        },
    }));
    Ok(Active(active))
}

/// The loop that runs the code that asks.
pub(super) fn running() -> Result<Rc<EventLoop>> {
    let running = RUNNING.with_borrow(Clone::clone);
    running.ok_or_else(|| raise!(RuntimeError, "no running event loop"))
}

/// A coroutine that closes `generator`.
pub(super) fn closing(generator: AsyncGenerator) -> Coroutine {
    Coroutine::new("aclose", |yields| async move {
        yields.aclose(generator).await?;
        Ok(Value::None)
    })
}

// What a timer ends, if something still waits for it.
fn waiting(pause: &Weak<Pause>) -> Option<Rc<Pause>> {
    pause.upgrade().filter(|pause| !pause.future.is_done())
}

impl EventLoop {
    pub(super) fn handle(&self) -> Weak<Self> {
        self.this.clone()
    }

    /// Run `turn` after everything that is ready now.
    pub(super) fn soon(&self, turn: Turn) {
        self.ready.borrow_mut().push_back(turn);
    }

    /// End `pause` once `delay` seconds have passed, unless it drops before.
    pub(super) fn after(&self, delay: f64, pause: &Rc<Pause>) {
        let order = self.timed.get();
        self.timed.set(order + 1);
        let mut timers = self.timers.borrow_mut();
        if timers.len() == timers.capacity() {
            timers.retain(|timer| waiting(&timer.pause).is_some());
            // The next search is after as many timers as this one kept.
            let kept = timers.len();
            timers.reserve(kept.max(1));
        }
        timers.push(Timer {
            when: self.time() + delay,
            order,
            pause: Rc::downgrade(pause),
        });
    }

    /// How many timers the loop keeps.
    #[cfg(test)]
    pub(super) fn timers(&self) -> usize {
        self.timers.borrow().len()
    }

    fn time(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// The number of the next task.
    pub(super) fn number(&self) -> u64 {
        let number = self.created.get();
        self.created.set(number + 1);
        number
    }

    /// Record a new task.
    pub(super) fn add(&self, number: u64, task: &Future) {
        self.tasks.borrow_mut().insert(number, task.clone());
    }

    /// Forget a task that is done.
    pub(super) fn remove(&self, number: u64) {
        let removed = self.tasks.borrow_mut().remove(&number);
        drop(removed);
    }

    /// The tasks that are not done.
    pub(super) fn pending(&self) -> Vec<Future> {
        self.tasks.borrow().values().cloned().collect()
    }

    // Record a generator that starts.
    fn keep(&self, generator: &AsyncGenerator) {
        let mut generators = self.generators.borrow_mut();
        if generators.len() == generators.capacity() {
            generators.retain(|generator| generator.upgrade().is_some());
        }
        generators.push(generator.downgrade());
    }

    /// Take the generators that still exist.
    pub(super) fn generators(&self) -> Vec<AsyncGenerator> {
        let generators = self.generators.take();
        generators
            .iter()
            .filter_map(WeakGenerator::upgrade)
            .collect()
    }

    /// Run the loop until `future` is done, and give its result.
    ///
    /// # Errors
    ///
    /// Raises what the future raises, and the `SystemExit` of any task.
    pub(super) fn complete(&self, future: &Future) -> Result<Value> {
        if future.is_done() {
            self.soon(Turn::Done(future.clone(), Watcher::Loop));
        } else {
            future.watch(Watcher::Loop);
        }
        self.target.replace(Some(future.clone()));
        while self.target.borrow().is_some() {
            self.turn()?;
        }
        future.result()
    }

    // Run what is ready, after a wait if nothing is.
    fn turn(&self) -> Result<()> {
        self.wait();
        let count = self.ready.borrow().len();
        for _ in 0..count {
            let next = self.ready.borrow_mut().pop_front();
            match next {
                None => break,
                Some(Turn::Step(task, thrown)) => task::step(self, &task, thrown)?,
                Some(Turn::Done(future, watcher)) => self.notify(&future, &watcher)?,
                Some(Turn::Elapsed(pause)) => {
                    if let Some(pause) = waiting(&pause) {
                        pause.future.finish(pause.result.clone());
                    }
                }
                Some(Turn::Close(generator)) => {
                    task::create(self, closing(generator));
                }
            }
        }
        Ok(())
    }

    fn notify(&self, future: &Future, watcher: &Watcher) -> Result<()> {
        match watcher {
            Watcher::Task(task) => return task::step(self, task, future.result().err()),
            Watcher::Gathering(outer) => gathering::collect(outer, future),
            // A `SystemExit` can end the wait for a future before it is done.
            Watcher::Loop => {
                self.target.borrow_mut().take_if(|target| target == future);
            }
        }
        Ok(())
    }

    // Wait until something is ready.
    fn wait(&self) {
        loop {
            let next = self.next_timer();
            if !self.ready.borrow().is_empty() {
                break;
            }
            let Some(when) = next else {
                // Tasks that wait for each other never end.
                thread::park();
                continue;
            };
            let delay = when - self.time();
            if delay <= 0.0 {
                break;
            }
            thread::sleep(Duration::from_secs_f64(delay.min(LONGEST_WAIT)));
        }
        let now = self.time();
        let mut timers = self.timers.borrow_mut();
        while timers.peek().is_some_and(|timer| timer.when <= now) {
            if let Some(timer) = timers.pop() {
                self.soon(Turn::Elapsed(timer.pause));
            }
        }
    }

    // When the first timer fires that something still waits for.
    fn next_timer(&self) -> Option<f64> {
        let mut timers = self.timers.borrow_mut();
        while let Some(timer) = timers.peek() {
            // This drops no future that holds a value of the program.
            if waiting(&timer.pause).is_some() {
                return Some(timer.when);
            }
            timers.pop();
        }
        None
    }
}
