//! Call functions with `*` and `**` arguments.

use std::mem;

use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_text_size::Ranged;

use super::functions::held;
use super::invocation::{Binding, Bound, Receiver, created};
use super::operands::Operand;
use super::sequence::Sequence;
use super::{
    Emitter, Signature, Unsupported, classes,
    expr::{self, Typed},
    projection::Consumption,
    state::Kind,
};
use crate::analysis;
use crate::hir::nodes::{CallNode, ExprNode, StarredNode};
use crate::hir::resolve::projection::ContainerKind;
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // Call a first-party function with starred arguments or `**` unpacking.
    // The arguments run in order, and the ones the source does not match to
    // a parameter merge in the order of `steps`. They bind when the call
    // runs. With `overrides`, the method can belong to a class
    // that the object does not have, whose parameters take other types.
    pub(super) fn invoke_unpacking(
        &mut self,
        call: CallNode<'_>,
        mut sig: Signature,
        (bound, given): &Binding,
        receiver: &Receiver,
        overrides: bool,
    ) -> Result<Typed> {
        let mut statements = Sequence::default();
        let mut arguments = self.capture_arguments(&mut sig, call.start())?;
        let captured = sig.captures.len() + receiver.count();
        if let Receiver::This(value) = receiver {
            arguments[captured - 1] = Some((call.start(), value.clone()));
        }
        if let Receiver::Object(object, value) = receiver {
            let value = self.receiver(&sig, *object, value.clone())?;
            let value = statements.hold_operand(self.stable(object.as_ast()), "receiver", value);
            arguments[captured - 1] = Some((object.start(), value));
        }
        let mut reachable = vec![true; sig.params.len()];
        let mut sources = vec![None; sig.params.len()];
        let qualname = classes::original(&sig.name);
        let function = format!("{}.{qualname}()", self.program.modules[sig.module].name);
        statements.run(quote!(let mut rest = rt::arguments::Arguments::new(#function);));
        let mut items = Items::default();
        let mut passed = Vec::new();
        for step in steps(call, &sig, bound) {
            let Step::Pass(index, arg) = step else {
                statements.run(self.gather(step, &mut items)?.into_iter().collect());
                continue;
            };
            sources[index] = Some(arg);
            if analysis::unreachable(&self.model, arg.range()) {
                reachable[index] = false;
                let value = (quote!(unreachable!()), sig.params[index]);
                arguments[index] = Some((arg.start(), value));
                continue;
            }
            let (setup, value) = self.argument(&sig, index, arg)?;
            statements.run(setup);
            let mut value =
                statements.hold_operand(self.stable(arg.as_ast()), &format!("a{index}"), value);
            if let &Receiver::New(class) = receiver {
                passed.extend(self.kept(call, class, arg, &value)?);
            }
            if overrides {
                value = expr::specialized(value, RustType::Value, sig.params[index]);
            }
            arguments[index] = Some((arg.start(), value));
        }
        if overrides {
            items = Items::default();
        }
        // The object exists even when its `__init__` cannot take the arguments.
        if let &Receiver::New(class) = receiver {
            statements.run(created(class));
            statements.run(self.created_with(class, &passed, true));
        }
        statements.run(bind_unpacked(call, &sig, bound, given, captured));
        for index in captured..sig.params.len() {
            if arguments[index].is_some() {
                continue;
            }
            let slot = index - sig.captures.len() + usize::from(sig.class_parameter.is_some());
            let slot = Literal::usize_unsuffixed(slot);
            let item = match &sig.names[index] {
                Some((_, Kind::PositionalOnly)) => items.positional,
                Some((_, Kind::KeywordOnly)) => items.keyword,
                Some((_, Kind::Positional)) => join(items.positional, items.keyword),
                _ => None,
            };
            let value = if sig.defaults[index].is_some() {
                self.unpacked_or_default(call, &sig, index, &slot, item, overrides)?
            } else {
                unpacked(
                    call,
                    quote!(bound.required(#slot)),
                    &sig,
                    index,
                    item,
                    overrides,
                )?
            };
            arguments[index] = Some((call.start(), value));
        }
        let (code, ty) = if let &Receiver::New(class) = receiver {
            self.built(call, class, sig, arguments, &reachable, &sources)?
        } else {
            self.call_copy(sig, arguments, &reachable, &sources)?
        };
        Ok((statements.value(code), ty))
    }

    // Evaluate the arguments of a call to `name`, which takes none after the
    // first `leading`, and check that the ones it unpacks are empty. Return
    // `None` for a call that names an argument, which ty reports.
    pub(super) fn pass_nothing(
        &mut self,
        call: CallNode<'_>,
        name: &str,
        leading: usize,
    ) -> Result<Option<TokenStream>> {
        let args = call.args().skip(leading);
        let delayed = delayed(call);
        let mut steps = Vec::new();
        for arg in args {
            let Some(starred) = arg.as_starred() else {
                return Ok(None);
            };
            steps.push(if delayed.is_some() {
                Step::Iterate(starred)
            } else {
                Step::Extend(starred)
            });
        }
        for keyword in call.keywords() {
            if keyword.arg().is_some() {
                return Ok(None);
            }
            steps.push(Step::Unpack(keyword.value()));
        }
        steps.extend(delayed.map(|_| Step::Expand));
        let mut statements = Vec::new();
        for step in steps {
            statements.extend(self.gather(step, &mut Items::default())?);
        }
        let function = format!("{name}()");
        Ok(Some(quote!({
            let mut rest = rt::arguments::Arguments::new(#function);
            #(#statements)*
            rest.bind(#name, &[], &[], 0)?;
        })))
    }

    // Collect the arguments of a step that no parameter takes yet, which
    // `items` records the types of.
    pub(super) fn gather(&mut self, step: Step, items: &mut Items) -> Result<Vec<TokenStream>> {
        let held = |arg: ExprNode<'_>| format_ident!("v{}", arg.start().to_u32());
        let statement = match step {
            Step::Pass(..) => bail!("a passed argument has a parameter"),
            Step::Push(arg) => {
                let value = self.collected(arg)?;
                items.positional(self.ty(&arg)?);
                quote!(rest.push(#value);)
            }
            Step::Extend(starred) => {
                if let Some(item) = self.starred_item(starred.value())? {
                    items.positional(item);
                }
                let iterable = self.starred(&Operand::from_node(starred.value()))?;
                quote!(rest.extend(#iterable)?;)
            }
            Step::Iterate(starred) => {
                if let Some(item) = self.starred_item(starred.value())? {
                    items.positional(item);
                }
                let iterable = self.starred(&Operand::from_node(starred.value()))?;
                quote!(let starred = #iterable;)
            }
            Step::Expand => quote!(rest.extend(starred)?;),
            Step::Hold(arg) => {
                let value = self.collected(arg)?;
                items.keyword(self.ty(&arg)?);
                let temporary = held(arg);
                quote!(let #temporary = #value;)
            }
            Step::Named(named) => {
                let merged = named.into_iter().map(|(name, arg)| {
                    if let Some(temporary) = arg.map(held) {
                        quote!(rest.keyword(#name, #temporary)?;)
                    } else {
                        quote!(rest.named(&[#name])?;)
                    }
                });
                return Ok(merged.collect());
            }
            Step::Unpack(mapping) => {
                let merge = self.string_mapping(mapping)?;
                // ty checks the values of `P.kwargs` one by one.
                let forwarded = self.resolve().is_param_spec_attribute(mapping);
                if !forwarded && self.ty(&mapping)? == RustType::Dict {
                    items.keyword(self.mutable_item_type(mapping.as_ast(), RustType::Dict)?);
                }
                merge
            }
        };
        Ok(vec![statement])
    }

    // Merge the mapping that `**` unpacks into `rest`. CPython checks its keys
    // only once the call runs.
    pub(super) fn string_mapping(&mut self, mapping: ExprNode<'_>) -> Result<TokenStream> {
        if self.ty(&mapping)? == RustType::Dict
            && !matches!(self.dict_key_type(mapping.as_ast()), Ok(RustType::String))
        {
            return Err(Unsupported::operation(
                &mapping,
                "`**` unpacking a mapping whose keys are not proven to be `str`",
            ));
        }
        self.merge_mapping(&Operand::from_node(mapping))
    }

    // The type of the items that a starred argument passes, or `None` for a
    // tuple, whose items ty checks one by one, and for an object, whose methods
    // return items of the type that ty checks.
    fn starred_item(&self, iterable: ExprNode<'_>) -> Result<Option<RustType>> {
        let class = match self.ty(&iterable)? {
            RustType::Tuple | RustType::Object(_) | RustType::Union(_) => return Ok(None),
            RustType::String => return Ok(Some(RustType::String)),
            RustType::Bytes | RustType::Range => return Ok(Some(RustType::Int)),
            RustType::List => ContainerKind::List,
            RustType::Dict => ContainerKind::Dict,
            RustType::Set => ContainerKind::Set,
            RustType::FrozenSet => ContainerKind::FrozenSet,
            _ => return Ok(Some(RustType::Value)),
        };
        self.type_argument(iterable.as_ast(), class, 0).map(Some)
    }

    // The value that binding gives parameter `index` in `slot`, or else its
    // default.
    fn unpacked_or_default(
        &mut self,
        call: CallNode<'_>,
        sig: &Signature,
        index: usize,
        slot: &Literal,
        item: Option<RustType>,
        overrides: bool,
    ) -> Result<Typed> {
        let default = self.fallback(sig, index, call.start())?;
        let unpacked = unpacked(call, quote!(value), sig, index, item, overrides)?;
        // An iterable takes every default, but joins no other type.
        let ty = match unpacked.1 {
            RustType::Iterable => RustType::Iterable,
            found => found.join(default.1),
        };
        let unpacked = self.converted(unpacked, ty, call.start())?;
        let default = self.converted(default, ty, call.start())?;
        Ok((
            quote!(match bound.take(#slot) { Some(value) => #unpacked, None => #default }),
            ty,
        ))
    }
}

// Report whether a call unpacks an iterable or a mapping.
pub(super) fn unpacks(call: CallNode<'_>) -> bool {
    call.args().any(ExprNode::is_starred) || call.keywords().any(|keyword| keyword.arg().is_none())
}

// Bind the arguments that the source does not match to a parameter. `given`
// tells which parameters the call passes, the first `captured` of them
// before its arguments.
fn bind_unpacked(
    call: CallNode<'_>,
    sig: &Signature,
    bound: &Bound,
    given: &[bool],
    captured: usize,
) -> TokenStream {
    let class = sig.class_parameter.as_ref();
    let first = sig.captures.len();
    let named = sig.names[first..]
        .iter()
        .map(|name| name.as_ref().expect("only captures are unnamed"));
    let defaults = sig.defaults[first..].iter().map(Option::as_ref);
    let parameters = class
        .map(|class| (class, None))
        .into_iter()
        .chain(named.clone().zip(defaults))
        .map(|((name, kind), default)| bound_parameter(name, *kind, default.is_some()));
    let passed = class.map(|_| true).into_iter().chain(
        named
            .zip(&given[first..])
            .map(|((_, kind), &given)| given && !matches!(kind, Kind::Variadic | Kind::Keywords)),
    );
    let leading = bound
        .iter()
        .take(leading(call))
        .filter(|&&(index, _)| index < sig.positions())
        .count()
        + (captured - first)
        + usize::from(class.is_some());
    let leading = Literal::usize_unsuffixed(leading);
    let qualname = classes::original(&sig.name);
    quote! {
        let mut bound =
            rest.bind(#qualname, &[#(#parameters),*], &[#(#passed),*], #leading)?;
    }
}

// Describe a parameter to the runtime, which binds arguments to it.
pub(super) fn bound_parameter(name: &str, kind: Kind, default: bool) -> TokenStream {
    let (kind, collects) = match kind {
        Kind::PositionalOnly => (quote!(PositionalOnly), false),
        Kind::Positional => (quote!(Positional), false),
        Kind::KeywordOnly => (quote!(KeywordOnly), false),
        Kind::Variadic => (quote!(Variadic), true),
        Kind::Keywords => (quote!(Keywords), true),
    };
    let required = !default && !collects;
    quote!(rt::arguments::Parameter::new(#name, rt::arguments::Kind::#kind, #required))
}

// The number of positional arguments before the first starred one.
fn leading(call: CallNode<'_>) -> usize {
    call.args()
        .position(ExprNode::is_starred)
        .unwrap_or_else(|| call.args().count())
}

// The types of the unpacked values that a call passes by position and by
// name, or `None` where ty proves the type of each value.
#[derive(Default)]
pub(super) struct Items {
    positional: Option<RustType>,
    keyword: Option<RustType>,
}

impl Items {
    fn positional(&mut self, ty: RustType) {
        self.positional = join(self.positional, Some(ty));
    }

    fn keyword(&mut self, ty: RustType) {
        self.keyword = join(self.keyword, Some(ty));
    }
}

fn join(a: Option<RustType>, b: Option<RustType>) -> Option<RustType> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.join(b)),
        (a, b) => a.or(b),
    }
}

// Read `value`, one of the unpacked values with the type `item`, as the type
// of parameter `index` of `sig`.
fn unpacked(
    call: CallNode<'_>,
    value: TokenStream,
    sig: &Signature,
    index: usize,
    item: Option<RustType>,
    overrides: bool,
) -> Result<Typed> {
    let target = held(sig.params[index]);
    match item {
        Some(item) => Consumption::Typed.project(&call, value, target, item),
        None if overrides => {
            let admitted = sig
                .annotated
                .get(index)
                .and_then(|(_, admitted)| admitted.as_ref());
            expr::conforming(value, target, admitted)
        }
        None => expr::unbox(value, target),
    }
}

// A step of a call that unpacks arguments.
pub(super) enum Step<'c> {
    // Pass an argument to the parameter at an index.
    Pass(usize, ExprNode<'c>),
    // Add a positional argument with no known parameter.
    Push(ExprNode<'c>),
    // Add the items of a starred argument.
    Extend(StarredNode<'c>),
    // Evaluate the starred argument that `delayed` returns.
    Iterate(StarredNode<'c>),
    // Add the items of that argument.
    Expand,
    // Evaluate a keyword argument for `**kwargs`.
    Hold(ExprNode<'c>),
    // Merge the names of a run of keyword arguments, with the values that
    // `**kwargs` receives.
    Named(Vec<(&'c str, Option<ExprNode<'c>>)>),
    // Merge the entries of a mapping.
    Unpack(ExprNode<'c>),
}

// The starred argument whose items `CPython` reads only when the call runs,
// after it evaluates the keywords: one that is the only positional argument.
pub(super) fn delayed(call: CallNode<'_>) -> Option<StarredNode<'_>> {
    call.has_keywords()
        .then(|| call.single_starred_arg())
        .flatten()
}

// The steps of a call that unpacks arguments, in the order `CPython` takes
// them: the positional arguments, then the keywords, merging each run of
// named keywords when a mapping or the end follows it, then the items of a
// `delayed` argument.
pub(super) fn steps<'c>(call: CallNode<'c>, sig: &Signature, bound: &Bound<'c>) -> Vec<Step<'c>> {
    let leading = leading(call);
    let delayed = delayed(call);
    let mut steps: Vec<Step> = bound[..leading]
        .iter()
        .map(|&(index, arg)| match sig.names[index] {
            Some((_, Kind::Variadic)) => Step::Push(arg),
            _ => Step::Pass(index, arg),
        })
        .chain(call.args_from(leading).map(|arg| match arg.as_starred() {
            Some(starred) if delayed.is_some() => Step::Iterate(starred),
            Some(starred) => Step::Extend(starred),
            None => Step::Push(arg),
        }))
        .collect();
    let mut named = Vec::new();
    let mut keywords = bound[leading..].iter();
    for keyword in call.keywords() {
        if let Some(name) = keyword.arg() {
            let &(index, arg) = keywords.next().expect("each named keyword is bound");
            let held = matches!(sig.names[index], Some((_, Kind::Keywords)));
            steps.push(if held {
                Step::Hold(arg)
            } else {
                Step::Pass(index, arg)
            });
            named.push((name, held.then_some(arg)));
        } else {
            steps.push(Step::Named(mem::take(&mut named)));
            steps.push(Step::Unpack(keyword.value()));
        }
    }
    steps.push(Step::Named(named));
    steps.extend(delayed.map(|_| Step::Expand));
    steps
}
