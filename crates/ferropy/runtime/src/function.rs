//! Functions that a program keeps as values.

use std::{
    cell::RefCell,
    fmt,
    hash::{Hash, Hasher},
    mem,
    rc::Rc,
};

use crate::{
    Result, Value,
    arguments::{self, Arguments},
};

/// A function that a variable or a container holds, or that a function
/// returns. Every such function takes tagged arguments and returns a tagged
/// value, so code calls one without knowing which function it holds.
///
/// Copies share one function object. Each handle that [`Function::new`]
/// makes is another object, while two of [`Function::builtin`] with the same
/// name are the same one.
#[derive(Clone)]
pub struct Function(Option<Object>);

type Object = Rc<Named<dyn Fn(&mut [Value]) -> Result<Value>>>;

struct Named<F: ?Sized> {
    name: &'static str,
    builtin: bool,
    code: F,
}

impl Function {
    /// A new function object named `name`, which runs `code`. The code can
    /// take the arguments out of the slice.
    #[must_use]
    pub fn new(name: &'static str, code: impl Fn(&mut [Value]) -> Result<Value> + 'static) -> Self {
        Self(Some(Rc::new(Named {
            name,
            builtin: false,
            code,
        })))
    }

    /// The builtin function, class or method named `name`.
    #[must_use]
    pub fn builtin(
        name: &'static str,
        code: impl Fn(&mut [Value]) -> Result<Value> + 'static,
    ) -> Self {
        Self(Some(Rc::new(Named {
            name,
            builtin: true,
            code,
        })))
    }

    fn object(&self) -> &Object {
        self.0.as_ref().expect("only dropping takes the object")
    }

    /// Call the function with positional arguments.
    ///
    /// # Errors
    ///
    /// Raises the exception that the function raises, or a type error for
    /// arguments that the function does not take.
    pub fn call(&self, arguments: &mut [Value]) -> Result<Value> {
        (self.object().code)(arguments)
    }

    /// Call the function that a class holds with an object of the class, the
    /// first of `arguments`. Only a function written in Python takes the
    /// object. Python does not bind a builtin.
    ///
    /// # Errors
    ///
    /// Raises what [`Function::call`] raises.
    pub fn call_bound(&self, arguments: &mut [Value]) -> Result<Value> {
        let first = usize::from(self.object().builtin);
        self.call(&mut arguments[first..])
    }

    /// The text of the function.
    #[must_use]
    pub fn repr(&self) -> String {
        format!("<function {}>", self.object().name)
    }
}

impl PartialEq for Function {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (self.object(), other.object());
        Rc::ptr_eq(a, b) || a.builtin && b.builtin && a.name == b.name
    }
}

impl Eq for Function {}

impl Hash for Function {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let object = self.object();
        if object.builtin {
            object.name.hash(state);
        } else {
            Rc::as_ptr(object).cast::<()>().hash(state);
        }
    }
}

impl fmt::Debug for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

thread_local! {
    // The functions that wait for the one being dropped.
    static PENDING: RefCell<Option<Vec<Object>>> = const { RefCell::new(None) };
}

// A function can hold another function, and so on to any depth, so dropping
// one drops those it holds afterwards instead of recursing.
impl Drop for Function {
    fn drop(&mut self) {
        let Some(object) = self.0.take_if(|object| Rc::strong_count(object) == 1) else {
            return;
        };
        let mut object = Some(object);
        // Once the thread has dropped the queue, `object` drops here.
        let _ = PENDING.try_with(|pending| {
            if let Some(waiting) = pending.borrow_mut().as_mut() {
                waiting.extend(object.take());
                return;
            }
            pending.replace(Some(Vec::new()));
            while let Some(next) = object.take() {
                drop(next);
                object = pending.borrow_mut().as_mut().and_then(Vec::pop);
            }
            pending.replace(None);
        });
    }
}

/// Run `code`, in which functions drop at once even while another function is
/// being dropped. A `__del__` that a drop runs needs this, since what it drops
/// must be finalized before it goes on.
pub(crate) fn undeferred<T>(code: impl FnOnce() -> T) -> T {
    let waiting = PENDING.try_with(RefCell::take);
    let result = code();
    // Once the thread has dropped the queue, no function waits.
    let _ = PENDING.try_with(|pending| pending.replace(waiting.unwrap_or_default()));
    result
}

/// Take the arguments of a call of `function`, which requires every one of
/// `parameters`.
///
/// # Errors
///
/// Raises a type error for another number of arguments.
pub fn exact<const N: usize>(
    function: &str,
    parameters: [&str; N],
    arguments: &mut [Value],
) -> Result<[Value; N]> {
    let passed = arguments.len();
    let arguments: &mut [Value; N] = arguments
        .try_into()
        .map_err(|_| arguments::mismatched(function, &parameters, passed))?;
    Ok(arguments.each_mut().map(mem::take))
}

/// The arguments of a call of `function`, to bind to parameters that have
/// defaults or collect other arguments.
#[must_use]
pub fn positional(function: &'static str, arguments: &mut [Value]) -> Arguments {
    let mut bound = Arguments::new(function);
    for argument in arguments {
        bound.push(mem::take(argument));
    }
    bound
}

#[cfg(test)]
mod tests;
