//! The attributes that only `setattr` gives an object.

use super::{Attribute, Description, missing};
use crate::{Exception, PyDict, Result, Value, raise};

/// The attributes of an object that its class does not declare, by name.
#[derive(Debug, Default)]
pub struct Extra(Attribute<PyDict>);

impl Extra {
    /// Set the attribute `name` of an instance of `class`.
    ///
    /// # Errors
    ///
    /// Raises `NotImplementedError` if Python gives the name a meaning.
    pub fn set(&self, class: &Description, name: &str, value: Value) -> Result<()> {
        class.check_name(name)?;
        let values = self.0.found().unwrap_or_else(|| {
            let values = PyDict::new();
            self.0.set(values.clone());
            values
        });
        values.set(name.to_owned().into(), value)
    }

    /// Read the attribute `name` of an instance of `class`.
    ///
    /// # Errors
    ///
    /// Raises `AttributeError` if the attribute is unset, and
    /// `NotImplementedError` if Python gives the name a meaning.
    pub fn get(&self, class: &Description, name: &str) -> Result<Value> {
        if self.has(class, name)?
            && let Some(values) = self.0.found()
        {
            return values.get(name.to_owned().into());
        }
        Err(missing(class, name))
    }

    /// Report whether the attribute `name` of an instance of `class` is set.
    ///
    /// # Errors
    ///
    /// Raises `NotImplementedError` if Python gives the name a meaning.
    pub fn has(&self, class: &Description, name: &str) -> Result<bool> {
        class.check_name(name)?;
        let values = self.0.found();
        values.map_or(Ok(false), |values| values.contains(&name.to_owned().into()))
    }

    /// Unset the attribute `name` of an instance of `class`.
    ///
    /// # Errors
    ///
    /// Raises `AttributeError` if the attribute is unset, and
    /// `NotImplementedError` if Python gives the name a meaning.
    pub fn delete(&self, class: &Description, name: &str) -> Result<()> {
        if self.has(class, name)?
            && let Some(values) = self.0.found()
        {
            return values.delete(name.to_owned().into());
        }
        Err(missing(class, name))
    }

    /// Unset the attributes and move their values to `values`.
    pub fn release(&self, values: &mut Vec<Value>) {
        self.0.release(values);
    }
}

impl Value {
    /// The error for changing the attribute `name` of a value of a built-in
    /// type, which has no attributes that code can set.
    #[cold]
    #[must_use]
    pub fn fixed(&self, name: &str) -> Exception {
        let class = self.type_name();
        if special(name) {
            raise!(
                NotImplementedError,
                "the computed attribute name '{name}' of a '{class}' object is not supported"
            )
        } else {
            raise!(
                AttributeError,
                "'{class}' object cannot change its attribute '{name}'"
            )
        }
    }
}

impl Description {
    /// The error for using the attribute `name` that an instance lacks or
    /// cannot change.
    #[cold]
    #[must_use]
    pub fn missing(&self, name: &str) -> Exception {
        self.check_name(name)
            .err()
            .unwrap_or_else(|| missing(self, name))
    }

    /// Report that an instance lacks the attribute `name`.
    ///
    /// # Errors
    ///
    /// Raises `NotImplementedError` if Python gives the name a meaning.
    pub fn lacks(&self, name: &str) -> Result<bool> {
        self.check_name(name).map(|()| true)
    }

    /// The error for a computed `name` that code cannot use in this way.
    #[cold]
    #[must_use]
    pub fn unsupported(&self, name: &str) -> Exception {
        raise!(
            NotImplementedError,
            "the computed attribute name '{name}' of a '{}' object is not supported",
            self.name
        )
    }

    // `object` defines some of the names that start and end with two
    // underscores, and Python gives others a meaning.
    fn check_name(&self, name: &str) -> Result<()> {
        if special(name) {
            Err(self.unsupported(name))
        } else {
            Ok(())
        }
    }
}

fn special(name: &str) -> bool {
    name.len() > 4 && name.starts_with("__") && name.ends_with("__")
}
