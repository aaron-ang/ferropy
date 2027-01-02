//! Call the program's functions with the arguments that the source gives.

use std::mem;

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;

use super::functions::{boundary, held};
use super::operands::Operand;
use super::sequence::Sequence;
use super::unpacking::unpacks;
use super::{
    Emitter, Mismatch, Signature, Unsupported, classes, coroutines,
    expr::{self, Typed},
    state::Kind,
};
use ferropy_hir::rust_type::RustType;
use ferropy_hir::span::{Offset, Spanned};
use ferropy_hir::syntax::{CallNode, ExprNode, KeywordNode};

struct BoundKeywords<'k> {
    bound: Vec<(usize, ExprNode<'k>)>,
    given: Vec<bool>,
}

impl Emitter<'_> {
    // The parameter each argument binds, in the order Python evaluates the
    // arguments, and which parameters the call gives. The first `captured`
    // parameters take no argument, and the positional arguments from the
    // first starred one on have no known parameter.
    pub(super) fn bind_arguments<'c>(
        &self,
        call: CallNode<'c>,
        sig: &Signature,
        name: &str,
        captured: usize,
    ) -> Result<(Bound<'c>, Vec<bool>)> {
        let invalid = || {
            Mismatch::error(format!(
                "{}: invalid call to {name}",
                self.location(call.start())
            ))
        };
        let positions = sig.positions().max(captured);
        let variadic = sig.variadic(Kind::Variadic);
        let keywords = sig.variadic(Kind::Keywords);
        let mut bound = Vec::with_capacity(call.arg_count());
        let leading = call.args();
        for (index, arg) in (captured..).zip(leading.take_while(|arg| !arg.is_starred())) {
            let index = if index < positions {
                index
            } else {
                variadic.ok_or_else(invalid)?
            };
            bound.push((index, arg));
        }
        for keyword in call.keywords() {
            let Some(arg) = keyword.arg() else {
                continue;
            };
            // The class that a class method takes already has a value.
            if matches!(&sig.class_parameter, Some((name, Kind::Positional)) if name == arg) {
                return Err(invalid());
            }
            let index = sig.keyword(arg).or(keywords).ok_or_else(invalid)?;
            bound.push((index, keyword.value()));
        }
        let mut given = vec![false; sig.params.len()];
        given[..captured].fill(true);
        for &(index, _) in &bound {
            let again = mem::replace(&mut given[index], true);
            if again && Some(index) != variadic && Some(index) != keywords {
                return Err(invalid());
            }
        }
        // An unpacked argument can pass any parameter, which binding checks
        // when the call runs.
        if !unpacks(call)
            && given
                .iter()
                .zip(&sig.defaults)
                .zip(&sig.names)
                .any(|((given, default), name)| {
                    let collects = matches!(name, Some((_, Kind::Variadic | Kind::Keywords)));
                    !given && default.is_none() && !collects
                })
        {
            return Err(invalid());
        }
        Ok((bound, given))
    }

    // Call a first-party function, filling in defaults for missing arguments.
    pub(super) fn invoke(
        &mut self,
        call: CallNode<'_>,
        sig: Signature,
        name: &str,
    ) -> Result<Typed> {
        self.invoke_on(call, sig, name, &Receiver::None)
    }

    fn bind_keyword_arguments<'k>(
        &self,
        start: Offset,
        keywords_in: &[KeywordNode<'k>],
        sig: &Signature,
        name: &str,
        captured: usize,
    ) -> Result<BoundKeywords<'k>> {
        let invalid =
            || Mismatch::error(format!("{}: invalid call to {name}", self.location(start)));
        let keywords_param = sig.variadic(Kind::Keywords);
        let mut bound = Vec::with_capacity(keywords_in.len());
        for &keyword in keywords_in {
            let Some(arg) = keyword.arg() else {
                return Err(invalid());
            };
            if matches!(&sig.class_parameter, Some((param, Kind::Positional)) if param == arg) {
                return Err(invalid());
            }
            let index = sig.keyword(arg).or(keywords_param).ok_or_else(invalid)?;
            bound.push((index, keyword.value()));
        }
        let mut given = vec![false; sig.params.len()];
        given[..captured].fill(true);
        for &(index, _) in &bound {
            let again = mem::replace(&mut given[index], true);
            if again && Some(index) != keywords_param {
                return Err(invalid());
            }
        }
        for (index, &was_given) in given.iter().enumerate() {
            if !was_given
                && sig.defaults[index].is_none()
                && !matches!(sig.names[index], Some((_, Kind::Variadic | Kind::Keywords)))
            {
                return Err(invalid());
            }
        }
        Ok(BoundKeywords { bound, given })
    }

    // Call a function with keyword arguments only (e.g. `__init_subclass__`).
    pub(super) fn invoke_keywords(
        &mut self,
        start: Offset,
        keywords_in: &[KeywordNode<'_>],
        mut sig: Signature,
        name: &str,
        receiver: &Receiver,
    ) -> Result<Typed> {
        let captured = sig.captures.len() + receiver.count();
        let BoundKeywords { bound, given } =
            self.bind_keyword_arguments(start, keywords_in, &sig, name, captured)?;
        let mut temporaries = Sequence::default();
        let mut arguments = self.capture_arguments(&mut sig, start)?;
        let mut reachable = vec![true; sig.params.len()];
        let mut sources = vec![None; sig.params.len()];
        let mut emitted = Vec::new();
        let mut keywords = Vec::new();
        for &(index, arg) in &bound {
            if let Some((_, Kind::Keywords)) = sig.names[index] {
                let value = (self.collected(arg)?, RustType::Value);
                emitted.push((index, arg, TokenStream::new(), value));
                continue;
            }
            sources[index] = Some(arg);
            if self.resolve().is_unreachable(arg.range()) {
                reachable[index] = false;
                arguments[index] = Some((arg.start(), (quote!(unreachable!()), sig.params[index])));
                continue;
            }
            let (setup, value) = self.argument(&sig, index, arg)?;
            emitted.push((index, arg, setup, value));
        }
        for (position, (index, arg, setup, mut value)) in emitted.into_iter().enumerate() {
            temporaries.run(setup);
            let kind = sig.names[index].as_ref().map(|&(_, kind)| kind);
            let temporary = match kind {
                Some(Kind::Variadic | Kind::Keywords) => format!("v{position}"),
                _ => format!("a{index}"),
            };
            value = temporaries.hold_operand(self.stable(arg), &temporary, value);
            let shared = matches!(kind, Some(Kind::Variadic | Kind::Keywords))
                || !sig.borrowed[index] && !matches!(sig.params[index], RustType::Callable(_));
            if matches!(receiver, Receiver::Statement(_))
                && self.classes.finalizes()
                && !self.stable(arg)
                && shared
            {
                let held = &value.0;
                value.0 = quote!(#held.clone());
            }
            if matches!(kind, Some(Kind::Keywords)) {
                let kw_name = keywords_in
                    .iter()
                    .find(|kw| kw.value().range() == arg.range())
                    .and_then(|kw| kw.arg())
                    .expect("a named keyword passes the argument");
                let v = &value.0;
                keywords.push(quote!((Value::Str(#kw_name.to_owned()), #v)));
            } else {
                arguments[index] = Some((arg.start(), value));
            }
        }
        if let Receiver::Statement(body) = receiver {
            temporaries.run(body.clone());
        }
        collect(&sig, start, &[], &keywords, &mut arguments);
        for (index, was_given) in given.iter().enumerate() {
            if !was_given && sig.defaults[index].is_some() {
                arguments[index] = Some((start, self.fallback(&sig, index, start)?));
            }
        }
        let (code, ty) = self.call_copy(sig, arguments, &reachable, &sources)?;
        if let Receiver::Statement(_) = receiver {
            return Ok((temporaries.block(quote!(#code;)), RustType::None));
        }
        Ok((temporaries.value(code), ty))
    }

    // Call a function with no arguments, as when `raise C` instantiates `C()`.
    pub(super) fn invoke_empty(
        &mut self,
        node: &impl Spanned,
        mut sig: Signature,
        name: &str,
        receiver: &Receiver,
    ) -> Result<Typed> {
        let captured = sig.captures.len() + receiver.count();
        for index in captured..sig.params.len() {
            if sig.defaults[index].is_none()
                && !matches!(sig.names[index], Some((_, Kind::Variadic | Kind::Keywords)))
            {
                let missing = sig.names[index]
                    .as_ref()
                    .map_or("argument", |(param, _)| param.as_str());
                return Err(Unsupported::operation(
                    node,
                    format!("calling `{name}` without required argument `{missing}`"),
                ));
            }
        }
        let mut temporaries = Sequence::default();
        let mut arguments = self.capture_arguments(&mut sig, node.start())?;
        let reachable = vec![true; sig.params.len()];
        let sources = vec![None; sig.params.len()];
        if let Receiver::This(value) = receiver {
            arguments[captured - 1] = Some((node.start(), value.clone()));
        }
        collect(&sig, node.start(), &[], &[], &mut arguments);
        for index in captured..sig.params.len() {
            if sig.defaults[index].is_some() {
                arguments[index] = Some((node.start(), self.fallback(&sig, index, node.start())?));
            }
        }
        if let &Receiver::New(class) = receiver {
            temporaries.run(created(class));
            temporaries.run(self.created_with(class, &[], false));
            let (code, object) = self.built(node, class, sig, arguments, &reachable, &sources)?;
            return Ok((temporaries.value(code), object));
        }
        let (code, ty) = self.call_copy(sig, arguments, &reachable, &sources)?;
        Ok((temporaries.value(code), ty))
    }

    // Call a function that takes `receiver` before the arguments.
    pub(super) fn invoke_on(
        &mut self,
        call: CallNode<'_>,
        sig: Signature,
        name: &str,
        receiver: &Receiver,
    ) -> Result<Typed> {
        self.invoke_bound(call, sig, name, receiver, false)
    }

    // Call a method that `super()` found. When `overrides` is set, the method
    // belongs to another class in a subclass's MRO than the one ty checked the
    // call against, so unpacked and dynamic arguments are checked at runtime.
    pub(super) fn invoke_super(
        &mut self,
        call: CallNode<'_>,
        sig: Signature,
        name: &str,
        receiver: &Receiver,
        overrides: bool,
    ) -> Result<Typed> {
        self.invoke_bound(call, sig, name, receiver, overrides)
    }

    fn invoke_bound(
        &mut self,
        call: CallNode<'_>,
        mut sig: Signature,
        name: &str,
        receiver: &Receiver,
        overrides: bool,
    ) -> Result<Typed> {
        let captured = sig.captures.len() + receiver.count();
        let binding = self.bind_arguments(call, &sig, name, captured)?;
        if unpacks(call) {
            return self.invoke_unpacking(call, sig, &binding, receiver, overrides);
        }
        let (bound, given) = binding;
        // Arguments that run out of parameter order go to temporaries first,
        // unless they are stable.
        let ordered = bound
            .iter()
            .filter(|(_, arg)| !self.stable(arg))
            .is_sorted_by_key(|&(index, _)| index);
        let mut temporaries = Sequence::default();
        let mut arguments = self.capture_arguments(&mut sig, call.start())?;
        let mut reachable = vec![true; sig.params.len()];
        let mut sources = vec![None; sig.params.len()];
        let mut emitted = Vec::new();
        let (mut positional, mut keywords) = (Vec::new(), Vec::new());
        let mut passed = Vec::new();
        match receiver {
            Receiver::Object(object, value) => {
                let value = self.receiver(&sig, *object, value.clone())?;
                emitted.push((captured - 1, *object, TokenStream::new(), value));
            }
            Receiver::This(value) => {
                arguments[captured - 1] = Some((call.start(), value.clone()));
            }
            Receiver::None | Receiver::New(_) | Receiver::Statement(_) => {}
        }
        for &(index, arg) in &bound {
            if let Some((_, Kind::Variadic | Kind::Keywords)) = sig.names[index] {
                let value = (self.collected(arg)?, RustType::Value);
                emitted.push((index, arg, TokenStream::new(), value));
                continue;
            }
            sources[index] = Some(arg);
            if self.resolve().is_unreachable(arg.range()) {
                reachable[index] = false;
                arguments[index] = Some((arg.start(), (quote!(unreachable!()), sig.params[index])));
                continue;
            }
            let (setup, mut value) = self.argument(&sig, index, arg)?;
            if overrides && value.1 == RustType::Value && sig.params[index] != RustType::Value {
                let admitted = sig.annotated.get(index).and_then(|(_, ok)| ok.as_ref());
                let code = value.0;
                value = expr::conforming(quote!(#code.clone()), held(sig.params[index]), admitted)?;
            }
            emitted.push((index, arg, setup, value));
        }
        // A function's setup runs where the code passes it, so the arguments
        // around it go to temporaries in order too.
        // An object exists only once its arguments have run.
        let staged = !ordered
            || matches!(receiver, Receiver::New(_) | Receiver::Statement(_))
            || emitted.iter().any(|(_, _, setup, _)| !setup.is_empty());
        for (position, (index, arg, setup, mut value)) in emitted.into_iter().enumerate() {
            temporaries.run(setup);
            let kind = sig.names[index].as_ref().map(|&(_, kind)| kind);
            if staged {
                let temporary = match kind {
                    Some(Kind::Variadic | Kind::Keywords) => format!("v{position}"),
                    _ => format!("a{index}"),
                };
                value = temporaries.hold_operand(self.stable(arg), &temporary, value);
            }
            // A class statement holds its arguments until the class exists, so the
            // hook that takes them cannot drop the last reference.
            let shared = matches!(kind, Some(Kind::Variadic | Kind::Keywords))
                || !sig.borrowed[index] && !matches!(sig.params[index], RustType::Callable(_));
            if matches!(receiver, Receiver::Statement(_))
                && self.classes.finalizes()
                && !self.stable(arg)
                && shared
            {
                let held = &value.0;
                value.0 = quote!(#held.clone());
            }
            if let &Receiver::New(class) = receiver {
                passed.extend(self.kept(call, class, arg, &value)?);
            }
            match kind {
                Some(Kind::Variadic) => positional.push(value.0),
                Some(Kind::Keywords) => keywords.push(keyword_item(call, arg, &value.0)),
                _ => arguments[index] = Some((arg.start(), value)),
            }
        }
        if let Receiver::Statement(body) = receiver {
            temporaries.run(body.clone());
        }
        collect(&sig, call.start(), &positional, &keywords, &mut arguments);
        for (index, given) in given.iter().enumerate() {
            if !given && sig.defaults[index].is_some() {
                arguments[index] = Some((call.start(), self.fallback(&sig, index, call.start())?));
            }
        }
        if let &Receiver::New(class) = receiver {
            temporaries.run(created(class));
            temporaries.run(self.created_with(class, &passed, false));
            let (code, object) = self.built(&call, class, sig, arguments, &reachable, &sources)?;
            return Ok((temporaries.value(code), object));
        }
        let (code, ty) = self.call_copy(sig, arguments, &reachable, &sources)?;
        if let Receiver::Statement(_) = receiver {
            // The result drops before the arguments.
            return Ok((temporaries.block(quote!(#code;)), RustType::None));
        }
        Ok((temporaries.value(code), ty))
    }

    // The object a method call passes first, which `value` borrows when a
    // local holds it.
    pub(super) fn receiver(
        &mut self,
        sig: &Signature,
        object: ExprNode<'_>,
        value: Typed,
    ) -> Result<Typed> {
        let first = sig.captures.len();
        if sig.borrowed[first] {
            if sig.params[first] == value.1 || !object.is_name() {
                Ok(value)
            } else {
                let (code, ty) = value;
                Ok((quote!(#code.clone()), ty))
            }
        } else if !object.is_name() {
            Ok(value)
        } else {
            self.expr(object)
        }
    }

    // A copy of the argument `arg` for the `args` of a new object of `class`,
    // if it is an exception that keeps the argument.
    pub(super) fn kept(
        &mut self,
        call: CallNode<'_>,
        class: usize,
        arg: ExprNode<'_>,
        (value, ty): &Typed,
    ) -> Result<Option<TokenStream>> {
        if self.classes.exceptions(class).is_empty()
            || !call.args().any(|other| other.range() == arg.range())
        {
            return Ok(None);
        }
        Ok(Some(if self.stable(arg) {
            self.boxed(arg)?
        } else {
            expr::boxed((quote!(#value.clone()), *ty))
        }))
    }

    // Pass the object of `class` that `created` holds to its `__init__`,
    // `sig`, before `arguments`.
    pub(super) fn built(
        &mut self,
        call: &impl Spanned,
        class: usize,
        sig: Signature,
        mut arguments: Vec<Option<(Offset, Typed)>>,
        reachable: &[bool],
        sources: &[Option<ExprNode<'_>>],
    ) -> Result<Typed> {
        let object = self.classes.exact(class);
        let first = sig.captures.len();
        let passed = if sig.borrowed[first] {
            quote!(object)
        } else {
            quote!(object.clone())
        };
        arguments[first] = Some((call.start(), (passed, object)));
        let (code, _) = self.call_copy(sig, arguments, reachable, sources)?;
        Ok((quote!(#code; object), object))
    }

    // Evaluate the argument for parameter `index`, after the statements
    // that must run first.
    pub(super) fn argument(
        &mut self,
        sig: &Signature,
        index: usize,
        arg: ExprNode<'_>,
    ) -> Result<(TokenStream, Typed)> {
        Ok(match sig.params[index] {
            RustType::Callable(callable) => {
                let (setup, function) = self.function_argument(arg, callable)?;
                (setup, (function, sig.params[index]))
            }
            RustType::Iterable => (TokenStream::new(), self.iterable(&Operand::from_node(arg))?),
            RustType::Function if matches!(self.ty(arg), Ok(RustType::Class)) => {
                let function = self.expected(arg, RustType::Function)?;
                (TokenStream::new(), (function, RustType::Function))
            }
            RustType::Function if self.builtin_function(arg) => {
                (TokenStream::new(), self.expr(arg)?)
            }
            // A value without a native representation cannot be passed to a type variable.
            _ if self.ty(arg).is_err() => return Err(unrepresented(&arg)),
            _ if sig.borrowed[index] => (TokenStream::new(), self.borrowed(arg)?),
            _ => (TokenStream::new(), self.expr(arg)?),
        })
    }

    // Evaluate an argument that the call collects or binds as a tagged value.
    pub(super) fn collected(&mut self, arg: ExprNode<'_>) -> Result<TokenStream> {
        if !self.resolve().is_unreachable(arg.range())
            && matches!(self.ty(arg), Err(_) | Ok(RustType::Iterable))
        {
            return Err(Unsupported::planned(
                &arg,
                "passing an `Iterable` to `*args`, to `**kwargs` or after a starred argument",
            ));
        }
        self.boxed(arg)
    }

    // Call the copy of `sig` that takes `arguments`, one for each parameter.
    // `sources` holds the expression of each argument that has one.
    pub(super) fn call_copy(
        &mut self,
        mut sig: Signature,
        arguments: Vec<Option<(Offset, Typed)>>,
        reachable: &[bool],
        sources: &[Option<ExprNode<'_>>],
    ) -> Result<Typed> {
        // Choose a copy before converting any argument. A later argument
        // can require the wide copy, which takes every parameter wide.
        let mut wide = false;
        for (index, argument) in arguments.iter().enumerate() {
            let (Some((_, (_, found))), true) = (argument, reachable[index]) else {
                continue;
            };
            let ty = sig.params[index];
            if *found == RustType::Function && held(ty) != ty {
                self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = *found);
                sig.params[index] = *found;
                continue;
            }
            let target = boundary(ty);
            if target != ty && ty.join(*found) != ty {
                if self.wide_body {
                    wide = true;
                } else {
                    self.update_signature(sig.module, &sig.name, |sig| sig.params[index] = target);
                    sig.params[index] = target;
                }
            }
        }
        if wide {
            // Wide library calls must not change the exact signature, even
            // for recursive calls or helpers emitted earlier in another module.
            if !sig.needs_wide {
                self.update_signature(sig.module, &sig.name, |sig| sig.needs_wide = true);
            }
            for ty in &mut sig.params {
                *ty = boundary(*ty);
            }
            sig.returns = boundary(sig.returns);
        }
        let mut values = Vec::with_capacity(sig.params.len());
        for (index, (argument, &ty)) in arguments.into_iter().zip(&sig.params).enumerate() {
            let (at, value) = argument.expect("every parameter has an argument or a default");
            let value = match sources.get(index).copied().flatten() {
                Some(arg)
                    if sig.borrowed[index]
                        && value.1 != ty
                        && arg
                            .as_name()
                            .is_some_and(|name| self.stored(name).is_some()) =>
                {
                    self.expr(arg)?
                }
                _ => value,
            };
            let value = self.converted(value, ty, at)?;
            values.push(value);
        }
        let id = sig.path(self.shared, self.module, wide);
        if let Some(coroutine) = &sig.coroutine {
            return Ok(self.call_async(&sig, coroutine, &id, &values));
        }
        let values = values.iter().zip(&sig.borrowed);
        let values = values.map(|(value, &borrowed)| coroutines::pass(value, borrowed));
        Ok((quote!(#id(#(#values),*)?), sig.returns))
    }
}

// What a call passes before its arguments.
pub(super) enum Receiver<'e> {
    None,
    // The object whose method the code calls, with its value.
    Object(ExprNode<'e>, Typed),
    // The object that the method being emitted runs for.
    This(Typed),
    // A new object of this class, which `__init__` receives.
    New(usize),
    // None: a class statement calls the function after these statements, its
    // body, which run once the arguments have.
    Statement(TokenStream),
}

impl Receiver<'_> {
    // How many parameters take what the call passes before its arguments.
    pub(super) fn count(&self) -> usize {
        match self {
            Self::None | Self::Statement(_) => 0,
            Self::Object(..) | Self::This(_) | Self::New(_) => 1,
        }
    }
}

pub(super) fn created(class: usize) -> TokenStream {
    let new = classes::new(class);
    quote!(let object = #new;)
}

// The name of the keyword argument with the value `arg`.
fn keyword_name<'c>(call: CallNode<'c>, arg: ExprNode<'_>) -> &'c str {
    call.keywords()
        .find(|keyword| keyword.value().range() == arg.range())
        .and_then(KeywordNode::arg)
        .expect("a named keyword passes the argument")
}

// The item that a keyword argument adds to `**kwargs`.
pub(super) fn keyword_item(
    call: CallNode<'_>,
    arg: ExprNode<'_>,
    value: &TokenStream,
) -> TokenStream {
    let name = keyword_name(call, arg);
    quote!((Value::Str(#name.to_owned()), #value))
}

// Pass `positional` and `keywords` to the parameters of `sig` that collect
// the arguments which no other parameter takes.
pub(super) fn collect(
    sig: &Signature,
    at: Offset,
    positional: &[TokenStream],
    keywords: &[TokenStream],
    arguments: &mut [Option<(Offset, Typed)>],
) {
    if let Some(index) = sig.variadic(Kind::Variadic) {
        let tuple = quote!(PyTuple::new(vec![#(#positional),*]));
        arguments[index] = Some((at, (tuple, RustType::Tuple)));
    }
    if let Some(index) = sig.variadic(Kind::Keywords) {
        let dict = quote!(PyDict::from_pairs(vec![#(#keywords),*])?);
        arguments[index] = Some((at, (dict, RustType::Dict)));
    }
}

// Arguments with the index of the parameter each binds.
pub(super) type Bound<'c> = Vec<(usize, ExprNode<'c>)>;

// The arguments that bind, and whether each parameter got one.
pub(super) type Binding<'c> = (Bound<'c>, Vec<bool>);

// Reject the value that `at` passes for a type variable.
pub(super) fn unrepresented(at: &impl Spanned) -> anyhow::Error {
    Unsupported::operation(at, "type variable or `object` that stands for a class")
}
