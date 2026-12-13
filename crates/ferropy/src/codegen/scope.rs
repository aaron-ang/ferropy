//! Assign stable slots and emit declarations for Python function locals.

use std::fmt::Write as _;

use anyhow::Result;
use ruff_python_ast::ExprName;
use ruff_text_size::{Ranged, TextRange};

use super::{Emitter, Unsupported, expr, stmt};
use crate::analysis;
use crate::rust_type::RustType;

// How code reads a module-level name kept as state, which decides the
// exception Python raises while the name is unbound.
#[derive(Clone, Copy)]
pub(super) enum Access {
    // A name in its own module's code.
    Name,
    // `module.name`.
    Attribute,
    // `from module import name`.
    Import,
}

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

impl Emitter<'_, '_> {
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
        if analysis::implicit(&self.model, name) {
            return self.module_attribute(name);
        }
        let function = self.returns.is_some();
        if function && !self.bound.contains(key) && self.module_level(name) {
            let narrowed = self.ty(name)?;
            return Ok(self.read_global(self.module, key, narrowed, Access::Name));
        }
        if !self.bound.contains(key) {
            return Err(Unsupported::error(
                name,
                "possibly-unbound",
                format!("reading `{key}` before every path assigns it"),
                false,
            ));
        }
        let narrowed = self.ty(name)?;
        // A rejected statement assigned this name, so the program is already
        // rejected. Go on with ty's type to report the statement's other
        // rejections, which never produce output.
        if self.poisoned.contains(key) {
            return Ok(("unreachable!()".to_owned(), narrowed));
        }
        if !function && self.is_global(key) {
            return Ok(self.read_global(self.module, key, narrowed, Access::Name));
        }
        let storage = self.locals[key].ty;
        let storage = if holds(storage, narrowed) {
            storage
        } else {
            self.widen(key, name.range(), narrowed)?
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

    // Report whether every binding that can supply a name read in a function
    // is at the module level.
    fn module_level(&self, name: &ExprName) -> bool {
        let db: &dyn ty_python_core::Db = self.model.db();
        self.model
            .reaching_definitions(name)
            .is_some_and(|reaching| {
                let definitions = reaching.definitions();
                !definitions.is_empty()
                    && definitions
                        .iter()
                        .all(|definition| definition.file_scope(db).is_global())
            })
    }

    // Read a module attribute that Python sets before the module's code runs.
    // Only `__name__` has a value that does not depend on how Python runs.
    fn module_attribute(&self, name: &ExprName) -> Result<(String, RustType)> {
        if name.id.as_str() != "__name__" {
            return Err(Unsupported::error(
                name,
                "unsupported-operation",
                format!("reading `{}`", name.id),
                false,
            ));
        }
        let module = &self.program.modules[self.module].name;
        Ok((format!("String::from({module:?})"), RustType::String))
    }

    // Report whether a module-level name of this module is kept as module
    // state. A module that others import keeps all its names, since
    // importers can read any of them. The entry module keeps only the names
    // its functions read, which they declare before its code is emitted.
    fn is_global(&self, name: &str) -> bool {
        self.module != 0
            || self
                .shared
                .globals
                .contains_key(&(self.module, name.to_owned()))
    }

    // Return the path and storage of a module-level name kept as state,
    // creating it with storage for `ty` on first use.
    fn global(&mut self, module: usize, name: &str, ty: RustType) -> (String, RustType) {
        let shared = &mut *self.shared;
        let (slot, storage) = *shared
            .globals
            .entry((module, name.to_owned()))
            .or_insert_with(|| {
                let slots = shared.slots.entry(module).or_default();
                *slots += 1;
                (*slots - 1, ty)
            });
        let path = if module == self.module {
            format!("G{slot}")
        } else {
            format!("crate::m{module}::G{slot}")
        };
        (path, storage)
    }

    // Widen a global's storage so it also holds `ty`, and return the storage.
    // Other modules may have read it already, so the program emits again.
    fn widen_global(&mut self, module: usize, name: &str, ty: RustType) -> RustType {
        let entry = self
            .shared
            .globals
            .get_mut(&(module, name.to_owned()))
            .expect("global exists");
        let joined = entry.1.join(ty);
        if joined != entry.1 {
            entry.1 = joined;
            self.shared.retry = true;
        }
        joined
    }

    // Read a module-level name kept as state at the type ty narrows it to.
    // Only the module's own top-level code assigns it, so no call between
    // ty's narrowing test and this read can rebind it.
    pub(super) fn read_global(
        &mut self,
        module: usize,
        name: &str,
        narrowed: RustType,
        access: Access,
    ) -> (String, RustType) {
        let (path, storage) = self.global(module, name, narrowed);
        let storage = if holds(storage, narrowed) {
            storage
        } else {
            self.widen_global(module, name, narrowed)
        };
        let owner = &self.program.modules[module].name;
        let load = match access {
            Access::Name => format!("rt::Global::name(&{path}, {name:?})?"),
            Access::Attribute => format!("rt::Global::attribute(&{path}, {owner:?}, {name:?})?"),
            Access::Import => format!("rt::Global::import(&{path}, {owner:?}, {name:?})?"),
        };
        match storage {
            RustType::Optional(_) if narrowed == RustType::None => {
                (expr::discard(&load, "()"), RustType::None)
            }
            RustType::Optional(inner) if !matches!(narrowed, RustType::Optional(_)) => {
                (format!("{load}.unwrap()"), *inner)
            }
            RustType::Value if narrowed != RustType::Value => expr::unbox(&load, narrowed),
            _ => (load, storage),
        }
    }

    // Widen a local's storage so it also holds `ty`, and return the storage.
    fn widen(&mut self, key: &str, node: TextRange, ty: RustType) -> Result<RustType> {
        let local = &self.locals[key];
        let joined = local.ty.join(ty);
        if joined == local.ty {
            return Ok(joined);
        }
        if local.parameter {
            return Err(Unsupported::error(
                &node,
                "unsupported-operation",
                format!("changing the type of parameter `{key}`"),
                false,
            ));
        }
        self.locals.get_mut(key).expect("local exists").ty = joined;
        self.widened.insert(key.to_owned(), joined);
        self.retry = true;
        Ok(joined)
    }

    pub(super) fn assign(&mut self, name: &ExprName, value: &str, ty: RustType) -> Result<()> {
        self.bind(name.id.as_str(), name.range(), value, ty)
    }

    // Assign a name at the top level or in a function.
    pub(super) fn bind(
        &mut self,
        key: &str,
        node: TextRange,
        value: &str,
        ty: RustType,
    ) -> Result<()> {
        if self.returns.is_none() && self.is_global(key) {
            let (path, _) = self.global(self.module, key, ty);
            let storage = self.widen_global(self.module, key, ty);
            let value = expr::convert((value.to_owned(), ty), storage)
                .expect("storage holds every assigned type");
            self.bound.insert(key.to_owned());
            self.poisoned.remove(key);
            self.line(&format!(
                "rt::Global::store(&{path}, {});",
                stmt::ungroup(&value)
            ));
            return Ok(());
        }
        let slot = self.locals.len();
        let reassigned = self.locals.contains_key(key);
        let initial = self.widened.get(key).copied().unwrap_or(ty);
        self.locals.entry(key.to_owned()).or_insert(Local {
            slot,
            ty: initial,
            mutable: false,
            parameter: false,
        });
        let storage = self.widen(key, node, ty)?;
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
