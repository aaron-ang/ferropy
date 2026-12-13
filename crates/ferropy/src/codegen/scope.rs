//! Assign stable slots and emit declarations for Python function locals.

use std::fmt::Write as _;

use anyhow::Result;
use ruff_python_ast::ExprName;

use super::{Emitter, Unsupported, expr, stmt};
use crate::rust_type::RustType;

pub(super) struct Local {
    slot: usize,
    ty: RustType,
    mutable: bool,
    parameter: bool,
}

impl Local {
    pub(super) fn declaration(&self) -> String {
        let qualifier = if self.mutable { "mut " } else { "" };
        format!("{qualifier}v{}: {}", self.slot, self.ty)
    }
}

// Report whether storage can be read at a narrowed type. Stores decide the
// kind of a stored number exactly, while ty widens a `float` result to
// `int | float`, so any numeric read fits numeric storage.
fn holds(storage: RustType, narrowed: RustType) -> bool {
    match (storage, narrowed) {
        _ if storage.join(narrowed) == storage => true,
        _ if storage.is_numeric() && narrowed.is_numeric() => true,
        (RustType::Optional(inner), RustType::Optional(narrowed)) => holds(*inner, *narrowed),
        (RustType::Optional(inner), narrowed) => holds(*inner, narrowed),
        _ => false,
    }
}

impl Emitter<'_> {
    // A local's storage joins every type stored in it and every type it is
    // read at. Widening it changes code already emitted, so the scope emits
    // again. Each retry widens at least one local up a finite lattice, and
    // no Python code runs during emission.
    pub(super) fn scope(&mut self, emit: impl Fn(&mut Self) -> Result<()>) -> Result<()> {
        let start = self.output.len();
        let rejected = self.rejected.len();
        self.widened.clear();
        loop {
            self.retry = false;
            // Each pass checks the whole scope again.
            self.rejected.truncate(rejected);
            self.poisoned.clear();
            emit(self)?;
            if !self.retry {
                return Ok(());
            }
            self.output.truncate(start);
        }
    }

    pub(super) fn bind_parameter(&mut self, name: &str, ty: RustType) {
        let slot = self.locals.len();
        self.locals.insert(
            name.to_owned(),
            Local {
                slot,
                ty,
                mutable: false,
                parameter: true,
            },
        );
        self.bound.insert(name.to_owned());
    }

    // Return a bound local's storage, ignoring narrowing. A runtime test
    // reads the stored value directly.
    pub(super) fn stored(&self, name: &ExprName) -> Option<(String, RustType)> {
        let key = name.id.as_str();
        let local = self
            .locals
            .get(key)
            .filter(|_| self.bound.contains(key) && !self.poisoned.contains(key))?;
        Some((format!("v{}", local.slot), local.ty))
    }

    // Read a local at the type ty narrows it to. A borrowed read returns the
    // local itself when no conversion is needed, so the caller must not move it.
    pub(super) fn read(&mut self, name: &ExprName, owned: bool) -> Result<(String, RustType)> {
        let key = name.id.as_str();
        if !self.bound.contains(key) {
            return Err(self.unbound(name));
        }
        let narrowed = self.ty(name)?;
        // A rejected statement assigned this name, so the program is already
        // rejected. Go on with ty's type to report the statement's other
        // rejections, which never produce output.
        if self.poisoned.contains(key) {
            return Ok(("unreachable!()".to_owned(), narrowed));
        }
        let storage = self.locals[key].ty;
        let storage = if holds(storage, narrowed) {
            storage
        } else {
            self.widen(name, narrowed)?
        };
        let id = format!("v{}", self.locals[key].slot);
        let place = if owned && !storage.is_copy() {
            format!("{id}.clone()")
        } else {
            id.clone()
        };
        Ok(match storage {
            // ty proves a narrowed local holds a value, because calls cannot
            // rebind a function's locals.
            RustType::Optional(_) if narrowed == RustType::None => ("()".into(), RustType::None),
            RustType::Optional(inner) if !matches!(narrowed, RustType::Optional(_)) => {
                let value = if inner.is_copy() {
                    format!("{id}.unwrap()")
                } else {
                    format!("{id}.clone().unwrap()")
                };
                (value, *inner)
            }
            RustType::Value if narrowed != RustType::Value => {
                expr::unbox(&format!("{id}.clone()"), narrowed)
            }
            // A tagged number stays tagged when ty narrows it.
            _ => (place, storage),
        })
    }

    // Explain a read of a name that is not bound here. Module-level names are
    // not visible inside functions, and every path to a local's read must
    // assign it.
    fn unbound(&self, name: &ExprName) -> anyhow::Error {
        let key = name.id.as_str();
        let db: &dyn ty_python_core::Db = self.model.db();
        let global = self.returns.is_some()
            && self
                .model
                .reaching_definitions(name)
                .is_some_and(|reaching| {
                    let definitions = reaching.definitions();
                    !definitions.is_empty()
                        && definitions
                            .iter()
                            .all(|definition| definition.file_scope(db).is_global())
                });
        if global {
            Unsupported::error(
                name,
                "unsupported-global",
                format!(
                    "reading the module-level variable `{key}` inside a function \
                     is not supported yet"
                ),
            )
        } else {
            Unsupported::error(
                name,
                "possibly-unbound",
                format!("`{key}` is not assigned on every path before this read"),
            )
        }
    }

    // Widen a local's storage so it also holds `ty`, and return the storage.
    fn widen(&mut self, name: &ExprName, ty: RustType) -> Result<RustType> {
        let key = name.id.as_str();
        let local = &self.locals[key];
        let joined = local.ty.join(ty);
        if joined == local.ty {
            return Ok(joined);
        }
        if local.parameter {
            return Err(Unsupported::error(
                name,
                "unsupported-operation",
                format!("changing the type of parameter `{key}` is not supported"),
            ));
        }
        self.locals.get_mut(key).expect("local exists").ty = joined;
        self.widened.insert(key.to_owned(), joined);
        self.retry = true;
        Ok(joined)
    }

    pub(super) fn assign(&mut self, name: &ExprName, value: &str, ty: RustType) -> Result<()> {
        let key = name.id.as_str();
        let slot = self.locals.len();
        let reassigned = self.locals.contains_key(key);
        let initial = self.widened.get(key).copied().unwrap_or(ty);
        self.locals.entry(key.to_owned()).or_insert(Local {
            slot,
            ty: initial,
            mutable: false,
            parameter: false,
        });
        let storage = self.widen(name, ty)?;
        let value = expr::convert((value.to_owned(), ty), storage)
            .expect("storage holds every assigned type");
        let local = self.locals.get_mut(key).expect("local exists");
        local.mutable |= self.loop_depth > 0 || reassigned;
        let slot = local.slot;
        self.bound.insert(key.to_owned());
        self.poisoned.remove(key);
        self.line(&format!("v{slot} = {};", stmt::ungroup(&value)));
        Ok(())
    }
    // Python locals belong to the whole function, even when first assigned in a branch.
    pub(super) fn finish_scope(&mut self, start: usize, header: &str, parameters: usize) {
        let body = self.output.split_off(start);
        self.line(header);
        let mut locals = self.locals.values().collect::<Vec<_>>();
        locals.sort_by_key(|local| local.slot);
        for local in locals.into_iter().skip(parameters) {
            writeln!(self.output, "    let {};", local.declaration())
                .expect("writing to a String cannot fail");
        }
        self.output.push_str(&body);
        self.line("}");
        self.locals.clear();
        self.bound.clear();
        self.poisoned.clear();
    }
}
