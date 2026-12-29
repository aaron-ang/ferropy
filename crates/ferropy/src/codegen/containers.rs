//! The methods that change or copy a list or a dict, and the `dict` constructor.

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprCall, Keyword};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::SemanticModel;

use super::expr::{self, Typed};
use super::operands::Operand;
use super::{Emitter, Unsupported, classes, state::Shared};
use crate::{
    analysis::{
        self,
        classes::{Lookup, Role},
        ownership::Operations,
    },
    rust_type::{
        Receivers,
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

// The name of the function that adds the entries of an object of `class` to a
// dict.
fn merger_id(class: usize) -> Ident {
    format_ident!("merge{class}")
}

// Emit the method that the runtime calls to add the entries of an object of
// `class`, in the module at `module`, to a dict, if a value can hold `dict`.
pub(super) fn merge_hook(shared: &Shared, module: usize, class: usize) -> Option<TokenStream> {
    shared.mappings.contains(&class).then(|| {
        let path = shared.path(module, &merger_id(class));
        quote! {
            fn merge(object: &rt::Object<Self>, dict: &PyDict) -> rt::Result<bool> {
                #path(object, dict)?;
                Ok(true)
            }
        }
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
                let (index_code, convert) = if self.converts_index(index_ty) {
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
        let code = self.dict_block(&quote!(&#value), positional, &call.arguments.keywords)?;
        Ok((quote!({ #code }), RustType::None))
    }

    // Emit the `dict` constructor, which takes at most one positional argument
    // and any keyword arguments.
    pub(super) fn dict_constructor(&mut self, call: &ExprCall) -> Result<Typed> {
        let positional = Self::positional_argument(call)?;
        if positional.is_none() && call.arguments.keywords.is_empty() {
            return Ok((quote!(PyDict::new()), Dict));
        }
        let code = self.dict_block(&quote!(PyDict::new()), positional, &call.arguments.keywords)?;
        Ok((quote!({ #code receiver }), Dict))
    }

    // The classes of the objects that `dict` reads as mappings, or `None` for a
    // value that gives its entries another way.
    fn mapping_receivers(&self, ty: RustType) -> Option<Receivers> {
        ty.receivers().filter(|&receivers| {
            let classes = self.program.classes.concrete(receivers);
            let mut classes = classes.into_iter();
            classes.all(|class| self.classes.mapping(class) == Some(true))
        })
    }

    // Emit the keys of the object bound to `target` and the function that gives
    // the value of one, with the `keys` and `__getitem__` methods of its class.
    fn mapping_entries(
        &mut self,
        range: TextRange,
        receivers: Receivers,
    ) -> Result<(TokenStream, TokenStream)> {
        let (keys, _) = self.dispatch(
            range.start(),
            &quote!(target),
            receivers,
            |scope, concrete, handle| {
                let signature = match scope.classes.lookup(concrete, "keys") {
                    Lookup::Function { owner, .. } => {
                        scope.method_signature(owner, concrete, "keys", Role::Method)
                    }
                    _ => None,
                };
                let Some(signature) = signature else {
                    return scope.undeclared_class(&range, List);
                };
                if signature.needs_arguments() {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    return Ok((quote!(rt::object::refused(#name, "keys")?), List));
                }
                let keys =
                    scope.accessor(range.start(), signature, &handle, concrete, Vec::new())?;
                // A call of `dict` through a value finds out at run time that
                // the keys are not iterable.
                let source = match scope.source_of(keys.clone(), range, None) {
                    Ok(source) => source,
                    Err(_) => scope.source_of((expr::boxed(keys), RustType::Value), range, None)?,
                };
                Ok((quote!(#source.into_list()?), List))
            },
        )?;
        let key = (quote!(key), RustType::Value);
        let item = expr::boxed(self.object_get(range, receivers, &key, RustType::Value)?);
        Ok((keys, quote!(|key| Ok(#item))))
    }

    // Note that code can call `dict` through the value that `at` gives, unless
    // the code around it cannot. That call can read any object as a mapping.
    pub(super) fn dict_called_later(&mut self, at: &impl Ranged) {
        if self.uncalled.contains(&at.range()) {
            return;
        }
        for class in 0..self.classes.entries.len() {
            if self.classes.mapping(class) != Some(false) && self.shared.mappings.insert(class) {
                self.shared.retry = true;
            }
        }
    }

    // Emit the function that adds the entries of an object of `class` to a
    // dict, as a call of `dict` through a value does.
    pub(super) fn merger(&mut self, class: usize) -> Result<TokenStream> {
        let id = merger_id(class);
        let instance = classes::path(class);
        let body = if self.classes.mapping(class) == Some(true) {
            let receivers = self.program.classes.exact(class).receivers();
            let receivers = receivers.expect("the type of an object of a class");
            let range = self.classes.entries[class].statement.name.range();
            let (keys, item) = self.mapping_entries(range, receivers)?;
            quote!({ let target = object.clone(); receiver.update_mapping(#keys, #item) })
        } else {
            quote!({
                let _ = (object, receiver);
                Err(rt::object::unsupported_keys(<#instance as rt::Instance>::CLASS))
            })
        };
        let visibility = (self.module != 0).then(|| quote!(pub(crate)));
        Ok(quote! {
            #visibility fn #id(object: &rt::Object<#instance>, receiver: &PyDict) -> rt::Result<()> {
                #body
            }
        })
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
        } else if let Some(receivers) = self.mapping_receivers(r) {
            let (keys, item) = self.mapping_entries(right.range(), receivers)?;
            quote!({ let (dict, target) = (#target, #b); dict.update_mapping(#keys, #item)?; dict })
        } else {
            let python = Some(self.python_type(right));
            let source = self.source_of((b, r), right.range(), python)?;
            quote!({ let (dict, source) = (#target, #source); dict.update_pairs(source)?; dict })
        };
        Ok((code, Dict))
    }

    // Emit `dict.fromkeys` with its iterable of keys and its value, which is
    // `None` when the call gives none.
    // Python evaluates the value before it calls `iter` on the keys.
    pub(super) fn dict_from_keys(&mut self, call: &ExprCall, args: &[Operand]) -> Result<Typed> {
        let code = match args {
            [keys] => {
                let keys = self.source_operand(keys)?;
                quote!(PyDict::from_keys(#keys, &Value::None)?)
            }
            [Operand::Expr(keys), value] => {
                let (keys_value, keys) =
                    self.iterable_source(keys, &format_ident!("keys"), false)?;
                let value = self.boxed_operand(value)?;
                quote!({
                    let keys = #keys_value;
                    let value = #value;
                    PyDict::from_keys(#keys, &value)?
                })
            }
            [keys, value] => {
                let value = self.boxed_operand(value)?;
                let keys = self.source_operand(keys)?;
                quote!({
                    let value = #value;
                    PyDict::from_keys(#keys, &value)?
                })
            }
            _ => {
                return Err(Unsupported::operation(
                    call,
                    "`dict.fromkeys` with other arguments",
                ));
            }
        };
        Ok((code, Dict))
    }

    // The one positional argument of a `dict` call or `dict.update`, if any.
    fn positional_argument(call: &ExprCall) -> Result<Option<&Expr>> {
        match call.arguments.args.as_ref() {
            [] => Ok(None),
            [arg] if !arg.is_starred_expr() => Ok(Some(arg)),
            _ => Err(Unsupported::operation(
                call,
                "a dict call with other positional arguments",
            )),
        }
    }

    // Emit the statements that bind `receiver` to the dict `target` and add the
    // arguments of a dict call to it. Python evaluates every argument, and
    // merges the keyword arguments, before the call adds any entry.
    fn dict_block(
        &mut self,
        target: &TokenStream,
        positional: Option<&Expr>,
        keywords: &[Keyword],
    ) -> Result<TokenStream> {
        let mut code = quote!(let receiver = #target;);
        let mut apply = TokenStream::new();
        if let Some(arg) = positional {
            let ty = self.ty(arg)?;
            if ty == Dict {
                let (other, _) = self.expr(arg)?;
                code.extend(quote!(let other = #other;));
                apply.extend(quote!(receiver.update(&other)?;));
            } else if self.mapping_receivers(ty).is_some() {
                let (object, receivers) = self.object_receivers(arg)?;
                code.extend(quote!(let target = #object.clone();));
                let (keys, item) = self.mapping_entries(arg.range(), receivers)?;
                apply.extend(quote!(receiver.update_mapping(#keys, #item)?;));
            } else {
                let (value, source) =
                    self.iterable_source(arg, &format_ident!("iterable"), false)?;
                code.extend(quote!(let iterable = #value;));
                apply.extend(quote!(receiver.update_pairs(#source)?;));
            }
        }
        if !keywords.is_empty() {
            let pairs = self.keyword_pairs(keywords)?;
            code.extend(quote!(let keywords = #pairs;));
            apply.extend(quote!(receiver.extend(keywords)?;));
        }
        Ok(quote!(#code #apply))
    }

    // The names and values of keyword arguments, or `None` when one of them is a
    // `**` argument.
    fn named_values(&mut self, keywords: &[Keyword]) -> Result<Option<Vec<(String, TokenStream)>>> {
        keywords
            .iter()
            .map(|keyword| {
                let name = keyword.arg.as_ref().map(ToString::to_string);
                name.map(|name| Ok((name, self.boxed(&keyword.value)?)))
                    .transpose()
            })
            .collect()
    }

    // Emit the `(name, value)` pairs of keyword arguments. The names that a call
    // writes out differ, so only a `**` argument can repeat one.
    fn keyword_pairs(&mut self, keywords: &[Keyword]) -> Result<TokenStream> {
        if let Some(named) = self.named_values(keywords)? {
            let (names, values): (Vec<_>, Vec<_>) = named.into_iter().unzip();
            return Ok(quote!([#((Value::Str(#names.to_owned()), #values)),*]));
        }
        let mut merges = TokenStream::new();
        for run in keywords.chunk_by(|a, b| a.arg.is_some() && b.arg.is_some()) {
            if let Some(named) = self.named_values(run)? {
                let (names, values): (Vec<_>, Vec<_>) = named.into_iter().unzip();
                merges.extend(quote!(
                    for (name, value) in [#((#names, #values)),*] {
                        rest.keyword(name, value)?;
                    }
                ));
                continue;
            }
            merges.extend(self.merge_mapping(&run[0].value)?);
        }
        Ok(quote!({
            let mut rest = rt::arguments::Arguments::new("dict");
            #merges
            rest.into_keywords()?
        }))
    }

    // Merge the entries of a `**` argument into `rest`.
    pub(super) fn merge_mapping(&mut self, mapping: &Expr) -> Result<TokenStream> {
        let ty = self.ty(mapping)?;
        if self.mapping_receivers(ty).is_some() {
            let (object, receivers) = self.object_receivers(mapping)?;
            let (keys, item) = self.mapping_entries(mapping.range(), receivers)?;
            return Ok(quote!({
                let target = #object.clone();
                rest.unpack_object(#keys, #item)?;
            }));
        }
        if ty != Dict {
            return Err(Unsupported::operation(
                mapping,
                "`**` of a value that is not a dict or an object with `keys`",
            ));
        }
        let (dict, _) = self.borrowed(mapping)?;
        Ok(quote!(rest.unpack(&#dict)?;))
    }
}
