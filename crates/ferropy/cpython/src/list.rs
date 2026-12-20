//! Operations on values that ty types as `list`. An exact `list` takes the
//! C API's list functions; any other object, such as a subclass that
//! overrides a method, takes the operation's generic path.

use std::mem;

use pyo3::{
    Bound, PyAny, PyResult, Python, intern,
    types::{PyAnyMethods as _, PyList, PyListMethods as _},
};

use crate::{Float, Int, globals};

/// `xs.append`, loaded before its argument is evaluated, as `CPython`
/// loads a method before it evaluates the call's arguments.
pub enum Append<'py> {
    /// An exact `list`, whose `append` is `list.append`.
    List(Bound<'py, PyList>),
    /// The attribute of any other object.
    Attribute(Bound<'py, PyAny>),
}

impl<'py> Append<'py> {
    /// `xs.append` without the call.
    ///
    /// # Errors
    ///
    /// Returns the error that loading the attribute of an object other than
    /// an exact `list` raises.
    #[inline]
    pub fn load(xs: Bound<'py, PyAny>) -> PyResult<Self> {
        match xs.cast_into_exact::<PyList>() {
            Ok(list) => Ok(Self::List(list)),
            Err(other) => {
                let xs = other.into_inner();
                let py = xs.py();
                xs.getattr(intern!(py, "append")).map(Self::Attribute)
            }
        }
    }

    /// The call of the loaded method with `item`.
    ///
    /// # Errors
    ///
    /// Returns the error that the call raises.
    #[inline]
    pub fn call(&self, item: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        match self {
            Self::List(list) => {
                list.append(item)?;
                Ok(list.py().None().into_bound(list.py()))
            }
            Self::Attribute(method) => method.call1((item,)),
        }
    }
}

/// `xs[index]` for an `index` that ty types as `int`.
///
/// # Errors
///
/// Returns the error that `CPython`'s subscript raises, such as
/// `IndexError` for an index out of range.
#[inline]
pub fn get_item<'py>(xs: &Bound<'py, PyAny>, index: &Int<'py>) -> PyResult<Bound<'py, PyAny>> {
    if let Ok(list) = xs.cast_exact::<PyList>()
        && let Some(index) = position(list.len(), index)
    {
        return list.get_item(index);
    }
    xs.get_item(index.to_object(xs.py()))
}

// The position that `index` names in a list of `len` items, counting a
// negative index from the end, or `None` if it names none or is not a
// native or exact one-digit `int`. Out of range, the generic path raises
// `CPython`'s error.
#[inline]
fn position(len: usize, index: &Int<'_>) -> Option<usize> {
    let index = index.fast()?;
    let index = if index < 0 {
        isize::try_from(index)
            .ok()
            .and_then(|index| len.checked_add_signed(index))
    } else {
        usize::try_from(index).ok()
    };
    index.filter(|&index| index < len)
}

/// `len(xs)`, where `len` is the value code loads for the name `len`.
///
/// # Errors
///
/// Returns the error that calling a `len` other than the builtin raises.
#[inline]
pub fn len<'py>(len: &Bound<'py, PyAny>, xs: Bound<'py, PyAny>) -> PyResult<Int<'py>> {
    if let Ok(list) = xs.cast_exact::<PyList>()
        && globals::is_len(len)
        && let Ok(len) = i64::try_from(list.len())
    {
        return Ok(Int::from(len));
    }
    len.call1((xs,)).map(Int::from)
}

/// Whether `len` is the builtin `len`, which never gives Python code the
/// list it measures.
#[inline]
#[must_use]
pub fn is_len(len: &Bound<'_, PyAny>) -> bool {
    globals::is_len(len)
}

/// The object of the item at `slot` of `list`, of which `copy` is a native
/// copy, boxed in place so that the list and `copy` both hold it from then
/// on. Since code read `copy`, nothing may have replaced the item or given
/// the list to Python code, which could move it. A `copy` that is already
/// an object stays the object, and one with no list or slot gets its own.
pub fn share_item<'py, T: Item<'py>>(
    py: Python<'py>,
    list: Option<&mut Numbers<'py, T>>,
    copy: &mut T,
    slot: usize,
) -> Bound<'py, PyAny> {
    if !copy.is_native() {
        return copy.clone().into_object(py);
    }
    let object = list
        .and_then(|list| list.share_slot(slot, py))
        .unwrap_or_else(|| copy.clone().into_object(py));
    *copy = T::from(object.clone());
    object
}

/// `operand` as an object that the variable that holds `held` shares from
/// then on: the object that `held` already is, or else `operand` boxed as
/// [`share_item`] boxes it.
#[cold]
#[inline(never)]
pub fn share_held<'py, T: Item<'py>>(
    py: Python<'py>,
    held: Option<T>,
    mut operand: T,
    list: Option<&mut Numbers<'py, T>>,
    slot: usize,
) -> T {
    if let Some(held) = held
        && !held.is_native()
    {
        return held;
    }
    share_item(py, list, &mut operand, slot);
    operand
}

/// An item of a [`Numbers`] list: a number held natively, or any object.
pub trait Item<'py>: Clone + From<Bound<'py, PyAny>> {
    /// Whether the item is native, with no object of its own yet.
    fn is_native(&self) -> bool;

    /// The item as an object that every later use shares, boxed in place.
    fn share(&mut self, py: Python<'py>) -> Bound<'py, PyAny>;

    /// The item as an object, boxing a native value.
    fn into_object(self, py: Python<'py>) -> Bound<'py, PyAny>;
}

impl<'py> Item<'py> for Int<'py> {
    #[inline]
    fn is_native(&self) -> bool {
        Int::is_native(self)
    }

    #[inline]
    fn share(&mut self, py: Python<'py>) -> Bound<'py, PyAny> {
        Int::share(self, py)
    }

    #[inline]
    fn into_object(self, py: Python<'py>) -> Bound<'py, PyAny> {
        Int::into_object(self, py)
    }
}

impl<'py> Item<'py> for Float<'py> {
    #[inline]
    fn is_native(&self) -> bool {
        Float::is_native(self)
    }

    #[inline]
    fn share(&mut self, py: Python<'py>) -> Bound<'py, PyAny> {
        Float::share(self, py)
    }

    #[inline]
    fn into_object(self, py: Python<'py>) -> Bound<'py, PyAny> {
        Float::into_object(self, py)
    }
}

/// A list that a list display builds into a local variable of a native
/// function. Its items stay native while only the variable's own list
/// operations use it. The first other use, which needs the list as an
/// object, replaces them for good with an exact `list` of the same items,
/// where each item that code already shares stays the same object.
pub struct Numbers<'py, T>(Items<'py, T>);

enum Items<'py, T> {
    Native(Vec<T>),
    Object(Bound<'py, PyList>),
}

impl<'py, T: Item<'py>> Numbers<'py, T> {
    /// The list of `items`, as a display builds it.
    #[inline]
    #[must_use]
    pub fn new(items: Vec<T>) -> Self {
        Self(Items::Native(items))
    }

    /// The list that a display of constants builds from the tuple
    /// `constant`, which `CPython` folds the display into, so each item is
    /// the tuple's object.
    ///
    /// # Errors
    ///
    /// Returns the error that iterating `constant` raises.
    #[inline]
    pub fn copy(constant: &Bound<'py, PyAny>) -> PyResult<Self> {
        constant
            .try_iter()?
            .map(|item| item.map(T::from))
            .collect::<PyResult<_>>()
            .map(Self::new)
    }

    /// The list as an object, which from then on holds its items.
    #[inline]
    pub fn share(&mut self, py: Python<'py>) -> Bound<'py, PyAny> {
        self.object(py).clone().into_any()
    }

    /// The list as an object.
    #[inline]
    #[must_use]
    pub fn into_object(mut self, py: Python<'py>) -> Bound<'py, PyAny> {
        self.share(py)
    }

    #[inline]
    fn object(&mut self, py: Python<'py>) -> &Bound<'py, PyList> {
        if let Items::Native(items) = &mut self.0 {
            let items = mem::take(items).into_iter();
            let Ok(list) = PyList::new(py, items.map(|item| item.into_object(py))) else {
                unreachable!("an object converts to itself")
            };
            self.0 = Items::Object(list);
        }
        match &self.0 {
            Items::Object(list) => list,
            Items::Native(_) => unreachable!("the list was just made an object"),
        }
    }

    /// The list's truth, as `bool(xs)`.
    ///
    /// # Errors
    ///
    /// Never: a `list`'s truth is whether it has items.
    #[inline]
    pub fn truthy(&self) -> PyResult<bool> {
        Ok(match &self.0 {
            Items::Native(items) => !items.is_empty(),
            Items::Object(list) => !list.is_empty(),
        })
    }

    /// `len(xs)`, where `len` is the value code loads for the name `len`.
    ///
    /// # Errors
    ///
    /// Returns the error that calling a `len` other than the builtin raises.
    #[inline]
    pub fn len(&mut self, len: &Bound<'py, PyAny>) -> PyResult<Int<'py>> {
        if globals::is_len(len) {
            let count = match &self.0 {
                Items::Native(items) => items.len(),
                Items::Object(list) => list.len(),
            };
            if let Ok(count) = i64::try_from(count) {
                return Ok(Int::from(count));
            }
        }
        let xs = self.share(len.py());
        len.call1((xs,)).map(Int::from)
    }

    /// `xs.append(item)`, which gives `None`.
    ///
    /// # Errors
    ///
    /// Returns the error that appending to the object raises.
    #[inline]
    pub fn append(&mut self, py: Python<'py>, item: T) -> PyResult<Bound<'py, PyAny>> {
        match &mut self.0 {
            Items::Native(items) => items.push(item),
            Items::Object(list) => list.append(item.into_object(py))?,
        }
        Ok(py.None().into_bound(py))
    }

    /// `xs[index]`, as a copy of the item that native code may change
    /// without changing the list's item.
    ///
    /// # Errors
    ///
    /// Returns the error that `CPython`'s subscript raises, such as
    /// `IndexError` for an index out of range.
    #[inline]
    pub fn get(&mut self, py: Python<'py>, index: &Int<'py>) -> PyResult<T> {
        if let Items::Native(items) = &self.0
            && let Some(index) = position(items.len(), index)
        {
            return Ok(items[index].clone());
        }
        self.get_generic(py, index).map(T::from)
    }

    /// `xs[index]` as [`Numbers::get`] gives it, and the slot that a
    /// native copy comes from, for [`share_item`].
    ///
    /// # Errors
    ///
    /// Returns the error that `CPython`'s subscript raises.
    #[inline]
    pub fn get_slot(&mut self, py: Python<'py>, index: &Int<'py>) -> PyResult<(T, usize)> {
        if let Items::Native(items) = &self.0
            && let Some(index) = position(items.len(), index)
        {
            return Ok((items[index].clone(), index));
        }
        // An object needs no slot.
        self.get_generic(py, index)
            .map(|item| (T::from(item), usize::MAX))
    }

    /// Before `xs[index]` is replaced, shares `copy`, a native copy of the
    /// item at `slot`, with the list if `index` may be that slot, so that
    /// `copy` keeps the object the list held.
    #[inline]
    pub fn guard(&mut self, py: Python<'py>, index: &Int<'py>, copy: &mut T, slot: usize) {
        if !copy.is_native() || slot == usize::MAX {
            return;
        }
        let len = match &self.0 {
            Items::Native(items) => items.len(),
            Items::Object(list) => list.len(),
        };
        if position(len, index).is_none_or(|index| index == slot) {
            share_item(py, Some(self), copy, slot);
        }
    }

    // The object of the item at `slot`, boxed in place.
    fn share_slot(&mut self, slot: usize, py: Python<'py>) -> Option<Bound<'py, PyAny>> {
        match &mut self.0 {
            Items::Native(items) => items.get_mut(slot).map(|item| item.share(py)),
            Items::Object(list) => list.get_item(slot).ok(),
        }
    }

    /// `xs[index]`, as the object that the list's item is from then on.
    ///
    /// # Errors
    ///
    /// Returns the error that `CPython`'s subscript raises.
    #[inline]
    pub fn get_shared(&mut self, py: Python<'py>, index: &Int<'py>) -> PyResult<Bound<'py, PyAny>> {
        if let Items::Native(items) = &mut self.0
            && let Some(index) = position(items.len(), index)
        {
            return Ok(items[index].share(py));
        }
        self.get_generic(py, index)
    }

    // Any subscript that the native items cannot answer runs on the list
    // object, so its errors are `CPython`'s own.
    #[cold]
    #[inline(never)]
    fn get_generic(&mut self, py: Python<'py>, index: &Int<'py>) -> PyResult<Bound<'py, PyAny>> {
        get_item(self.object(py).as_any(), index)
    }

    /// `xs[index] = item`.
    ///
    /// # Errors
    ///
    /// Returns the error that `CPython`'s subscript store raises, such as
    /// `IndexError` for an index out of range.
    #[inline]
    pub fn set(&mut self, py: Python<'py>, index: &Int<'py>, item: T) -> PyResult<()> {
        if let Items::Native(items) = &mut self.0
            && let Some(index) = position(items.len(), index)
        {
            items[index] = item;
            return Ok(());
        }
        self.set_generic(py, index, item)
    }

    #[cold]
    #[inline(never)]
    fn set_generic(&mut self, py: Python<'py>, index: &Int<'py>, item: T) -> PyResult<()> {
        let list = self.object(py);
        list.as_any()
            .set_item(index.to_object(py), item.into_object(py))
    }

    /// The item at `*position`, which then moves past it, or `None` past
    /// the last item, as `list`'s iterator steps. The body of a loop may
    /// change the list, so each step reads its length again. A `shared`
    /// item is the object that the list's item is from then on.
    #[inline]
    pub fn next(&mut self, py: Python<'py>, position: &mut usize, shared: bool) -> Option<T> {
        if !shared && let Items::Native(items) = &self.0 {
            let item = items.get(*position)?.clone();
            *position += 1;
            return Some(item);
        }
        self.next_object(py, position, shared)
    }

    // A step that boxes the item or reads it from the list object, kept out
    // of line so that a loop over native copies inlines its step.
    #[inline(never)]
    fn next_object(&mut self, py: Python<'py>, position: &mut usize, shared: bool) -> Option<T> {
        let item = match &mut self.0 {
            Items::Native(items) => {
                let item = items.get_mut(*position)?;
                if shared {
                    T::from(item.share(py))
                } else {
                    item.clone()
                }
            }
            Items::Object(list) => {
                if *position >= list.len() {
                    return None;
                }
                T::from(list.get_item(*position).ok()?)
            }
        };
        *position += 1;
        Some(item)
    }
}
