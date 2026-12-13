//! Assign stable slots and emit declarations for Python function locals.

use std::fmt::Write as _;

use anyhow::{Result, bail};
use ruff_python_ast::ExprName;
use ruff_text_size::Ranged;

use super::{Emitter, stmt};
use crate::rust_type::RustType;

pub(super) struct Local {
    slot: usize,
    ty: RustType,
    mutable: bool,
}

impl Local {
    pub(super) fn declaration(&self) -> String {
        let qualifier = if self.mutable { "mut " } else { "" };
        format!("{qualifier}v{}: {}", self.slot, self.ty.as_rust())
    }
}

impl Emitter<'_> {
    // A later assignment can require a tagged slot even on earlier paths.
    // Resolve this per scope before keeping its output. Each retry widens at
    // least one new local, and no Python code runs during emission.
    pub(super) fn scope(&mut self, emit: impl Fn(&mut Self) -> Result<()>) -> Result<()> {
        let start = self.output.len();
        self.widened.clear();
        loop {
            let previous = self.widened.len();
            emit(self)?;
            if self.widened.len() == previous {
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
            },
        );
        self.bound.insert(name.to_owned());
    }

    pub(super) fn read_local(&self, name: &ExprName) -> Result<(String, RustType)> {
        let key = name.id.as_str();
        if !self.bound.contains(key) {
            bail!(
                "{}: possibly unbound local or unsupported global {key}",
                self.location(name.start())
            );
        }
        let local = &self.locals[key];
        let id = format!("v{}", local.slot);
        Ok((id, local.ty))
    }

    pub(super) fn assign(&mut self, name: &ExprName, value: &str, ty: RustType) -> Result<()> {
        let key = name.id.as_str();
        let slot = self.locals.len();
        let reassigned = self.locals.contains_key(key);
        let local = self.locals.entry(key.to_string()).or_insert(Local {
            slot,
            ty: if self.widened.contains(key) {
                RustType::Number
            } else {
                ty
            },
            mutable: false,
        });
        let value =
            if local.ty == RustType::Number && ty != RustType::String && ty != RustType::Number {
                format!("PyNumber::from({value})")
            } else if local.ty != ty && local.ty != RustType::String && ty != RustType::String {
                self.widened.insert(key.to_owned());
                local.ty = RustType::Number;
                value.to_owned()
            } else if local.ty != ty {
                bail!(
                    "{}: changing type of {key} is unsupported",
                    self.location(name.start())
                );
            } else {
                value.to_owned()
            };
        local.mutable |= self.loop_depth > 0 || reassigned;
        let slot = local.slot;
        self.bound.insert(key.to_string());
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
    }
}
