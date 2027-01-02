//! The values that a nested function reads from the functions around it.

use anyhow::{Result, anyhow};
use quote::quote;

use super::declarations::nested_key;
use super::functions::{boundary, held};
use super::{Emitter, Signature, expr::Typed, state::Capture};
use crate::hir::decl::HirFunction;
use crate::hir::resolve::captures::{self, ResolvedCapture};
use crate::hir::span::{Offset, Span};
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // The values that `nested` reads from the functions in `chain` around
    // it, with their types, including those that the functions it calls
    // read.
    pub(super) fn captures(
        &self,
        chain: &[&HirFunction],
        nested: &HirFunction,
    ) -> Result<Vec<(Capture, RustType)>> {
        let outlives = nested.kind.is_async() || nested.kind.yields();
        let mut captures: Vec<(Capture, RustType)> = Vec::new();
        for resolved in captures::free_captures(&self.resolve(), self.arena, chain, nested)? {
            let found = match resolved {
                ResolvedCapture::Sibling { binder_key, name } => {
                    if let Some(sibling) = self.functions.get(&nested_key(&binder_key, &name)) {
                        sibling
                            .captures
                            .iter()
                            .map(|capture| Capture {
                                direct: false,
                                ..capture.clone()
                            })
                            .zip(sibling.params.iter().copied())
                            .collect()
                    } else {
                        let ResolvedCapture::Direct {
                            local,
                            id,
                            cell,
                            ty,
                        } = captures::fallback_direct_capture(
                            &self.resolve(),
                            self.arena,
                            chain,
                            nested,
                            &binder_key,
                            &name,
                        )?
                        else {
                            unreachable!("fallback_direct_capture returns Direct");
                        };
                        vec![(
                            Capture {
                                local,
                                id,
                                direct: true,
                                cell,
                            },
                            ty,
                        )]
                    }
                }
                ResolvedCapture::Direct {
                    local,
                    id,
                    cell,
                    ty,
                } => vec![(
                    Capture {
                        local,
                        id,
                        direct: true,
                        cell,
                    },
                    ty,
                )],
            };
            for (capture, ty) in found {
                // A cell and a generator outlive the call.
                let ty = if outlives || capture.cell {
                    held(ty)
                } else {
                    ty
                };
                if let Some((known, _)) = captures
                    .iter_mut()
                    .find(|(known, _)| known.id == capture.id)
                {
                    known.direct |= capture.direct;
                } else {
                    captures.push((capture, ty));
                }
            }
        }
        Ok(captures)
    }

    // The cell of a variable a nested function captures, preferring one this
    // function only passes through. The variable may be unbound yet, so the
    // binder declares its cell where the call needs it.
    // Both functions store in it, so it takes the type that holds the values
    // of both.
    fn capture_cell(
        &mut self,
        capture: &Capture,
        ty: RustType,
        at: Offset,
    ) -> Result<Option<Typed>> {
        let key = self.capture_key(capture);
        if !self.locals.contains_key(&key) {
            self.add_local(&key, ty);
        }
        let Some(local) = self.locals.get(&key).filter(|local| local.cell()) else {
            return Ok(None);
        };
        let cell = local.id();
        let joined = local.ty.join(ty);
        let joined = if self.wide_body {
            boundary(joined)
        } else {
            joined
        };
        let ty = self.widen(&key, Span::empty(at), joined)?;
        Ok(Some((quote!(#cell.clone()), ty)))
    }

    // The local that holds the value of a capture.
    fn capture_key(&self, capture: &Capture) -> String {
        let inherited = inherited_key(&capture.id);
        if self.locals.contains_key(&inherited) {
            inherited
        } else {
            capture.local.clone()
        }
    }

    // Read a value a nested function captures, preferring one this function
    // only passes through.
    pub(super) fn captured_value(&self, id: &str, local: &str) -> Option<Typed> {
        self.captured(&inherited_key(id))
            .or_else(|| self.captured(local))
    }

    // The arguments of a call to `sig` with only its captures filled in.
    pub(super) fn capture_arguments(
        &mut self,
        sig: &mut Signature,
        at: Offset,
    ) -> Result<Vec<Option<(Offset, Typed)>>> {
        let mut arguments = vec![None; sig.params.len()];
        for (index, capture) in sig.captures.iter().enumerate() {
            let mut value = if capture.cell {
                self.capture_cell(capture, sig.params[index], at)?
            } else {
                self.captured_value(&capture.id, &capture.local)
            }
            .ok_or_else(|| anyhow!("{}: unbound capture {}", self.location(at), capture.id))?;
            let outlives = self.generating > 0 || sig.params[index] == RustType::Function;
            if outlives && held(value.1) != value.1 {
                let key = self.capture_key(capture);
                value.1 = self.widen(&key, Span::empty(at), RustType::Function)?;
            }
            // ty types a capture as narrowed where the def runs, so a later
            // call can pass a wider value. A wide value from a wide body goes
            // to the callee's wide copy instead.
            let ty = sig.params[index];
            let joined = ty.join(value.1);
            let wide = self.wide_body && boundary(ty).join(value.1) == boundary(ty);
            if joined != ty && !wide {
                self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = joined);
                sig.params[index] = joined;
            }
            arguments[index] = Some((at, value));
        }
        Ok(arguments)
    }
}

// The local under which a function binds a capture it only passes on, which
// no Python name can spell.
pub(super) fn inherited_key(id: &str) -> String {
    format!("the capture `{id}`")
}
