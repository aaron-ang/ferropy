//! Assign stable slots and emit declarations for Python function locals.

use std::fmt::Write as _;

use anyhow::{Result, bail};
use ruff_python_ast::ExprName;
use ruff_text_size::Ranged;

use super::Emitter;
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
        let code = if local.ty == RustType::String {
            format!("{id}.clone()")
        } else {
            id
        };
        Ok((code, local.ty))
    }

    pub(super) fn assign(&mut self, name: &ExprName, value: &str, ty: RustType) -> Result<()> {
        let key = name.id.as_str();
        let slot = self.locals.len();
        let reassigned = self.locals.contains_key(key);
        let local = self.locals.entry(key.to_string()).or_insert(Local {
            slot,
            ty,
            mutable: false,
        });
        if local.ty != ty {
            bail!(
                "{}: changing type of {key} is unsupported",
                self.location(name.start())
            );
        }
        local.mutable |= self.loop_depth > 0 || reassigned;
        let slot = local.slot;
        self.bound.insert(key.to_string());
        self.line(&format!("v{slot} = {value};"));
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
