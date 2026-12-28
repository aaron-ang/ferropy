//! The methods that change or copy a list or a dict, and the `dict` constructor.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprAttribute, ExprCall, Keyword};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::SemanticModel;

use super::expr::{self, Typed};
use super::operands::Operand;
use super::{Emitter, Unsupported, sets};
use crate::{
    analysis::{
        self,
        classes::{Lookup, Role},
        ownership::Operations,
    },
    rust_type::{
        Class,
        RustType::{self, Dict, List},
    },
};

/// Report whether `callee` is `dict.fromkeys`, which the emitter calls on the
/// builtin class.
pub(crate) fn dict_class_method(model: &SemanticModel, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        attr.attr.as_str() == "fromkeys"
            && analysis::builtin_class(model, &attr.value) == Some("Dict")
    })
}

impl Emitter<'_, '_> {
    // Emit a method that changes or copies a list, whose receiver `value` has
    // the type `ty`. Return `None` for any other method. A method that returns
    // nothing has the type `None`, and a copy has the type of its receiver.
    pub(super) fn container_method(
        &mut self,
        value: &TokenStream,
        ty: RustType,
        name: &str,
        args: &[Operand],
    ) -> Result<Option<Typed>> {
        Ok(Some(match (ty, name, args) {
            (List | Dict, "clear", []) => (quote!(#value.clear()), RustType::None),
            (List, "copy", []) => (quote!(#value.copy()), List),
            (List, "reverse", []) => (quote!(#value.reverse()), RustType::None),
            (Dict, "copy", []) => (quote!(#value.copy()?), Dict),
            (List, "extend", [iterable]) => {
                let source = self.source_operand(iterable)?;
                (quote!(#value.extend(#source)?), RustType::None)
            }
            (List, "insert", [index, item]) => {
                let index_ty = self.operand_type(index)?;
                // Python evaluates the index and the item before `__index__`
                // converts the index. One `let` evaluates them before any of
                // the names that the block binds exist.
                let (index_code, convert) = if self.has_index(index_ty) {
                    let (object, _) = self.value_operand(index)?;
                    let convert = self.object_index(index.range(), (quote!(index), index_ty))?;
                    (object, convert)
                } else {
                    (self.expected_operand(index, RustType::Int)?, quote!(index))
                };
                let item = self.boxed_operand(item)?;
                let code = quote!({
                    let (receiver, index, item) = (&#value, #index_code, #item);
                    let index = #convert;
                    receiver.insert(&index, item)?;
                });
                (code, RustType::None)
            }
            _ => return Ok(None),
        }))
    }

    // Emit a `pop`, `setdefault` or `popitem` method of a dict, whose receiver
    // `value` has the type `ty`. Return the code and the type of its result,
    // which the caller projects as it does for `get`. Return `None` for any
    // other method.
    pub(super) fn dict_item_method(
        &mut self,
        receiver: &Operand,
        value: &TokenStream,
        ty: RustType,
        name: &str,
        args: &[Operand],
        inferred: RustType,
    ) -> Result<Option<(TokenStream, RustType)>> {
        if ty != Dict {
            return Ok(None);
        }
        Ok(Some(match (name, args) {
            ("pop", [key]) => {
                let key = self.boxed_operand(key)?;
                (
                    quote!(#value.pop(#key, None)?),
                    self.item_operand_type(receiver, Dict)?,
                )
            }
            ("pop", [key, default]) => {
                let (key, default, available) = self.dict_default(receiver, key, default)?;
                (quote!(#value.pop(#key, Some(#default))?), available)
            }
            ("setdefault", [key]) => {
                let key = self.boxed_operand(key)?;
                let available = self.item_operand_type(receiver, Dict)?.optional();
                (quote!(#value.setdefault(#key, Value::None)?), available)
            }
            ("setdefault", [key, default]) => {
                let (key, default, available) = self.dict_default(receiver, key, default)?;
                (quote!(#value.setdefault(#key, #default)?), available)
            }
            ("popitem", []) => (quote!(#value.popitem()?), inferred),
            _ => return Ok(None),
        }))
    }

    // The key and the default of a dict method, and the type that the result
    // can have: the type of an item or of the default.
    fn dict_default(
        &mut self,
        receiver: &Operand,
        key: &Operand,
        default: &Operand,
    ) -> Result<(TokenStream, TokenStream, RustType)> {
        let key = self.boxed_operand(key)?;
        let default = self.value_operand(default)?;
        let available = self.item_operand_type(receiver, Dict)?.join(default.1);
        Ok((key, expr::boxed(default), available))
    }

    // Emit `dict.update` with its positional and keyword arguments.
    pub(super) fn dict_update(&mut self, call: &ExprCall, attr: &ExprAttribute) -> Result<Typed> {
        let (value, _) = self.borrowed(&attr.value)?;
        let positional = Self::positional_argument(call)?;
        if positional.is_none() && call.arguments.keywords.is_empty() {
            return Ok((quote!({ let _ = &#value; }), RustType::None));
        }
        let code = self.dict_block(quote!(&#value), positional, &call.arguments.keywords)?;
        Ok((quote!({ #code }), RustType::None))
    }

    // Emit the `dict` constructor, which takes at most one positional argument
    // and any keyword arguments.
    pub(super) fn dict_constructor(&mut self, call: &ExprCall) -> Result<Typed> {
        let positional = Self::positional_argument(call)?;
        if positional.is_none() && call.arguments.keywords.is_empty() {
            return Ok((quote!(PyDict::new()), Dict));
        }
        let code = self.dict_block(quote!(PyDict::new()), positional, &call.arguments.keywords)?;
        Ok((quote!({ #code receiver }), Dict))
    }

    // The class of an object that `dict` reads as a mapping, or `None` for a
    // value that gives its entries another way.
    fn mapping_class(&self, ty: RustType) -> Option<&'static Class> {
        match ty {
            RustType::Object(class) if self.classes.mapping(class.index) == Some(true) => {
                Some(class)
            }
            _ => None,
        }
    }

    // Emit the statement that adds the entries of the object bound to `target`
    // to `dict`, with the `keys` and `__getitem__` methods of its class.
    fn update_mapping(
        &mut self,
        range: TextRange,
        dict: &TokenStream,
        class: &'static Class,
    ) -> Result<TokenStream> {
        let (keys, _) = self.dispatch(
            range.start(),
            &quote!(target),
            class,
            |scope, concrete, handle| {
                let Lookup::Function { owner, .. } = scope.classes.lookup(concrete, "keys") else {
                    return scope.undeclared_class(&range, List);
                };
                let Some(sig) = scope.method_signature(owner, concrete, "keys", Role::Method)
                else {
                    return scope.undeclared_class(&range, List);
                };
                let keys = scope.accessor(range.start(), sig, &handle, concrete, Vec::new())?;
                let source = sets::typed_source(keys, range, None)?;
                Ok((quote!(PyList::from_source(#source)?), List))
            },
        )?;
        let key = (quote!(key), RustType::Value);
        let item = expr::boxed(self.object_get(range, class, &key, RustType::Value)?);
        Ok(quote!(#dict.update_mapping(Source::from(#keys), |key| Ok(#item))?;))
    }

    // Emit `dict |= other`, which updates the dict `target` in place with the
    // entries of a dict, a mapping or an iterable of pairs, and yields the dict.
    pub(super) fn dict_augmented_union(
        &mut self,
        right: &Expr,
        target: TokenStream,
        (b, r): Typed,
    ) -> Result<Typed> {
        let target = Operations::owned(target);
        let code = if r == Dict {
            quote!({ let (dict, other) = (#target, &#b); dict.update(other)?; dict })
        } else if let Some(class) = self.mapping_class(r) {
            let update = self.update_mapping(right.range(), &quote!(dict), class)?;
            quote!({ let (dict, target) = (#target, #b); #update dict })
        } else {
            let python = Some(self.python_type(right));
            let source = sets::typed_source((b, r), right.range(), python)?;
            quote!({ let (dict, source) = (#target, #source); dict.update_pairs(source)?; dict })
        };
        Ok((code, Dict))
    }

    // Emit `dict.fromkeys` with its iterable of keys and its value, which is
    // `None` when the call gives none.
    pub(super) fn dict_from_keys(&mut self, call: &ExprCall, args: &[Operand]) -> Result<Typed> {
        let (keys, value) = match args {
            [keys] => (self.source_operand(keys)?, quote!(Value::None)),
            [keys, value] => (self.source_operand(keys)?, self.boxed_operand(value)?),
            _ => {
                return Err(Unsupported::error(
                    call,
                    "unsupported-operation",
                    "`dict.fromkeys` with other arguments",
                    false,
                ));
            }
        };
        Ok((quote!(PyDict::from_keys(#keys, &#value)?), Dict))
    }

    // The one positional argument of a `dict` call or `dict.update`, if any.
    fn positional_argument(call: &ExprCall) -> Result<Option<&Expr>> {
        match call.arguments.args.as_ref() {
            [] => Ok(None),
            [arg] if !arg.is_starred_expr() => Ok(Some(arg)),
            _ => Err(Unsupported::error(
                call,
                "unsupported-operation",
                "a dict call with other positional arguments",
                false,
            )),
        }
    }

    // Emit the statements that add the arguments of a dict call to the dict
    // `target`, which is evaluated first. One `let` binds every argument, so
    // the argument code sees only the names of the program, and each argument
    // is evaluated once, before any update runs.
    fn dict_block(
        &mut self,
        target: TokenStream,
        positional: Option<&Expr>,
        keywords: &[Keyword],
    ) -> Result<TokenStream> {
        let mut pattern = vec![quote!(receiver)];
        let mut values = vec![target];
        let mut apply = TokenStream::new();
        let mapping = positional.map(|arg| self.ty(arg).map(|ty| (arg, ty)));
        match mapping.transpose()? {
            Some((arg, Dict)) => {
                let (other, _) = self.borrowed(arg)?;
                values.push(quote!(&#other));
                apply.extend(quote!(receiver.update(positional)?;));
                pattern.push(quote!(positional));
            }
            Some((arg, ty)) if self.mapping_class(ty).is_some() => {
                let (object, class) = self.object(arg)?;
                values.push(quote!(#object.clone()));
                apply.extend(self.update_mapping(arg.range(), &quote!(receiver), class)?);
                pattern.push(quote!(target));
            }
            Some((arg, _)) => {
                values.push(self.source(arg)?);
                apply.extend(quote!(receiver.update_pairs(positional)?;));
                pattern.push(quote!(positional));
            }
            None => {
                values.push(quote!(()));
                pattern.push(quote!(_));
            }
        }
        if keywords.is_empty() {
            values.push(quote!(()));
            pattern.push(quote!(_));
        } else {
            values.push(self.keyword_pairs(keywords)?);
            apply.extend(quote!(receiver.update_keywords(keywords)?;));
            pattern.push(quote!(keywords));
        }
        Ok(quote!(let (#(#pattern),*) = (#(#values),*); #apply))
    }

    // Emit the `(name, value)` pairs of keyword arguments in order, where a
    // `**` argument contributes the entries of its dict or mapping.
    fn keyword_pairs(&mut self, keywords: &[Keyword]) -> Result<TokenStream> {
        let mut segments = Vec::new();
        for keyword in keywords {
            if let Some(name) = &keyword.arg {
                let name = name.as_str();
                let value = self.boxed(&keyword.value)?;
                segments.push(quote!(vec![(Value::Str(#name.to_owned()), #value)]));
            } else {
                let ty = self.ty(&keyword.value)?;
                if self.mapping_class(ty).is_some() {
                    let (object, class) = self.object(&keyword.value)?;
                    let dict = quote!(entries);
                    let update = self.update_mapping(keyword.range(), &dict, class)?;
                    segments.push(quote!({
                        let (entries, target) = (PyDict::new(), #object.clone());
                        #update
                        entries.pairs()
                    }));
                    continue;
                }
                if ty != Dict {
                    return Err(Unsupported::error(
                        keyword,
                        "unsupported-operation",
                        "`**` of a value that is not a dict or an object",
                        false,
                    ));
                }
                let (mapping, _) = self.borrowed(&keyword.value)?;
                segments.push(quote!((#mapping).pairs()));
            }
        }
        Ok(quote!(
            vec![#(#segments),*]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
        ))
    }
}
