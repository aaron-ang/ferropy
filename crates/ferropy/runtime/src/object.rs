//! Instances of the program's classes.
//!
//! Generated code names only these types, so how an object is shared, how an
//! attribute is stored and when an object is finalized are decided here.
//!
//! An object is finalized when its last handle drops, while the handle still
//! counts, so `__del__` can store `self` elsewhere to keep the object. Its
//! attributes are released only once no handle is left: whatever that runs
//! can no longer reach the object.

use std::{
    any::Any,
    cell::{Cell, RefCell},
    fmt, iter,
    ops::Deref,
    ptr,
    rc::{Rc, Weak},
    result,
    thread::LocalKey,
};

use num_traits::Zero;

use crate::{
    Class, Exception, ExceptionKind, Function, Generator, Global, GroupState, Order, PyDict, PyInt,
    PyNumber, PyTuple, Python, Raisable, Result, Value, WeakRefs, compare, deferred, eprintln,
    error, function::Passed, hash, key::Refusal, python, raise, repr, value,
};

mod extra;

pub use extra::Extra;

/// What the runtime knows about a class of the program.
pub struct Description {
    /// The class's name.
    pub name: &'static str,
    /// The name of the module that defines the class.
    pub module: &'static str,
    /// The rest of its method resolution order, without `object`.
    pub bases: &'static [&'static Description],
    /// Make an instance from the arguments of a call that does not name the
    /// class. A program sets it for the classes that it reads as values.
    pub construct: Option<Construct>,
    /// Read the members, if the class inherits from `enum.Enum`.
    pub members: Option<fn() -> PyTuple>,
    /// The class's metaclass, if it is a program metaclass other than `type`.
    pub metaclass: Option<&'static Description>,
    /// Whether this class itself inherits from `type` (is a metaclass).
    pub is_metaclass: bool,
    /// Make an instance bypassing a metaclass's `__call__`, as `type.__call__`
    /// does from `super().__call__` inside a metaclass.
    pub type_construct: Option<Construct>,
}

/// A function that makes an instance of a class of the program.
pub type Construct = fn(Passed<'_>) -> Result<Value>;

impl Description {
    /// Empty defaults for optional fields in static [`Description`] literals.
    pub const PLAIN: Self = Self {
        name: "",
        module: "",
        bases: &[],
        construct: None,
        members: None,
        metaclass: None,
        is_metaclass: false,
        type_construct: None,
    };

    /// Report whether instances of the class are instances of `other`.
    #[must_use]
    pub fn inherits(&'static self, other: &'static Self) -> bool {
        ptr::eq(self, other) || self.bases.iter().any(|base| ptr::eq(*base, other))
    }
}

// Two classes of the program can have the same name.
impl PartialEq for Description {
    fn eq(&self, other: &Self) -> bool {
        ptr::eq(self, other)
    }
}

impl Eq for Description {}

impl fmt::Debug for Description {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.module, self.name)
    }
}

/// The attributes of an instance of one class.
pub trait Instance: Sized + 'static {
    /// The instance's class.
    const CLASS: &'static Description;

    /// The instance's own class.
    fn class(&self) -> &'static Description {
        Self::CLASS
    }

    /// What the instance holds as an exception, for a class of exceptions.
    fn raisable(&self) -> Option<&Raisable> {
        None
    }

    /// What the instance holds as an exception group, for a subclass of
    /// `BaseExceptionGroup`.
    fn group(&self) -> Option<&GroupState> {
        None
    }

    /// Build a derived exception group using the class's overridden `derive`
    /// method, or return `None` to use the inherited `BaseExceptionGroup.derive`.
    ///
    /// # Errors
    ///
    /// Raises what the overridden `derive` raises.
    fn derive(object: &Object<Self>, exceptions: Value) -> Result<Option<Exception>> {
        let _ = (object, exceptions);
        Ok(None)
    }

    /// Move every attribute value that could hold other objects to `values`,
    /// with [`Attribute::release`]. The last value moved is dropped first.
    fn release(&self, values: &mut Vec<Value>) {
        let _ = values;
    }

    /// The state of the instance's `__del__`, for a class that has one.
    fn finalizer(&self) -> Option<&Finalizer> {
        None
    }

    /// Weak references registered on the instance, for a weakrefable class.
    fn weakrefs(&self) -> Option<&WeakRefs> {
        None
    }

    /// Run the class's `__del__`.
    ///
    /// # Errors
    ///
    /// Raises what `__del__` raises.
    fn finalize(object: &Object<Self>) -> Result<()> {
        let _ = object;
        Ok(())
    }

    /// The text that the class's `__repr__` gives, or `None` for a class
    /// that inherits the one of a built-in class.
    ///
    /// # Errors
    ///
    /// Raises what `__repr__` raises, and `TypeError` if it returns anything
    /// but a string.
    fn repr(object: &Object<Self>) -> Result<Option<String>> {
        let _ = object;
        Ok(None)
    }

    /// The text that the class's `__str__` gives, or `None` for a class that
    /// inherits the one of a built-in class.
    ///
    /// # Errors
    ///
    /// Raises what `__str__` raises, and `TypeError` if it returns anything
    /// but a string.
    fn to_str(object: &Object<Self>) -> Result<Option<String>> {
        let _ = object;
        Ok(None)
    }

    /// The text that the class's `__format__` gives for `spec`, or `None` for a
    /// class that inherits the one of `object`.
    ///
    /// # Errors
    ///
    /// Raises what `__format__` raises, and `TypeError` if it returns anything
    /// but a string.
    fn format(object: &Object<Self>, spec: &str) -> Result<Option<String>> {
        let _ = (object, spec);
        Ok(None)
    }

    /// Whether the class has an `__eq__`. Objects of any other class are equal
    /// only to themselves.
    const COMPARES: bool = false;

    /// Call the class's `__eq__`, which `None` answers for `NotImplemented`.
    ///
    /// # Errors
    ///
    /// Raises what `__eq__` raises.
    fn equals(object: &Object<Self>, other: &Value) -> Result<Option<bool>> {
        let _ = (object, other);
        Ok(None)
    }

    /// Call the class's `__ne__`. A class without one inverts `equals`, as
    /// `object.__ne__` does, and `None` answers for `NotImplemented`.
    ///
    /// # Errors
    ///
    /// Raises what `__ne__` or `__eq__` raises.
    fn not_equals(object: &Object<Self>, other: &Value) -> Result<Option<bool>> {
        Ok(Self::equals(object, other)?.map(|equal| !equal))
    }

    /// Call the class's method for the ordering operator `op` on `object`, with
    /// `other` on the right. `None` answers for `NotImplemented`, and for a
    /// class without the method.
    ///
    /// # Errors
    ///
    /// Raises what the method raises.
    fn order(object: &Object<Self>, other: &Value, op: Order) -> Result<Option<bool>> {
        let _ = (object, other, op);
        Ok(None)
    }

    /// Call the class's `__iter__`, which `None` answers for a class without
    /// one. The iterator is a generator, or an object of a class with a
    /// `__next__`, which [`stepping`] steps.
    ///
    /// # Errors
    ///
    /// Raises what `__iter__` raises.
    fn iter(object: &Object<Self>) -> Result<Option<Generator>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__await__`, or return `None` for a class without one.
    ///
    /// # Errors
    ///
    /// Raises what `__await__` raises.
    fn waits(object: &Object<Self>) -> Result<Option<Generator>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__aiter__`, or return `None` for a class without one.
    ///
    /// # Errors
    ///
    /// Raises what `__aiter__` raises.
    fn aiter(object: &Object<Self>) -> Result<Option<Value>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__anext__`, which gives what an `async for` loop
    /// awaits, or return `None` for a class without one.
    ///
    /// # Errors
    ///
    /// Raises what `__anext__` raises.
    fn anext(object: &Object<Self>) -> Result<Option<Value>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__next__`, which `None` answers for a class without
    /// one. A `StopIteration` that it raises is the end of the items, and the
    /// caller decides that.
    ///
    /// # Errors
    ///
    /// Raises what `__next__` raises.
    fn next(object: &Object<Self>) -> Result<Option<Value>> {
        let _ = object;
        Ok(None)
    }

    /// Whether the class has a `__getitem__`, which `reversed` uses to read the
    /// items of an object that has a `__len__`.
    const SUBSCRIPTABLE: bool = false;

    /// Call the class's `__reversed__`, which `None` answers for a class without
    /// one. The iterator it returns steps as the iterator of [`Instance::iter`] does.
    ///
    /// # Errors
    ///
    /// Raises what `__reversed__` raises.
    fn reversed(object: &Object<Self>) -> Result<Option<Generator>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__getitem__` with `index`, which `None` answers for a
    /// class without one.
    ///
    /// # Errors
    ///
    /// Raises what `__getitem__` raises.
    fn item(object: &Object<Self>, index: PyInt) -> Result<Option<Value>> {
        let _ = (object, index);
        Ok(None)
    }

    /// Add the entries of an object with a `keys` method to `dict`, and report
    /// whether the class has one. Only a class that a held `dict` can read
    /// needs this.
    ///
    /// # Errors
    ///
    /// Raises what `keys` and `__getitem__` raise, and a type error for an
    /// unhashable key.
    fn merge(object: &Object<Self>, dict: &PyDict) -> Result<bool> {
        let _ = (object, dict);
        Ok(false)
    }

    /// Test the truth of an object of the class, with its `__bool__`, or else
    /// its `__len__`, and otherwise true.
    ///
    /// # Errors
    ///
    /// Raises what `__bool__` or `__len__` raises.
    fn truth(object: &Object<Self>) -> Result<bool> {
        Ok(Self::length(object)?.is_none_or(|length| !length.is_zero()))
    }

    /// Call the class's `__len__`, which `None` answers for a class without one.
    /// The length is checked as [`sized`] checks it.
    ///
    /// # Errors
    ///
    /// Raises what `__len__` raises, and the errors of [`sized`].
    fn length(object: &Object<Self>) -> Result<Option<PyInt>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__index__`, which `None` answers for a class without
    /// one.
    ///
    /// # Errors
    ///
    /// Raises what `__index__` raises.
    fn index(object: &Object<Self>) -> Result<Option<PyInt>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__int__`, which `None` answers for a class without
    /// one.
    ///
    /// # Errors
    ///
    /// Raises what `__int__` raises.
    fn int(object: &Object<Self>) -> Result<Option<PyInt>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__float__`, which `None` answers for a class without
    /// one. The result is checked as [`float_result`] checks it.
    ///
    /// # Errors
    ///
    /// Raises what `__float__` raises, and the error of [`float_result`].
    fn float(object: &Object<Self>) -> Result<Option<PyNumber>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__floor__`, which `None` answers for a class without
    /// one. The result is returned as the method gives it.
    ///
    /// # Errors
    ///
    /// Raises what `__floor__` raises.
    fn floor(object: &Object<Self>) -> Result<Option<Value>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__ceil__`, which `None` answers for a class without
    /// one. The result is returned as the method gives it.
    ///
    /// # Errors
    ///
    /// Raises what `__ceil__` raises.
    fn ceil(object: &Object<Self>) -> Result<Option<Value>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__trunc__`, which `None` answers for a class without
    /// one. The result is returned as the method gives it.
    ///
    /// # Errors
    ///
    /// Raises what `__trunc__` raises.
    fn trunc(object: &Object<Self>) -> Result<Option<Value>> {
        let _ = object;
        Ok(None)
    }

    /// Call the class's `__hash__`. A class without one answers `None`, and its
    /// objects hash by identity.
    ///
    /// # Errors
    ///
    /// Raises what `__hash__` raises, and `TypeError` for a class whose
    /// objects have no hash.
    fn hash(object: &Object<Self>) -> Result<Option<PyInt>> {
        let _ = object;
        Ok(None)
    }

    /// The class's `__call__` as a function that takes the object first, which
    /// calls of the object use. `None` answers for a class without one, and its
    /// objects are not callable.
    #[must_use]
    fn callable(object: &Object<Self>) -> Option<Function> {
        let _ = object;
        None
    }
}

// The class of the objects that `object()` makes.
struct Plain;

impl Instance for Plain {
    const CLASS: &'static Description = {
        static CLASS: Description = Description {
            name: "object",
            module: "builtins",
            bases: &[],
            construct: None,
            members: None,
            ..Description::PLAIN
        };
        &CLASS
    };
}

/// The error for reading a dict from an object whose class sets `keys` in
/// another way than as a method.
#[must_use]
pub fn unsupported_keys(class: &Description) -> Exception {
    raise!(
        NotImplementedError,
        "a dict from a '{}' object, whose `keys` is not a method, is not supported",
        class.name
    )
}

/// Make an object that has only an identity, as `object()` does.
pub(crate) fn plain() -> AnyObject {
    AnyObject::new(Plain)
}

/// The class of an object.
pub(crate) fn class_of(object: &AnyObject) -> Class {
    let class = object.class();
    if ptr::eq(class, Plain::CLASS) {
        Class::Object
    } else {
        Class::Program(class)
    }
}

/// A handle to an object of a class or, for a class with subclasses, of any
/// of those.
pub trait Handle: Sized {
    /// The class.
    const CLASS: &'static Description;

    /// The object's own class.
    fn class(&self) -> &'static Description;

    /// The object as an instance of the class, or `None` for any other.
    fn downcast(object: &AnyObject) -> Option<Self>;
}

impl<T: Instance> Handle for Object<T> {
    const CLASS: &'static Description = T::CLASS;

    fn class(&self) -> &'static Description {
        T::CLASS
    }

    fn downcast(object: &AnyObject) -> Option<Self> {
        let object: Rc<dyn Any> = Rc::clone(&object.0) as Rc<dyn Any>;
        object.downcast().ok().map(Self)
    }
}

/// Whether an object's `__del__` has run, which it does once.
#[derive(Debug, Default)]
pub struct Finalizer(Cell<bool>);

/// A Python object. Cloning the handle aliases the same object, as Python
/// names do.
pub struct Object<T: Instance>(Rc<Body<T>>);

struct Body<T: Instance>(T);

// Runs once no handle is left. Weakref callbacks run first (with strong count
// already zero, so every reference sees `None`), then nested attribute values
// are released from a list so a long chain of objects does not overflow the
// stack.
impl<T: Instance> Drop for Body<T> {
    fn drop(&mut self) {
        if let Some(weakrefs) = self.0.weakrefs() {
            weakrefs.clear();
        }
        let mut values = Vec::new();
        self.0.release(&mut values);
        value::release(values);
    }
}

// Run `__del__` unless it has run.
fn finalize<T: Instance>(object: &Object<T>) {
    if let Some(finalizer) = object.finalizer()
        && !finalizer.0.replace(true)
        && let Err(error) = deferred::undeferred(|| T::finalize(object))
    {
        eprintln!("Exception ignored in {}.__del__: {error}", T::CLASS.name);
    }
}

impl<T: Instance> Drop for Object<T> {
    #[inline]
    fn drop(&mut self) {
        // Handles alone decide this, not weak references.
        if self.finalizer().is_some() && Rc::strong_count(&self.0) == 1 {
            finalize(self);
        }
    }
}

/// The name of an attribute of an object, and the function that reads it.
pub type Field<T> = (&'static str, fn(&Object<T>) -> Result<Value>);

impl<T: Instance> Object<T> {
    /// Create an object with these attributes.
    #[must_use]
    pub fn new(attributes: T) -> Self {
        Self(Rc::new(Body(attributes)))
    }

    /// Report whether both handles name the same object, as `is` does.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Format the object as the `__repr__` of `object` or, for an exception,
    /// of `BaseException` does.
    ///
    /// # Errors
    ///
    /// Raises what formatting the arguments of an exception raises.
    pub fn default_repr(&self) -> Result<String> {
        repr::inherited(&self.clone().into())
    }

    /// Format the object as the `__repr__` that `dataclass` adds does, with the
    /// name of its class and the `fields` that it reads one at a time. Inside
    /// its own text, the object is `...`.
    ///
    /// # Errors
    ///
    /// Raises what reading or formatting a field raises.
    pub fn repr_fields(&self, fields: &[Field<T>]) -> Result<String> {
        repr::once(&self.clone().into(), || {
            let mut text = format!("{}(", T::CLASS.name);
            for (index, (name, read)) in fields.iter().enumerate() {
                if index > 0 {
                    text.push_str(", ");
                }
                text.push_str(name);
                text.push('=');
                text.push_str(&read(self)?.repr()?);
            }
            text.push(')');
            Ok(text)
        })
    }

    /// Format the object as the `__str__` of the built-in class that its
    /// class derives from does.
    ///
    /// # Errors
    ///
    /// Raises what the object's `__repr__` or formatting the arguments of an
    /// exception raises.
    pub fn default_str(&self) -> Result<String> {
        error::inherited(&self.clone().into())
    }
}

impl<T: Instance> Clone for Object<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: Instance> Deref for Object<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0.0
    }
}

// Objects compare by identity, as `object.__eq__` does.
impl<T: Instance> PartialEq for Object<T> {
    fn eq(&self, other: &Self) -> bool {
        self.is(other)
    }
}

impl<T: Instance> fmt::Debug for Object<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", T::CLASS.name)
    }
}

/// An object whose class is known only at run time.
pub struct AnyObject(Rc<dyn Erased>);

pub(crate) trait Erased: Any {
    fn class(&self) -> &'static Description;
    fn raisable(&self) -> Option<&Raisable>;
    fn weakrefs(&self) -> Option<&WeakRefs>;
    fn group(&self) -> Option<&GroupState>;
    fn derive(self: Rc<Self>, exceptions: Value) -> Result<Option<Exception>>;
    fn finalizes(&self) -> bool;
    fn finalize(self: Rc<Self>);
    fn release(&self, values: &mut Vec<Value>);
    fn repr(self: Rc<Self>) -> Result<Option<String>>;
    fn to_str(self: Rc<Self>) -> Result<Option<String>>;
    fn format(self: Rc<Self>, spec: &str) -> Result<Option<String>>;
    fn compares(&self) -> bool;
    fn equals(self: Rc<Self>, other: &Value) -> Result<Option<bool>>;
    fn not_equals(self: Rc<Self>, other: &Value) -> Result<Option<bool>>;
    fn order(self: Rc<Self>, other: &Value, op: Order) -> Result<Option<bool>>;
    fn hash(self: Rc<Self>) -> Result<Option<PyInt>>;
    fn callable(self: Rc<Self>) -> Option<Function>;
    fn truth(self: Rc<Self>) -> Result<bool>;
    fn length(self: Rc<Self>) -> Result<Option<PyInt>>;
    fn index(self: Rc<Self>) -> Result<Option<PyInt>>;
    fn int(self: Rc<Self>) -> Result<Option<PyInt>>;
    fn float(self: Rc<Self>) -> Result<Option<PyNumber>>;
    fn floor(self: Rc<Self>) -> Result<Option<Value>>;
    fn ceil(self: Rc<Self>) -> Result<Option<Value>>;
    fn trunc(self: Rc<Self>) -> Result<Option<Value>>;
    fn iterate(self: Rc<Self>) -> Result<Option<Generator>>;
    fn waits(self: Rc<Self>) -> Result<Option<Generator>>;
    fn aiter(self: Rc<Self>) -> Result<Option<Value>>;
    fn anext(self: Rc<Self>) -> Result<Option<Value>>;
    fn next_item(self: Rc<Self>) -> Result<Option<Value>>;
    fn subscriptable(&self) -> bool;
    fn reversed(self: Rc<Self>) -> Result<Option<Generator>>;
    fn item(self: Rc<Self>, index: PyInt) -> Result<Option<Value>>;
    fn merge(self: Rc<Self>, dict: &PyDict) -> Result<bool>;
}

impl<T: Instance> Erased for Body<T> {
    fn class(&self) -> &'static Description {
        self.0.class()
    }

    fn raisable(&self) -> Option<&Raisable> {
        self.0.raisable()
    }

    fn weakrefs(&self) -> Option<&WeakRefs> {
        self.0.weakrefs()
    }

    fn group(&self) -> Option<&GroupState> {
        self.0.group()
    }

    fn derive(self: Rc<Self>, exceptions: Value) -> Result<Option<Exception>> {
        T::derive(&Object(self), exceptions)
    }

    fn finalizes(&self) -> bool {
        self.0.finalizer().is_some()
    }

    fn finalize(self: Rc<Self>) {
        finalize(&Object(self));
    }

    fn release(&self, values: &mut Vec<Value>) {
        self.0.release(values);
    }

    fn repr(self: Rc<Self>) -> Result<Option<String>> {
        T::repr(&Object(self))
    }

    fn to_str(self: Rc<Self>) -> Result<Option<String>> {
        T::to_str(&Object(self))
    }

    fn format(self: Rc<Self>, spec: &str) -> Result<Option<String>> {
        T::format(&Object(self), spec)
    }

    fn compares(&self) -> bool {
        T::COMPARES
    }

    fn equals(self: Rc<Self>, other: &Value) -> Result<Option<bool>> {
        T::equals(&Object(self), other)
    }

    fn not_equals(self: Rc<Self>, other: &Value) -> Result<Option<bool>> {
        T::not_equals(&Object(self), other)
    }

    fn order(self: Rc<Self>, other: &Value, op: Order) -> Result<Option<bool>> {
        T::order(&Object(self), other, op)
    }

    fn hash(self: Rc<Self>) -> Result<Option<PyInt>> {
        T::hash(&Object(self))
    }

    fn callable(self: Rc<Self>) -> Option<Function> {
        T::callable(&Object(self))
    }

    fn truth(self: Rc<Self>) -> Result<bool> {
        T::truth(&Object(self))
    }

    fn length(self: Rc<Self>) -> Result<Option<PyInt>> {
        T::length(&Object(self))
    }

    fn index(self: Rc<Self>) -> Result<Option<PyInt>> {
        T::index(&Object(self))
    }

    fn int(self: Rc<Self>) -> Result<Option<PyInt>> {
        T::int(&Object(self))
    }

    fn float(self: Rc<Self>) -> Result<Option<PyNumber>> {
        T::float(&Object(self))
    }

    fn floor(self: Rc<Self>) -> Result<Option<Value>> {
        T::floor(&Object(self))
    }

    fn ceil(self: Rc<Self>) -> Result<Option<Value>> {
        T::ceil(&Object(self))
    }

    fn trunc(self: Rc<Self>) -> Result<Option<Value>> {
        T::trunc(&Object(self))
    }

    fn iterate(self: Rc<Self>) -> Result<Option<Generator>> {
        T::iter(&Object(self))
    }

    fn waits(self: Rc<Self>) -> Result<Option<Generator>> {
        T::waits(&Object(self))
    }

    fn aiter(self: Rc<Self>) -> Result<Option<Value>> {
        T::aiter(&Object(self))
    }

    fn anext(self: Rc<Self>) -> Result<Option<Value>> {
        T::anext(&Object(self))
    }

    fn merge(self: Rc<Self>, dict: &PyDict) -> Result<bool> {
        T::merge(&Object(self), dict)
    }

    fn next_item(self: Rc<Self>) -> Result<Option<Value>> {
        T::next(&Object(self))
    }

    fn subscriptable(&self) -> bool {
        T::SUBSCRIPTABLE
    }

    fn reversed(self: Rc<Self>) -> Result<Option<Generator>> {
        T::reversed(&Object(self))
    }

    fn item(self: Rc<Self>, index: PyInt) -> Result<Option<Value>> {
        T::item(&Object(self), index)
    }
}

impl AnyObject {
    pub(crate) fn new(attributes: impl Instance) -> Self {
        Self(Rc::new(Body(attributes)))
    }

    pub(crate) fn raisable(&self) -> Option<&Raisable> {
        self.0.raisable()
    }

    pub(crate) fn weakrefs(&self) -> Option<&WeakRefs> {
        self.0.weakrefs()
    }

    pub(crate) fn downgrade(&self) -> Weak<dyn Erased> {
        Rc::downgrade(&self.0)
    }

    pub(crate) fn upgrade(weak: &Weak<dyn Erased>) -> Option<Self> {
        weak.upgrade().map(Self)
    }

    pub(crate) fn group(&self) -> Option<&GroupState> {
        self.0.group()
    }

    pub(crate) fn own_derive(&self, exceptions: Value) -> Result<Option<Exception>> {
        Rc::clone(&self.0).derive(exceptions)
    }

    pub(crate) fn class(&self) -> &'static Description {
        self.0.class()
    }

    pub(crate) fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    // The function that calls the object, if its class has a `__call__`.
    pub(crate) fn callable(&self) -> Option<Function> {
        let call = Rc::clone(&self.0).callable()?;
        Some(Function::called(self.clone(), call))
    }

    pub(crate) fn own_repr(&self) -> Result<Option<String>> {
        Rc::clone(&self.0).repr()
    }

    pub(crate) fn own_str(&self) -> Result<Option<String>> {
        Rc::clone(&self.0).to_str()
    }

    pub(crate) fn own_format(&self, spec: &str) -> Result<Option<String>> {
        Rc::clone(&self.0).format(spec)
    }

    // Report whether an `__eq__` decides which values the object equals.
    pub(crate) fn compares(&self) -> bool {
        self.0.compares()
    }

    pub(crate) fn equals(&self, other: &Value) -> Result<Option<bool>> {
        Rc::clone(&self.0).equals(other)
    }

    pub(crate) fn not_equals(&self, other: &Value) -> Result<Option<bool>> {
        Rc::clone(&self.0).not_equals(other)
    }

    pub(crate) fn order(&self, other: &Value, op: Order) -> Result<Option<bool>> {
        Rc::clone(&self.0).order(other, op)
    }

    // Test the truth of the object, which calls its `__bool__` or `__len__`.
    pub(crate) fn truth(&self) -> Result<bool> {
        Rc::clone(&self.0).truth()
    }

    pub(crate) fn length(&self) -> Result<Option<PyInt>> {
        Rc::clone(&self.0).length()
    }

    pub(crate) fn index(&self) -> Result<Option<PyInt>> {
        Rc::clone(&self.0).index()
    }

    pub(crate) fn int(&self) -> Result<Option<PyInt>> {
        Rc::clone(&self.0).int()
    }

    pub(crate) fn float(&self) -> Result<Option<PyNumber>> {
        Rc::clone(&self.0).float()
    }

    pub(crate) fn floor(&self) -> Result<Option<Value>> {
        Rc::clone(&self.0).floor()
    }

    pub(crate) fn ceil(&self) -> Result<Option<Value>> {
        Rc::clone(&self.0).ceil()
    }

    pub(crate) fn trunc(&self) -> Result<Option<Value>> {
        Rc::clone(&self.0).trunc()
    }

    // Call the class's `__iter__`, or return `None` for a class without one.
    pub(crate) fn iterate(&self) -> Result<Option<Generator>> {
        Rc::clone(&self.0).iterate()
    }

    // Call the class's `__await__`, or return `None` for a class without one.
    pub(crate) fn waits(&self) -> Result<Option<Generator>> {
        Rc::clone(&self.0).waits()
    }

    // Call the class's `__aiter__`, or return `None` for a class without one.
    pub(crate) fn aiter(&self) -> Result<Option<Value>> {
        Rc::clone(&self.0).aiter()
    }

    // Call the class's `__anext__`, or return `None` for a class without one.
    pub(crate) fn anext(&self) -> Result<Option<Value>> {
        Rc::clone(&self.0).anext()
    }

    // Report whether the class has a `__getitem__`.
    pub(crate) fn subscriptable(&self) -> bool {
        self.0.subscriptable()
    }

    // Call the class's `__reversed__`, or return `None` for a class without one.
    pub(crate) fn reversed(&self) -> Result<Option<Generator>> {
        Rc::clone(&self.0).reversed()
    }

    // Call the class's `__getitem__` with `index`, or return `None` for a class without one.
    pub(crate) fn item(&self, index: PyInt) -> Result<Option<Value>> {
        Rc::clone(&self.0).item(index)
    }

    // Add the entries of an object with a `keys` method to `dict`, and report
    // whether the class has one.
    pub(crate) fn merge(&self, dict: &PyDict) -> Result<bool> {
        Rc::clone(&self.0).merge(dict)
    }

    // Call the class's `__next__`. A class without one raises `TypeError`.
    pub(crate) fn next_item(&self) -> Result<Value> {
        Rc::clone(&self.0).next_item()?.ok_or_else(|| {
            raise!(
                TypeError,
                "'{}' object is not an iterator",
                self.class().name
            )
        })
    }

    // Call the class's `__next__`, whose `StopIteration` gives `None`, the end
    // of the items.
    pub(crate) fn advance(&self) -> Result<Option<Value>> {
        match self.next_item() {
            Err(error) if error.is(ExceptionKind::StopIteration) => Ok(None),
            item => item.map(Some),
        }
    }

    pub(crate) fn hash(&self) -> result::Result<i64, Refusal> {
        let hash = Rc::clone(&self.0).hash().map_err(Refusal::Raised)?;
        // Allocations are aligned, so the low bits of an address say little.
        let identity = || self.id().addr().rotate_right(4).cast_signed() as i64;
        Ok(hash.map_or_else(identity, |hash| hash::returned(&hash)))
    }

    // If this is the last handle, finalize the object, and unless `__del__`
    // kept it, move the values nested in it to `values`.
    pub(crate) fn take_unique(&self, values: &mut Vec<Value>) {
        self.finalize();
        if Rc::strong_count(&self.0) == 1 {
            self.0.release(values);
        }
    }

    fn finalize(&self) {
        if Rc::strong_count(&self.0) == 1 && self.0.finalizes() {
            Rc::clone(&self.0).finalize();
        }
    }
}

impl Drop for AnyObject {
    fn drop(&mut self) {
        self.finalize();
    }
}

impl Clone for AnyObject {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl fmt::Debug for AnyObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.class().name)
    }
}

impl<T: Instance> From<Object<T>> for AnyObject {
    fn from(object: Object<T>) -> Self {
        // `object` still counts here, so its drop does not finalize.
        let shared: Rc<Body<T>> = Rc::clone(&object.0);
        Self(shared)
    }
}

impl<T: Instance> From<Object<T>> for Value {
    fn from(object: Object<T>) -> Self {
        Self::Object(object.into())
    }
}

/// Read the text that `method`, a `__repr__` or `__str__`, returned.
///
/// # Errors
///
/// Raises `TypeError` for anything but a string.
pub fn text(value: Value, method: &str) -> Result<String> {
    match value {
        Value::Str(text) => Ok(text),
        other => Err(raise!(
            TypeError,
            "{method} returned non-string (type {})",
            other.type_name()
        )),
    }
}

/// Read the hash that a `__hash__` returned.
///
/// # Errors
///
/// Raises `TypeError` for anything but an integer.
pub fn hashed(value: &Value) -> Result<PyInt> {
    match value {
        Value::Int(hash) => Ok(hash.clone()),
        Value::Bool(hash) => Ok(PyInt::from(i64::from(*hash))),
        other => Err(raise!(
            TypeError,
            "__hash__ returned non-integer (type {})",
            other.type_name()
        )),
    }
}

/// The `TypeError` for hashing an object of `class`, which has an `__eq__`
/// but no `__hash__`.
#[must_use]
pub fn unhashable(class: &Description) -> Exception {
    Refusal::Unhashable(class.name).into()
}

/// The `TypeError` for an operator that no method of its operands handles.
///
/// # Errors
///
/// Always returns the `TypeError`, for the caller to propagate.
pub fn unsupported_operands<T>(operator: &str, left: &str, right: &str) -> Result<T> {
    Err(raise!(
        TypeError,
        "unsupported operand type(s) for {operator}: '{left}' and '{right}'"
    ))
}

/// The `TypeError` for an ordering comparison that no method of its operands
/// handles.
///
/// # Errors
///
/// Always returns the `TypeError`, for the caller to propagate.
pub fn unordered<T>(operator: &str, left: &str, right: &str) -> Result<T> {
    Err(raise!(
        TypeError,
        "'{operator}' not supported between instances of '{left}' and '{right}'"
    ))
}

/// The `TypeError` for `len` of an object whose class has no `__len__`.
///
/// # Errors
///
/// Always returns the `TypeError`.
pub fn no_length<T>(class: &str) -> Result<T> {
    Err(raise!(TypeError, "object of type '{class}' has no len()"))
}

/// The `TypeError` for `int()` of an object whose class has neither `__int__`
/// nor `__index__`.
///
/// # Errors
///
/// Always returns the `TypeError`.
pub fn no_int<T>(class: &str) -> Result<T> {
    Err(raise!(TypeError, "int() cannot convert '{class}' object"))
}

/// The `TypeError` for `float()` of an object whose class has neither
/// `__float__` nor `__index__`.
///
/// # Errors
///
/// Always returns the `TypeError`.
pub fn no_float<T>(class: &str) -> Result<T> {
    Err(raise!(TypeError, "float() cannot convert '{class}' object"))
}

/// Read the number that a `__float__` returned, which must be a float.
///
/// # Errors
///
/// Raises `TypeError` for an integer or a boolean.
pub fn float_result(value: PyNumber) -> Result<PyNumber> {
    match value {
        PyNumber::Float(_) => Ok(value),
        other => {
            let name = match other {
                PyNumber::Bool(_) => "bool",
                PyNumber::Int(_) => "int",
                _ => "complex",
            };
            Err(raise!(
                TypeError,
                "__float__ returned non-float (type {name})"
            ))
        }
    }
}

/// The `TypeError` for an index of an object whose class has no `__index__`.
///
/// # Errors
///
/// Always returns the `TypeError`.
pub fn no_index<T>(class: &str) -> Result<T> {
    Err(raise!(
        TypeError,
        "'{class}' object cannot be interpreted as an integer"
    ))
}

/// The `TypeError` for an item access, assignment or deletion on an object
/// whose class does not define the method for it.
///
/// # Errors
///
/// Always returns the `TypeError`, for the caller to propagate.
pub fn no_item<T>(class: &str, operation: &str) -> Result<T> {
    Err(raise!(
        TypeError,
        "'{class}' object does not support {operation}"
    ))
}

/// The `TypeError` for an implicit call of a method whose parameters do not take
/// the arguments of that call.
///
/// # Errors
///
/// Always returns the `TypeError`, for the caller to propagate.
pub fn refused<T>(class: &str, method: &str) -> Result<T> {
    Err(raise!(
        TypeError,
        "{class}.{method}() does not take the arguments of this call"
    ))
}

/// Iterate over the items that `next` gives, as the iterator of a loop over an
/// object. `StopIteration` from `next` ends them, and other errors pass
/// through.
pub fn items(mut next: impl FnMut() -> Result<Value> + 'static) -> Generator {
    Generator::new(
        &"iterator",
        iter::from_fn(move || match next() {
            Err(error) if error.is(ExceptionKind::StopIteration) => None,
            item => Some(item),
        }),
    )
}

/// Start a pass over `value`: an object calls its `__iter__`, and any other
/// value iterates as it does in a container.
///
/// # Errors
///
/// Raises what `__iter__` raises, and `TypeError` for an object without one.
pub fn iterate(value: Value) -> Result<Generator> {
    match value {
        Value::Object(object) => object_items(&object),
        other => Ok(other.iterable()?.iter()),
    }
}

/// Start a pass over an object, the one place that knows how an object
/// iterates: its `__iter__` gives the items, or its `__getitem__` does, or it
/// is not iterable.
///
/// # Errors
///
/// Raises what `__iter__` raises, and `TypeError` for an object without either
/// method.
pub(crate) fn object_items(object: &AnyObject) -> Result<Generator> {
    match object.iterate()? {
        Some(generator) => Ok(generator),
        None if object.subscriptable() => Ok(sequence_items(object.clone())),
        None => Err(raise!(
            TypeError,
            "'{}' object is not iterable",
            object.class().name
        )),
    }
}

// Read the items of a sequence from index 0 until `IndexError` or
// `StopIteration`. No borrow is held while `__getitem__` runs, so reentrant
// calls to `next` work as in `CPython`, and an error other than `IndexError`
// or `StopIteration` leaves the index unchanged.
fn sequence_items(object: AnyObject) -> Generator {
    let state = RefCell::new(Some((object, 0_i64)));
    Generator::lazy(&"iterator", move || {
        let (object, index) = {
            let guard = state.borrow();
            let (object, index) = guard.as_ref()?;
            (object.clone(), *index)
        };
        match object.item(PyInt::from(index)) {
            Err(error)
                if error.is(ExceptionKind::IndexError)
                    || error.is(ExceptionKind::StopIteration) =>
            {
                let finished = state.borrow_mut().take();
                drop(finished);
                None
            }
            Ok(Some(value)) => {
                if let Some((_, current)) = state.borrow_mut().as_mut() {
                    if python::current() >= Python::V3_15 {
                        *current = index + 1;
                    } else {
                        *current += 1;
                    }
                }
                Some(Ok(value))
            }
            Ok(None) => {
                let finished = state.borrow_mut().take();
                drop(finished);
                None
            }
            Err(error) => Some(Err(error)),
        }
    })
}

/// Search the items of `haystack` for `needle`, as `in` does for an object
/// without `__contains__`.
///
/// # Errors
///
/// Raises what iterating `haystack` raises, and what an item's comparison raises.
pub fn contains(haystack: Value, needle: &Value) -> Result<bool> {
    search(iterate(haystack)?, needle)
}

/// Search the items of a pass over an iterable for `needle`, as `in` does for an
/// iterable without `__contains__`. The search stops at the first match.
///
/// # Errors
///
/// Raises what iterating raises, and what an item's comparison raises.
pub fn search(items: impl IntoIterator<Item = Result<Value>>, needle: &Value) -> Result<bool> {
    for item in items {
        if compare::matches(&item?, needle)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Iterate over the items of an iterator object, which `__next__` gives. An
/// error leaves the generator open, as it leaves an iterator object.
///
/// # Panics
///
/// Panics if `iterator` is not an object. An iterator type that ty accepts
/// holds only objects, since no other value has a `__next__`.
#[must_use]
pub fn stepping(iterator: Value) -> Generator {
    match iterator {
        Value::Object(iterator) => Generator::stepping(iterator),
        Value::Generator(generator) => generator,
        _ => unreachable!("an iterator is an object or a generator"),
    }
}

/// Check the value that `__len__` returned, as `CPython` checks it: it must be
/// non-negative and fit a signed 64-bit integer.
///
/// # Errors
///
/// Raises `ValueError` for a negative value, and `OverflowError` for one that
/// does not fit.
pub fn sized(length: PyInt) -> Result<PyInt> {
    if length < PyInt::from(0) {
        return Err(raise!(ValueError, "__len__() should return >= 0"));
    }
    if length.small().is_none() {
        return Err(unindexable());
    }
    Ok(length)
}

// The error for a length that does not fit a signed 64-bit integer.
pub(crate) fn unindexable() -> Exception {
    raise!(
        OverflowError,
        "cannot fit 'int' into an index-sized integer"
    )
}

/// The `TypeError` for a unary operator or `abs` that the operand's class does
/// not define.
///
/// # Errors
///
/// Always returns the `TypeError`, for the caller to propagate.
pub fn bad_operand<T>(operator: &str, operand: &str) -> Result<T> {
    Err(raise!(
        TypeError,
        "bad operand type for {operator}: '{operand}'"
    ))
}

/// An attribute of an object, unset until code assigns it.
///
/// No access keeps the attribute borrowed, so code that a dropped value runs
/// can use the attribute again.
#[derive(Debug)]
pub struct Attribute<T>(RefCell<Option<T>>);

impl<T> Default for Attribute<T> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl<T> Attribute<T> {
    /// Assign the attribute.
    pub fn set(&self, value: T) {
        self.replace(Some(value));
    }

    pub(crate) fn replace(&self, value: Option<T>) {
        // The old value drops after the borrow ends.
        let _old = self.0.replace(value);
    }

    /// Report whether the attribute is set.
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.0.borrow().is_some()
    }

    /// Unset the attribute `name` of an instance of `class`, as `del` does.
    ///
    /// # Errors
    ///
    /// Raises `AttributeError` if the attribute is unset.
    pub fn delete(&self, class: &Description, name: &str) -> Result<()> {
        let old = self.0.take();
        old.map(drop).ok_or_else(|| missing(class, name))
    }
}

impl<T: Clone> Attribute<T> {
    /// Read the attribute `name` of an instance of `class`.
    ///
    /// # Errors
    ///
    /// Raises `AttributeError` if the attribute is unset.
    #[inline]
    pub fn get(&self, class: &Description, name: &str) -> Result<T> {
        self.found().ok_or_else(|| missing(class, name))
    }

    /// Read the attribute, or return `None` if it is unset.
    #[inline]
    #[must_use]
    pub fn found(&self) -> Option<T> {
        self.0.borrow().clone()
    }
}

impl<T: Clone + 'static> Attribute<T> {
    /// Read an attribute that the class also has, whose value the instance's
    /// own value hides.
    #[inline]
    #[must_use]
    pub fn or_class(&self, class: &'static LocalKey<Global<T>>) -> T {
        self.found().unwrap_or_else(|| Global::get(class))
    }
}

/// Read a value that a check found not to be `None`. A call after the check
/// can have replaced it.
///
/// # Errors
/// Raises a type error if the value is `None`.
#[inline]
pub fn present<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(|| raise!(TypeError, "expected a value other than None, got NoneType"))
}

/// Read a value that a check found to be `None`. A call after the check can
/// have replaced it.
///
/// # Errors
/// Raises a type error if the value is not `None`.
pub fn absent<T: Into<Value>>(value: Option<T>) -> Result<()> {
    value.map_or(Ok(()), |value| value.into().unit())
}

impl<T: Into<Value>> Attribute<T> {
    /// Unset the attribute and move its value to `values`.
    pub fn release(&self, values: &mut Vec<Value>) {
        let old = self.0.take();
        if let Some(old) = old {
            value::take_containers([&mut old.into()], values);
        }
    }
}

#[cold]
fn missing(class: &Description, name: &str) -> Exception {
    raise!(
        AttributeError,
        "'{}' object has no attribute '{name}'",
        class.name
    )
}

#[cfg(test)]
mod tests;
