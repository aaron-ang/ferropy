//! Items: `x[key]` where the code reads, assigns, deletes or updates it. The
//! container is an object, whose class's `__getitem__`, `__setitem__` or
//! `__delitem__` runs, or a built-in one, which the runtime serves.

use std::slice;

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprSubscript, StmtAugAssign};
use ruff_text_size::{Ranged, TextRange};

use super::{
    Emitter, Unsupported,
    expr::{self, Typed},
    functions,
    projection::Consumption,
    sequence::Sequence,
};
use crate::{
    analysis::{dunder::Dunder, ownership::Operations},
    rust_type::{Receivers, RustType},
};

// What a subscript selects, and from which container.
#[derive(Clone, Copy)]
enum Kind {
    // An item of an object, which the variable `target` holds.
    Object(Receivers),
    // An item of a value of several types, which the variable `target` holds
    // and which can be an object of these classes.
    Tagged(Option<Receivers>),
    // An item of a built-in container.
    Builtin(RustType),
    // A slice of a built-in container.
    Slice(RustType),
}

// A container and a key that the statements of `sequence` evaluate, in this
// order. An object's method receives the key unchanged, so it keeps its type.
struct Place {
    sequence: Sequence,
    container: TokenStream,
    kind: Kind,
    key: Typed,
}

impl Emitter<'_, '_> {
    // Read `container[key]`.
    pub(super) fn item(
        &mut self,
        sub: &ExprSubscript,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        if let Some(member) = self.member_by_name(
            &super::operands::Operand::Expr(&sub.value),
            &super::operands::Operand::Expr(&sub.slice),
        )? {
            return Ok(member);
        }
        let place = self.place(sub)?;
        let (value, ty) = self.get(sub, &place, inferred, consumption)?;
        Ok((place.sequence.block(value), ty))
    }

    // Emit `container[key] = value`. Python evaluates the value first.
    pub(super) fn assign_item(&mut self, sub: &ExprSubscript, value: &Expr) -> Result<()> {
        let (value, ty) = self.expr(value)?;
        let mut sequence = Sequence::default();
        let value = if self.holds_target(sub)? {
            (sequence.bind("value", value), ty)
        } else {
            let value = expr::boxed((value, ty));
            (sequence.bind("value", value), RustType::Value)
        };
        let place = self.place(sub)?;
        let update = self.set(sub, &place, value)?;
        sequence.append(place.sequence);
        self.push(sequence.block(update));
        Ok(())
    }

    // Store a value that ran before the statement at `container[key]`.
    pub(super) fn set_item(&mut self, sub: &ExprSubscript, (value, ty): Typed) -> Result<()> {
        let place = self.place(sub)?;
        let mut sequence = Sequence::default();
        // The names of an object and its key can hide the value's.
        let value = match place.kind {
            Kind::Object(_) | Kind::Tagged(_) => sequence.bind("value", value),
            Kind::Builtin(_) | Kind::Slice(_) => value,
        };
        let update = self.set(sub, &place, (value, ty))?;
        sequence.append(place.sequence);
        self.push(sequence.block(update));
        Ok(())
    }

    // Emit `del container[key]`.
    pub(super) fn delete_item(&mut self, sub: &ExprSubscript) -> Result<()> {
        let place = self.place(sub)?;
        let (container, (key, _)) = (&place.container, &place.key);
        let update = match place.kind {
            Kind::Object(receivers) => self.object_delete(sub, receivers, &place.key)?,
            Kind::Tagged(objects) => {
                let key = expr::boxed(place.key.clone());
                let update = quote!(#container.delete_item(#key)?;);
                match objects {
                    Some(objects) => {
                        let call = self.object_delete(sub, objects, &place.key)?;
                        by_kind(container, &call, &update)
                    }
                    None => update,
                }
            }
            Kind::Slice(ty) => {
                self.check_slice_target(sub, ty, "deleting")?;
                quote!(#container.delete_slice(#key);)
            }
            Kind::Builtin(RustType::List | RustType::Dict) => quote!(#container.delete(#key)?;),
            Kind::Builtin(_) => bail!(
                "{}: item deletion needs a list or dict",
                self.location(sub.start())
            ),
        };
        self.push(place.sequence.block(update));
        Ok(())
    }

    // Emit `container[key] op= value`. Python evaluates the container and key
    // once, reads the item, evaluates the right side, then stores the result. An
    // exception leaves the item unchanged.
    pub(super) fn augment_item(
        &mut self,
        assign: &StmtAugAssign,
        sub: &ExprSubscript,
    ) -> Result<()> {
        let (mut place, write) = self.updated_place(sub)?;
        let inferred = match place.kind {
            Kind::Slice(_) => RustType::List,
            _ => self.ty(assign.target.as_ref())?,
        };
        let mut left = self.get(sub, &place, inferred, Consumption::Typed)?;
        if matches!(place.kind, Kind::Slice(_)) {
            left.0 = Operations::allocate(left.0);
        }
        let mut value = self.augmented(
            assign.op.into(),
            &super::operands::Operand::Expr(&assign.target),
            &super::operands::Operand::Expr(&assign.value),
            left,
        )?;
        if !matches!(place.kind, Kind::Object(_) | Kind::Tagged(_)) {
            value = (expr::boxed(value), RustType::Value);
        }
        let value = (place.sequence.bind("value", value.0), value.1);
        place.key = write;
        let update = self.set(sub, &place, value)?;
        self.push(place.sequence.block(update));
        Ok(())
    }

    // The class of the object that `sub` indexes, or `None` when the container
    // is not an object.
    fn item_class(&self, sub: &ExprSubscript) -> Option<Receivers> {
        self.ty(sub.value.as_ref()).ok()?.receivers()
    }

    // Report whether variables hold the container and the key of `sub`, because
    // the container can be an object or the key can be either an index or a slice.
    fn holds_target(&self, sub: &ExprSubscript) -> Result<bool> {
        let ty = self.ty(sub.value.as_ref())?;
        Ok(ty == RustType::Value
            || ty.receivers().is_some()
            || (matches!(
                ty,
                RustType::String | RustType::Bytes | RustType::List | RustType::Tuple
            ) && !sub.slice.is_slice_expr()
                && self.ty(sub.slice.as_ref())? == RustType::Value))
    }

    // Evaluate the container, then the key, as Python does.
    fn place(&mut self, sub: &ExprSubscript) -> Result<Place> {
        if self.holds_target(sub)? {
            return self.held_place(sub);
        }
        let (container, ty) = self.borrowed(&sub.value)?;
        let mut sequence = Sequence::default();
        let mut container = container;
        let (kind, key) = if ty == RustType::Dict {
            (Kind::Builtin(ty), self.boxed(&sub.slice)?)
        } else if let Some(slice) = sub.slice.as_slice_expr() {
            if ty == RustType::Range {
                let bounds = super::operands::slice_bounds(slice);
                let (operands, values) = self.integer_operands(&bounds, true, &[2, 0, 1])?;
                if !operands.is_empty() {
                    container = sequence.bind("target", quote!(&#container));
                    sequence.append(operands);
                }
                (Kind::Slice(ty), quote!((#(#values),*)))
            } else {
                let bounds = super::operands::slice_bounds(slice);
                (Kind::Slice(ty), self.slice(&bounds)?)
            }
        } else if matches!(
            ty,
            RustType::String | RustType::Bytes | RustType::List | RustType::Tuple | RustType::Range
        ) && self.ty(sub.slice.as_ref())? == RustType::Slice
        {
            let (slice, _) = self.borrowed(&sub.slice)?;
            let key = if ty == RustType::Range {
                quote!(#slice.int_bounds()?)
            } else {
                quote!(#slice.to_slice()?)
            };
            (Kind::Slice(ty), key)
        } else {
            let key = match ty {
                RustType::String
                | RustType::Bytes
                | RustType::List
                | RustType::Tuple
                | RustType::Range => self.index(&super::operands::Operand::Expr(&sub.slice))?,
                _ => bail!(
                    "{}: unsupported subscript of {}",
                    self.location(sub.start()),
                    ty
                ),
            };
            (Kind::Builtin(ty), key)
        };
        Ok(Place {
            sequence,
            container,
            kind,
            key: (key, RustType::Value),
        })
    }

    fn held_place(&mut self, sub: &ExprSubscript) -> Result<Place> {
        let mut sequence = Sequence::default();
        let (container, kind) = if self.item_class(sub).is_some() {
            let (container, receivers) = self.object_receivers(&sub.value)?;
            (quote!(#container.clone()), Kind::Object(receivers))
        } else {
            let objects = self.member_objects_operand(&super::operands::Operand::Expr(&sub.value));
            (self.boxed(&sub.value)?, Kind::Tagged(objects))
        };
        let (key, ty) = self.expr(&sub.slice)?;
        let container = sequence.bind("target", container);
        let key = (sequence.bind("key", key), ty);
        Ok(Place {
            sequence,
            container,
            kind,
            key,
        })
    }

    // Evaluate a container and a key that the code reads, then writes. Returns
    // the place with the key to read, and the key to write.
    fn updated_place(&mut self, sub: &ExprSubscript) -> Result<(Place, Typed)> {
        if self.holds_target(sub)? {
            let mut place = self.held_place(sub)?;
            let (key, ty) = place.key.clone();
            place.key = (quote!(#key.clone()), ty);
            return Ok((place, (key, ty)));
        }
        let mut sequence = Sequence::default();
        let (container, ty) = self.expr(&sub.value)?;
        let container = sequence.bind("target", container);
        let (kind, read, write) = if ty == RustType::Dict {
            let key = self.boxed(&sub.slice)?;
            let key = sequence.bind("key", key);
            (Kind::Builtin(ty), quote!(#key.clone()), key)
        } else if let Expr::Slice(slice) = sub.slice.as_ref() {
            self.check_slice_target(sub, ty, "assigning to")?;
            let bounds = super::operands::slice_bounds(slice);
            let slice = self.augmented_slice(&mut sequence, &bounds)?;
            (Kind::Slice(ty), slice.clone(), slice)
        } else if ty == RustType::List && self.ty(sub.slice.as_ref())? == RustType::Slice {
            let (slice, _) = self.expr(&sub.slice)?;
            let slice = sequence.bind("slice", slice);
            (
                Kind::Slice(ty),
                quote!(#slice.to_slice()?),
                quote!(#slice.to_slice()?),
            )
        } else {
            let (read, write) = match ty {
                RustType::List => self.updated_index(&mut sequence, &sub.slice)?,
                _ => bail!(
                    "{}: item assignment needs a list or dict",
                    self.location(sub.start())
                ),
            };
            (Kind::Builtin(ty), read, write)
        };
        let place = Place {
            sequence,
            container,
            kind,
            key: (read, RustType::Value),
        };
        Ok((place, (write, RustType::Value)))
    }

    // Evaluate the index of an item that the code reads, then writes. CPython
    // calls `__index__` for the read and again for the store.
    fn updated_index(
        &mut self,
        sequence: &mut Sequence,
        index: &Expr,
    ) -> Result<(TokenStream, TokenStream)> {
        if !self.converts_index(self.ty(index)?) {
            let key = self.expected(index, RustType::Int)?;
            let key = sequence.bind("key", key);
            return Ok((quote!(&#key), quote!(&#key)));
        }
        let (key, ty) = self.expr(index)?;
        let key = (sequence.bind("key", key), ty);
        let read = self.object_index(index.range(), key.clone())?;
        let write = self.object_index(index.range(), key)?;
        Ok((quote!(&{ #read }), quote!(&{ #write })))
    }

    // Read the item at `place` as a value of type `inferred`.
    fn get(
        &mut self,
        sub: &ExprSubscript,
        place: &Place,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        if matches!(consumption, Consumption::Typed) && !matches!(place.kind, Kind::Slice(_)) {
            self.check_item(sub)?;
        }
        let (container, (key, _)) = (&place.container, &place.key);
        match place.kind {
            Kind::Object(receivers) => {
                let available =
                    self.union_item_type(&sub.value, Some((sub, consumption)), inferred)?;
                let ty = consumption.held(sub, inferred, available)?;
                self.object_get(sub.range(), receivers, &place.key, ty)
            }
            Kind::Tagged(objects) => {
                let key = expr::boxed(place.key.clone());
                let code = quote!(#container.item(#key)?);
                let available =
                    self.union_item_type(&sub.value, Some((sub, consumption)), inferred)?;
                let (code, ty) = consumption.project(sub, code, inferred, available)?;
                let Some(objects) = objects else {
                    return Ok((code, ty));
                };
                let held = consumption.held(sub, inferred, available)?;
                let item = self.object_get(sub.range(), objects, &place.key, held)?;
                let item = self.converted(item, ty, sub.start())?;
                Ok((by_kind(container, &item, &code), ty))
            }
            Kind::Slice(RustType::String) => {
                Ok((quote!(rt::strings::slice(&#container, #key)), inferred))
            }
            Kind::Slice(RustType::Bytes | RustType::List | RustType::Tuple) => {
                Ok((quote!(#container.slice(#key)), inferred))
            }
            Kind::Slice(RustType::Range) => Ok((
                quote!({
                    let (start, stop, step) = #key;
                    #container.slice(start.as_ref(), stop.as_ref(), step.as_ref())?
                }),
                RustType::Range,
            )),
            Kind::Slice(ty) => bail!(
                "{}: unsupported slice of {}",
                self.location(sub.start()),
                ty
            ),
            Kind::Builtin(RustType::String) => Ok((
                quote!(rt::strings::index(&#container, #key)?),
                RustType::String,
            )),
            Kind::Builtin(RustType::Bytes | RustType::Range) => {
                Ok((quote!(#container.get(#key)?), RustType::Int))
            }
            Kind::Builtin(ty @ (RustType::List | RustType::Dict)) => {
                let available = self.mutable_item_type(&sub.value, ty)?;
                consumption.project(sub, quote!(#container.get(#key)?), inferred, available)
            }
            Kind::Builtin(_) => expr::unbox(quote!(#container.get(#key)?), inferred),
        }
    }

    // The statement that stores `value` at `place`.
    fn set(&mut self, sub: &ExprSubscript, place: &Place, value: Typed) -> Result<TokenStream> {
        let (container, (key, _)) = (&place.container, &place.key);
        Ok(match place.kind {
            Kind::Object(receivers) => self.object_set(sub, receivers, &place.key, value)?,
            Kind::Tagged(objects) => {
                let key = expr::boxed(place.key.clone());
                let boxed = expr::boxed(value.clone());
                let update = quote!(#container.set_item(#key, #boxed)?;);
                match objects {
                    Some(objects) => {
                        let call = self.object_set(sub, objects, &place.key, value)?;
                        by_kind(container, &call, &update)
                    }
                    None => update,
                }
            }
            Kind::Slice(ty) => {
                self.check_slice_target(sub, ty, "assigning to")?;
                let value = expr::boxed(value);
                quote!(#container.assign_slice(#key, #value)?;)
            }
            Kind::Builtin(RustType::List | RustType::Dict) => {
                let value = expr::boxed(value);
                quote!(#container.set(#key, #value)?;)
            }
            Kind::Builtin(_) => bail!(
                "{}: item assignment needs a list or dict",
                self.location(sub.start())
            ),
        })
    }

    // ty accepts slice keys for a dict, which only lists support here.
    fn check_slice_target(&self, sub: &ExprSubscript, ty: RustType, action: &str) -> Result<()> {
        if ty == RustType::List {
            return Ok(());
        }
        Err(Unsupported::operation(
            sub,
            format!("{action} a slice of `{}`", self.python_type(&sub.value)),
        ))
    }

    // Call the class's `__getitem__` on the object bound to `target`, with the
    // key. A class without one raises `TypeError`.
    pub(super) fn object_get(
        &mut self,
        range: TextRange,
        receivers: Receivers,
        key: &Typed,
        inferred: RustType,
    ) -> Result<Typed> {
        // A method can return a `bool` for an `int`, so it holds the wider type.
        let inferred = functions::boundary(inferred);
        self.dispatch(
            range.start(),
            &quote!(target),
            receivers,
            |scope, concrete, handle| {
                if scope.classes.defined(concrete, Dunder::GetItem).is_none() {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    let code = quote!(rt::object::no_item::<#inferred>(#name, "item access")?);
                    return Ok((code, inferred));
                }
                let Some(called) = scope.method_call(
                    range,
                    Dunder::GetItem,
                    concrete,
                    &handle,
                    vec![key.clone()],
                )?
                else {
                    return scope.undeclared_class(&range, inferred);
                };
                let called = expr::specialized(called, RustType::Value, inferred);
                Ok((scope.converted(called, inferred, range.start())?, inferred))
            },
        )
    }

    fn object_set(
        &mut self,
        sub: &ExprSubscript,
        receivers: Receivers,
        key: &Typed,
        value: Typed,
    ) -> Result<TokenStream> {
        self.object_update(
            sub.range(),
            receivers,
            Dunder::SetItem,
            "item assignment",
            &[key.clone(), value],
        )
    }

    fn object_delete(
        &mut self,
        sub: &ExprSubscript,
        receivers: Receivers,
        key: &Typed,
    ) -> Result<TokenStream> {
        self.object_update(
            sub.range(),
            receivers,
            Dunder::DelItem,
            "item deletion",
            slice::from_ref(key),
        )
    }

    // The statement that calls the class's `dunder` on the object bound to
    // `target`, with `arguments`. Python ignores its result. A class without
    // the method raises `TypeError`.
    fn object_update(
        &mut self,
        range: TextRange,
        receivers: Receivers,
        dunder: Dunder,
        operation: &str,
        arguments: &[Typed],
    ) -> Result<TokenStream> {
        let (update, _) = self.dispatch(
            range.start(),
            &quote!(target),
            receivers,
            |scope, concrete, handle| {
                if scope.classes.defined(concrete, dunder).is_none() {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    let code = quote!({ rt::object::no_item::<()>(#name, #operation)?; });
                    return Ok((code, RustType::None));
                }
                let Some((called, _)) =
                    scope.method_call(range, dunder, concrete, &handle, arguments.to_vec())?
                else {
                    return scope.undeclared_class(&range, RustType::None);
                };
                Ok((quote!({ let _ = #called; }), RustType::None))
            },
        )?;
        Ok(update)
    }
}

// Run `object` if the value that the variable `target` holds is an object, and
// `builtin` if it is not.
fn by_kind(target: &TokenStream, object: &TokenStream, builtin: &TokenStream) -> TokenStream {
    quote! {
        if let Value::Object(_) = &#target { #object } else { #builtin }
    }
}
