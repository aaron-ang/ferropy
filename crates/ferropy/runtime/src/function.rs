//! Functions that a program keeps as values.

use std::{
    array,
    cell::RefCell,
    fmt,
    hash::{Hash, Hasher},
    iter, mem,
    rc::Rc,
};

use crate::{
    AnyObject, Class, Result, Value,
    arguments::{self, Arguments},
    compare, object, raise,
};

/// A function that a variable or a container holds, or that a function
/// returns. Every such function takes tagged arguments and returns a tagged
/// value, so code calls one without knowing which function it holds.
///
/// Copies share one function object. Each handle that [`Function::new`]
/// makes is another object, while two of [`Function::builtin`] or
/// [`Function::library`] with the same module and name are the same one.
#[derive(Clone)]
pub struct Function(Option<Object>);

type Object = Rc<Named<dyn Fn(Passed<'_>) -> Result<Value>>>;

/// The arguments of a call, as a function's code receives them, in the style
/// of `CPython`'s vectorcall: the values of the positional arguments, then the
/// values of the keyword arguments, whose names the last part of the slice
/// lists in order.
pub struct Passed<'a> {
    values: &'a mut [Value],
    names: &'a [&'a str],
}

impl<'a> Passed<'a> {
    /// The arguments whose values are `values`, where the last `names.len()`
    /// of them are keyword arguments with those names.
    #[must_use]
    pub fn new(values: &'a mut [Value], names: &'a [&'a str]) -> Self {
        Self { values, names }
    }

    /// The positional arguments.
    #[must_use]
    pub fn leading(&self) -> &[Value] {
        &self.values[..self.values.len() - self.names.len()]
    }

    /// Copy the positional arguments.
    #[must_use]
    pub fn positional(&self) -> Vec<Value> {
        self.leading().to_vec()
    }

    // The names of the keyword arguments.
    pub(crate) fn names(&self) -> &'a [&'a str] {
        self.names
    }

    /// Report whether the call passes no arguments.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

impl<'a> From<&'a mut [Value]> for Passed<'a> {
    fn from(values: &'a mut [Value]) -> Self {
        Self::new(values, &[])
    }
}

struct Named<F: ?Sized> {
    name: &'static str,
    origin: Origin,
    code: F,
}

// What a function object stands for, which decides what it equals.
enum Origin {
    // A `def` or a lambda.
    Python,
    // A function of `module` in the standard library, or an unbound method of a
    // built-in type, which its name and the module identify.
    Library { module: &'static str },
    // A method of a built-in type that holds its receiver, which its name and
    // the identity of the receiver tell apart.
    BuiltinMethod { object: Value },
    // A class, which a call makes an instance of.
    Class(Class),
    // A Python function bound to `object`, which a call passes first.
    Bound { function: Function, object: Value },
    // A method that knows its class, which only identity tells apart.
    Method,
    // An object with a `__call__`, which a value holds as the object itself.
    Object { object: AnyObject },
}

impl Function {
    /// A new function object named `name`, which runs `code`. The code can
    /// take the arguments out of the slice.
    #[must_use]
    pub fn new(name: &'static str, code: impl Fn(Passed<'_>) -> Result<Value> + 'static) -> Self {
        Self(Some(Rc::new(Named {
            name,
            origin: Origin::Python,
            code,
        })))
    }

    /// A method that already knows its class, such as one a class holds as a
    /// value of its own. It has the type `method`, equals only itself, and
    /// binding it gives it again. A call through a class leaves out the object,
    /// as it does for a builtin.
    #[must_use]
    pub fn class_method(
        name: &'static str,
        code: impl Fn(Passed<'_>) -> Result<Value> + 'static,
    ) -> Self {
        Self(Some(Rc::new(Named {
            name,
            origin: Origin::Method,
            code,
        })))
    }

    /// The builtin function or method named `name`.
    #[must_use]
    pub fn builtin(
        name: &'static str,
        code: impl Fn(Passed<'_>) -> Result<Value> + 'static,
    ) -> Self {
        Self::library("builtins", name, code)
    }

    /// The function named `name` in the standard library module `module`.
    /// Functions of different modules are different, even with one name.
    #[must_use]
    pub fn library(
        module: &'static str,
        name: &'static str,
        code: impl Fn(Passed<'_>) -> Result<Value> + 'static,
    ) -> Self {
        Self(Some(Rc::new(Named {
            name,
            origin: Origin::Library { module },
            code,
        })))
    }

    /// The method named `name` of `object`, a value of a built-in type, which
    /// `code` holds too. It equals the same method of the same object.
    #[must_use]
    pub fn builtin_method(
        name: &'static str,
        object: Value,
        code: impl Fn(Passed<'_>) -> Result<Value> + 'static,
    ) -> Self {
        Self(Some(Rc::new(Named {
            name,
            origin: Origin::BuiltinMethod { object },
            code,
        })))
    }

    fn object(&self) -> &Object {
        self.0.as_ref().expect("only dropping takes the object")
    }

    /// The name that the function was made with.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.object().name
    }

    /// Call the function with positional arguments.
    ///
    /// # Errors
    ///
    /// Raises the exception that the function raises, or a type error for
    /// arguments that the function does not take.
    pub fn call(&self, arguments: &mut [Value]) -> Result<Value> {
        self.call_named(arguments, &[])
    }

    /// Call the function with positional arguments, then keyword arguments
    /// whose values follow them and whose names are `names`.
    ///
    /// # Errors
    ///
    /// Raises what [`Function::call`] raises.
    pub fn call_named(&self, arguments: &mut [Value], names: &[&str]) -> Result<Value> {
        (self.object().code)(Passed::new(arguments, names))
    }

    /// Call the function with arguments that a call merged from starred and
    /// `**` arguments.
    ///
    /// # Errors
    ///
    /// Raises a type error for a `**` key that is not a string, and what
    /// [`Function::call`] raises.
    pub fn call_unpacked(&self, arguments: Arguments) -> Result<Value> {
        arguments.passed(|passed| (self.object().code)(passed))
    }

    /// Call the function that a class holds with an object of the class, the
    /// first of `arguments`. Only a function written in Python takes the
    /// object. Python does not bind a builtin or a class.
    ///
    /// # Errors
    ///
    /// Raises what [`Function::call`] raises.
    pub fn call_bound(&self, arguments: &mut [Value]) -> Result<Value> {
        self.call_bound_named(arguments, &[])
    }

    /// Call the function that a class holds, as [`Function::call_bound`] does,
    /// with the keyword arguments of [`Function::call_named`].
    ///
    /// # Errors
    ///
    /// Raises what [`Function::call`] raises.
    pub fn call_bound_named(&self, arguments: &mut [Value], names: &[&str]) -> Result<Value> {
        let first = usize::from(!matches!(self.object().origin, Origin::Python));
        self.call_named(&mut arguments[first..], names)
    }

    /// Call the function that a class holds with `object` and the merged
    /// `arguments`, as [`Function::call_bound`] does.
    ///
    /// # Errors
    ///
    /// Raises what [`Function::call`] raises.
    pub fn call_bound_unpacked(&self, object: Value, mut arguments: Arguments) -> Result<Value> {
        if matches!(self.object().origin, Origin::Python) {
            arguments.prepend(object);
        }
        self.call_unpacked(arguments)
    }

    /// The value that reading the function through `object` gives. A function
    /// written in Python gives a bound method, which passes `object` first.
    /// Python does not bind a builtin, a class or a bound method, so those
    /// give themselves.
    #[must_use]
    pub fn bind(&self, object: Value) -> Self {
        if !matches!(self.object().origin, Origin::Python) {
            return self.clone();
        }
        let (function, bound) = (self.clone(), object.clone());
        Self(Some(Rc::new(Named {
            name: self.name(),
            origin: Origin::Bound {
                function: self.clone(),
                object,
            },
            code: move |mut passed: Passed<'_>| {
                call_with_object(&function, bound.clone(), &mut passed)
            },
        })))
    }

    // The function that calls an object with its `__call__`, which is `call`,
    // unbound.
    pub(crate) fn called(object: AnyObject, call: Function) -> Self {
        let code_object = object.clone();
        Self(Some(Rc::new(Named {
            name: "__call__",
            origin: Origin::Object { object },
            code: move |mut passed: Passed<'_>| {
                call_with_object(&call, Value::Object(code_object.clone()), &mut passed)
            },
        })))
    }

    // The object that the function stands for, if it was made from one.
    pub(crate) fn held_object(&self) -> Option<AnyObject> {
        match &self.object().origin {
            Origin::Object { object } => Some(object.clone()),
            _ => None,
        }
    }

    /// The class that the function calls, if it was made from one.
    pub(crate) fn class(&self) -> Option<Class> {
        match &self.object().origin {
            Origin::Class(class) => Some(*class),
            Origin::Python
            | Origin::Library { .. }
            | Origin::BuiltinMethod { .. }
            | Origin::Bound { .. }
            | Origin::Method
            | Origin::Object { .. } => None,
        }
    }

    /// The class of the function, as `type` gives it.
    pub(crate) fn class_of(&self) -> Class {
        match &self.object().origin {
            Origin::Python => Class::Function,
            Origin::Library { .. } | Origin::BuiltinMethod { .. } => Class::BuiltinFunction,
            Origin::Bound { .. } | Origin::Method => Class::Method,
            Origin::Class(_) => Class::Type,
            Origin::Object { object } => object::class_of(object),
        }
    }

    /// The text of the function.
    #[must_use]
    pub fn repr(&self) -> String {
        match &self.object().origin {
            Origin::Class(class) => class.repr(),
            Origin::Bound { .. } | Origin::Method => format!("<bound method {}>", self.name()),
            Origin::Python
            | Origin::Library { .. }
            | Origin::BuiltinMethod { .. }
            | Origin::Object { .. } => {
                format!("<function {}>", self.name())
            }
        }
    }
}

// Call `function` with `object` as its first argument, or without it if Python
// does not bind `function`.
fn call_with_object(function: &Function, object: Value, passed: &mut Passed<'_>) -> Result<Value> {
    let mut values: Vec<Value> = iter::once(object)
        .chain(passed.values.iter_mut().map(mem::take))
        .collect();
    function.call_bound_named(&mut values, passed.names)
}

impl From<Class> for Function {
    fn from(class: Class) -> Self {
        Self(Some(Rc::new(Named {
            name: class.name(),
            origin: Origin::Class(class),
            code: move |arguments: Passed<'_>| class.create(arguments),
        })))
    }
}

// Bound methods are equal when their functions are equal and their objects are
// the same object. Comparing identity runs no user code.
impl PartialEq for Function {
    fn eq(&self, other: &Self) -> bool {
        let (left, right) = (self.object(), other.object());
        if Rc::ptr_eq(left, right) {
            return true;
        }
        match (&left.origin, &right.origin) {
            (Origin::Library { module: first }, Origin::Library { module: second }) => {
                left.name == right.name && first == second
            }
            (Origin::BuiltinMethod { object: first }, Origin::BuiltinMethod { object: second }) => {
                left.name == right.name && compare::same_receiver(first, second)
            }
            (Origin::Class(first), Origin::Class(second)) => first == second,
            (Origin::Object { object: first }, Origin::Object { object: second }) => {
                first.id() == second.id()
            }
            (
                Origin::Bound {
                    function: first_function,
                    object: first_object,
                },
                Origin::Bound {
                    function: second_function,
                    object: second_object,
                },
            ) => {
                compare::same_receiver(first_object, second_object)
                    && first_function == second_function
            }
            _ => false,
        }
    }
}

impl Eq for Function {}

impl Hash for Function {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let object = self.object();
        match &object.origin {
            Origin::Python | Origin::Method => Rc::as_ptr(object).cast::<()>().hash(state),
            Origin::Library { module } => (module, object.name).hash(state),
            Origin::BuiltinMethod { .. } => object.name.hash(state),
            Origin::Class(class) => class.hash(state),
            Origin::Object { object } => object.id().hash(state),
            Origin::Bound {
                function,
                object: bound,
            } => {
                function.hash(state);
                // Only an object has an identity that a hash can take. Other
                // values hash alike, which equal bound methods still do.
                if let Value::Object(bound) = bound {
                    bound.id().hash(state);
                }
            }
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
/// `parameters`, each of which takes a positional or a keyword argument.
/// Without keyword arguments a call takes its values in order.
///
/// # Errors
///
/// Raises a type error for another number of arguments, for a keyword that
/// names no parameter or one that the call already passed, and for a missing
/// argument.
pub fn exact<'a, const N: usize>(
    function: &'static str,
    parameters: [&'static str; N],
    arguments: impl Into<Passed<'a>>,
) -> Result<[Value; N]> {
    let passed = arguments.into();
    if passed.names.is_empty() {
        let count = passed.values.len();
        let values: &mut [Value; N] = passed
            .values
            .try_into()
            .map_err(|_| arguments::mismatched(function, &parameters, count))?;
        return Ok(values.each_mut().map(mem::take));
    }
    let parameters =
        parameters.map(|name| arguments::Parameter::new(name, arguments::Kind::Positional, true));
    let mut bound = collect(function, passed)?.bind(function, &parameters, &[false; N], 0)?;
    Ok(array::from_fn(|index| bound.required(index)))
}

/// The arguments of a call of `function`, to bind to parameters that have
/// defaults or collect other arguments.
///
/// # Errors
///
/// Raises a type error for a keyword argument that the call already passed.
pub fn collect<'a>(function: &'static str, arguments: impl Into<Passed<'a>>) -> Result<Arguments> {
    let passed: Passed = arguments.into();
    let Passed { values, names } = passed;
    let positional = values.len() - names.len();
    let (positional, keywords) = values.split_at_mut(positional);
    let mut bound = Arguments::new(function);
    for value in positional {
        bound.push(mem::take(value));
    }
    for (name, value) in names.iter().zip(keywords) {
        bound.keyword(name, mem::take(value))?;
    }
    Ok(bound)
}

/// Take the arguments of a builtin that takes at most `N` positional arguments
/// and no keyword arguments. A missing argument is `None`.
///
/// # Errors
///
/// Raises a type error for a keyword argument and for more than `N` arguments.
pub fn optional<'a, const N: usize>(
    function: &str,
    arguments: impl Into<Passed<'a>>,
) -> Result<[Option<Value>; N]> {
    let passed = unnamed(function, arguments)?;
    let count = passed.values.len();
    if count > N {
        return Err(raise!(
            TypeError,
            "{function}() takes at most {N} arguments ({count} given)"
        ));
    }
    let mut values: [Option<Value>; N] = array::from_fn(|_| None);
    for (slot, value) in values.iter_mut().zip(passed.values.iter_mut()) {
        *slot = Some(mem::take(value));
    }
    Ok(values)
}

/// Take the arguments of a builtin that takes none by name.
///
/// # Errors
///
/// Raises a type error when the call passes a keyword argument.
pub fn unnamed<'a>(function: &str, arguments: impl Into<Passed<'a>>) -> Result<Passed<'a>> {
    let passed = arguments.into();
    if passed.names.is_empty() {
        Ok(passed)
    } else {
        Err(raise!(TypeError, "{function}() takes no keyword arguments"))
    }
}

#[cfg(test)]
mod tests;
