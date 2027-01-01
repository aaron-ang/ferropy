//! Call the method that the class of an object selects.

use anyhow::{Result, anyhow};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_text_size::{Ranged, TextSize};

use super::invocation::{Binding, Bound, Receiver, collect, keyword_item};
use super::sequence::Sequence;
use super::unpacking::{Items, Step, steps, unpacks};
use super::{
    Emitter, Mismatch, Signature, Unsupported, class_values, classes,
    expr::{self, Typed},
    state::Kind,
    stmt,
};
use crate::analysis;
use crate::hir::nodes::{CallNode, ExprNode, KeywordNode};
use crate::rust_type::{Receivers, RustType};

impl Emitter<'_, '_> {
    // Emit `emit` for each class that `selector` can find through `value`, an
    // object or a class, given the class and the handle of the object.
    pub(super) fn select(
        &mut self,
        at: TextSize,
        value: &TokenStream,
        selector: Selector,
        mut emit: impl FnMut(&mut Self, usize, TokenStream) -> Result<Typed>,
    ) -> Result<Typed> {
        let classes = match selector {
            Selector::Object(receivers) => return self.dispatch(at, value, receivers, emit),
            Selector::Class(classes) => classes,
        };
        let mut arms = Vec::new();
        for &class in classes {
            arms.push((class, emit(self, class, TokenStream::new())?));
        }
        let ty = arms
            .iter()
            .map(|(_, (_, ty))| *ty)
            .reduce(RustType::join)
            .expect("a value holds a class");
        let mut statements = Sequence::default();
        statements.bind("class", value.clone());
        let mut chain = TokenStream::new();
        for (class, arm) in arms {
            let class = class_values::program_class(class);
            let arm = stmt::ungroup(self.converted(arm, ty, at)?);
            chain.extend(quote!(if class == #class { #arm } else));
        }
        let mismatch = expr::mismatch();
        Ok((statements.value(quote!(#chain { #mismatch })), ty))
    }

    // Bind the arguments to the parameters of every method in `targets`, the
    // one at `general` among them. Each method binds with its own `passed`.
    // The binding is `None` for a class that fixes a `ParamSpec` to parameters
    // that the call does not match, which the object has only where its type
    // is `Base[...]`. Return `None` where the gate rejected a class that gives
    // the methods of its bases different parameters.
    fn bind_targets<'c>(
        &self,
        call: CallNode<'c>,
        targets: &[Callee],
        name: &str,
        general: usize,
    ) -> Result<Option<Vec<Option<Binding<'c>>>>> {
        let collects = targets[general].sig.variadic(Kind::Variadic).is_some();
        let mut bindings = Vec::new();
        for (position, target) in targets.iter().enumerate() {
            let captured = usize::from(target.passed == Passed::Bound);
            match self.bind_arguments(call, &target.sig, name, captured) {
                Ok(binding) => bindings.push(Some(binding)),
                Err(error) if !error.is::<Mismatch>() => return Err(error),
                Err(_) if self.shared.rejected() => return Ok(None),
                // ty checks the call against the method at `general` alone.
                Err(_) if position != general && names_receiver(call, target) => {
                    return Err(Unsupported::operation(
                        &call,
                        format!(
                            "a keyword that names the first parameter of an override of `{name}`"
                        ),
                    ));
                }
                Err(_) if collects && position != general => bindings.push(None),
                Err(error) => return Err(error),
            }
        }
        Ok(Some(bindings))
    }

    // Call the method in `targets` for the class of `object`, which code
    // passes as the first argument when a target is explicit.
    pub(super) fn invoke_dispatched(
        &mut self,
        call: CallNode<'_>,
        name: &str,
        object: (ExprNode<'_>, (TokenStream, Selector)),
        targets: &[Callee],
    ) -> Result<Typed> {
        // One `await` takes the results of the bodies of all the methods or a
        // coroutine of each.
        if self.awaiting.is_some() && targets.iter().any(|target| target.sig.coroutine.is_none()) {
            return self.unawaited(|scope| scope.invoke_dispatched(call, name, object, targets));
        }
        let (object, (value, selector)) = object;
        let general = general_position(targets, selector);
        let Some(bindings) = self.bind_targets(call, targets, name, general)? else {
            return Ok((quote!(unreachable!()), targets[0].sig.returns));
        };
        let mut statements = Sequence::default();
        let object = statements.hold_code(self.stable(object.as_ast()), "object", value);
        if unpacks(call) {
            let (code, ty) =
                self.unpack_dispatched(call, (&object, selector), targets, &bindings)?;
            return Ok((statements.value(code), ty));
        }
        let given = usize::from(targets[general].passed == Passed::Explicit);
        let values =
            self.argument_values(targets, &bindings, general, name, given, &mut statements)?;
        let (code, ty) = self.select(
            call.start(),
            &object,
            selector,
            |scope, concrete, object| {
                let position = target_position(targets, concrete);
                let target = &targets[position];
                let sig = target.sig.clone();
                let Some((bound, given)) = &bindings[position] else {
                    return Ok(refused(targets[general].sig.returns));
                };
                let mut arguments = vec![None; sig.params.len()];
                let mut reachable = vec![true; sig.params.len()];
                let mut sources = vec![None; sig.params.len()];
                if target.passed != Passed::Unused {
                    let object_ty = scope.program.classes.exact(concrete);
                    let object = if sig.borrowed[0] && sig.params[0] == object_ty {
                        object
                    } else {
                        quote!(#object.clone())
                    };
                    let object = (object, object_ty);
                    arguments[0] = Some((call.start(), object));
                }
                let (mut positional, mut keywords) = (Vec::new(), Vec::new());
                for (general_index, arg, runs, value) in &values {
                    let index = parameter_of(bound, *arg)?;
                    let value = value.clone();
                    match sig.collects(index) {
                        Some(Kind::Variadic) => {
                            positional.push(expr::boxed(value));
                            continue;
                        }
                        Some(_) => {
                            keywords.push(keyword_item(call, *arg, &expr::boxed(value)));
                            continue;
                        }
                        None => {}
                    }
                    let general = targets[general].sig.taken(*general_index);
                    let value = match runs {
                        true => override_argument(&sig, index, value, general, arg)?,
                        false => (value.0, sig.params[index]),
                    };
                    reachable[index] = *runs;
                    sources[index] = Some(*arg);
                    arguments[index] = Some((arg.start(), value));
                }
                collect(&sig, call.start(), &positional, &keywords, &mut arguments);
                for (index, given) in given.iter().enumerate() {
                    if !given && sig.defaults[index].is_some() {
                        arguments[index] =
                            Some((call.start(), scope.fallback(&sig, index, call.start())?));
                    }
                }
                scope.call_copy(sig, arguments, &reachable, &sources)
            },
        )?;
        Ok((statements.value(code), ty))
    }

    // The arguments of the general method's call that follow the explicit
    // object, each with its parameter there, whether the methods take its
    // value, and the value.
    fn argument_values<'c>(
        &mut self,
        targets: &[Callee],
        bindings: &[Option<Binding<'c>>],
        general: usize,
        name: &str,
        given: usize,
        statements: &mut Sequence,
    ) -> Result<Vec<(usize, ExprNode<'c>, bool, Typed)>> {
        let general_bound = &bound_arguments(bindings, general)?.0;
        // Each argument with its parameter in the general method, and its value.
        let mut values = Vec::new();
        for (position, &(index, arg)) in general_bound.iter().enumerate().skip(given) {
            if analysis::unreachable(&self.model, arg.range()) {
                values.push((index, arg, false, (quote!(unreachable!()), RustType::None)));
                continue;
            }
            let Some(sig) = shared_parameter(targets, bindings, general, (index, arg), name)?
            else {
                // The methods take the argument as different types, so it has
                // its own type, which each method converts.
                let (code, ty) = self.expr(arg.as_ast())?;
                let value = (statements.bind(&format!("a{position}"), code), ty);
                values.push((index, arg, true, value));
                continue;
            };
            let (setup, value) = self.argument(&sig, index, arg)?;
            statements.run(setup);
            let value =
                statements.hold_operand(self.stable(arg.as_ast()), &format!("a{position}"), value);
            values.push((index, arg, true, value));
        }
        Ok(values)
    }

    // Call the method in `targets` for the class of `object` with arguments
    // that the call unpacks, which run in the arm for that class.
    fn unpack_dispatched(
        &mut self,
        call: CallNode<'_>,
        (object, selector): (&TokenStream, Selector),
        targets: &[Callee],
        bindings: &[Option<Binding>],
    ) -> Result<Typed> {
        if targets
            .iter()
            .any(|target| target.passed == Passed::Explicit)
        {
            return Err(Unsupported::operation(
                &call,
                "argument unpacking after an explicit object in a call that can run several methods",
            ));
        }
        let general_position = general_position(targets, selector);
        let general_bound = &bound_arguments(bindings, general_position)?.0;
        let general = &targets[general_position].sig;
        let collects = general.variadic(Kind::Variadic).is_some();
        self.select(call.start(), object, selector, |scope, concrete, object| {
            let position = target_position(targets, concrete);
            let target = &targets[position];
            let sig = target.sig.clone();
            let Some(binding) = &bindings[position] else {
                return scope.refuse_unpacked(call, general, general_bound);
            };
            let receiver = if target.passed == Passed::Unused {
                Receiver::None
            } else {
                let object_ty = scope.program.classes.exact(concrete);
                let object = if sig.borrowed[0] && sig.params[0] == object_ty {
                    object
                } else {
                    quote!(#object.clone())
                };
                Receiver::This((object, object_ty))
            };
            scope.invoke_unpacking(call, sig, binding, &receiver, collects)
        })
    }

    // Evaluate the arguments of a call that the method of the object's class
    // does not take, and raise `TypeError`. `bound` binds them to `sig`, the
    // method that ty checks the call against.
    fn refuse_unpacked(
        &mut self,
        call: CallNode<'_>,
        sig: &Signature,
        bound: &Bound,
    ) -> Result<Typed> {
        let function = classes::original(&sig.name);
        let mut statements = Vec::new();
        for step in steps(call, sig, bound) {
            if let Step::Pass(_, arg) = step {
                let (code, _) = self.expr(arg.as_ast())?;
                statements.push(quote!(let _ = #code;));
            } else {
                statements.extend(self.gather(step, &mut Items::default())?);
            }
        }
        let (error, ty) = refused(sig.returns);
        Ok((
            quote!(({
                let mut rest = rt::arguments::Arguments::new(#function);
                #(#statements)*
                #error
            })),
            ty,
        ))
    }
}

// What selects the method that a call runs.
#[derive(Clone, Copy)]
pub(super) enum Selector<'a> {
    // The class of an object.
    Object(Receivers),
    // A class that a value holds, one of these.
    Class(&'a [usize]),
}

// A method that a call of an object can run: the class whose object it binds,
// its signature, and how the call passes the object to it.
pub(super) struct Callee {
    pub(super) class: usize,
    pub(super) sig: Signature,
    pub(super) passed: Passed,
}

// How a call passes the object to the method that it calls.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Passed {
    // The object is the method's first argument, bound by the call.
    Bound,
    // The call passes the object as its first argument.
    Explicit,
    // The method takes no object.
    Unused,
}

// Report whether a keyword of `call` names the parameter of `target` that takes
// the object or its class, which already has a value.
fn names_receiver(call: CallNode<'_>, target: &Callee) -> bool {
    let first = match target.passed {
        Passed::Bound => target.sig.names.first().and_then(Option::as_ref),
        Passed::Explicit | Passed::Unused => target.sig.class_parameter.as_ref(),
    };
    let Some((first, Kind::Positional)) = first else {
        return false;
    };
    let mut names = call.keywords().filter_map(KeywordNode::arg);
    names.any(|name| name == first.as_str())
}

// Raise the `TypeError` of a call whose arguments do not fit, in place of a
// result of type `ty`.
fn refused(ty: RustType) -> Typed {
    (quote!(Err::<#ty, _>(rt::Exception::MISMATCH)?), ty)
}

// The target whose parameters bind the arguments of a call: that of the class
// of an object, or of the first class of a union or a held class, which ty
// checks the call against.
fn general_position(targets: &[Callee], selector: Selector) -> usize {
    let class = match selector {
        Selector::Object(Receivers::Class(class)) => class.index,
        Selector::Object(Receivers::Union(union)) => union.members[0].index,
        Selector::Class(classes) => classes[0],
    };
    target_position(targets, class)
}

fn target_position(targets: &[Callee], class: usize) -> usize {
    let position = targets.iter().position(|target| target.class == class);
    position.expect("every class of the object has a target")
}

fn bound_arguments<'a, 'c>(
    bindings: &'a [Option<Binding<'c>>],
    general: usize,
) -> Result<&'a Binding<'c>> {
    bindings[general]
        .as_ref()
        .ok_or_else(|| anyhow!("a call does not match its own method"))
}

// The parameter of a method that binds `arg`, in a binding of that method.
fn parameter_of(bound: &Bound, arg: ExprNode<'_>) -> Result<usize> {
    bound
        .iter()
        .find(|(_, bound)| bound.range() == arg.range())
        .map(|&(index, _)| index)
        .ok_or_else(|| anyhow!("an argument of a call binds to no parameter of a method"))
}

// The signature that evaluates the argument `arg`, bound to the parameter at
// `index` of the general method, when every method in `targets` takes it as
// the same type in the same way. Return `None` when the methods take it
// differently, so each one converts the value of the argument.
fn shared_parameter(
    targets: &[Callee],
    bindings: &[Option<Binding>],
    general: usize,
    (index, arg): (usize, ExprNode<'_>),
    name: &str,
) -> Result<Option<Signature>> {
    let mut params = Vec::new();
    for (target, binding) in targets.iter().zip(bindings) {
        let Some((bound, _)) = binding else { continue };
        let position = parameter_of(bound, arg)?;
        let borrowed = target.sig.collects(position).is_none() && target.sig.borrowed[position];
        params.push((target.sig.taken(position), borrowed));
    }
    let Some(&(first, first_borrowed)) = params.first() else {
        return Err(anyhow!("an argument of a call binds to no method"));
    };
    let special = |ty| matches!(ty, RustType::Callable(_) | RustType::Iterable);
    let differs = params
        .iter()
        .any(|&(ty, borrowed)| ty != first || borrowed != first_borrowed);
    // The signature's name also gives the class.
    let name = name.rsplit('.').next().unwrap_or(name);
    if differs
        && params
            .iter()
            .any(|&(ty, _)| ty != first && (special(ty) || special(first)))
    {
        return Err(Unsupported::operation(
            &arg,
            format!("argument that methods named `{name}` take as different types"),
        ));
    }
    if differs {
        return Ok(None);
    }
    let mut sig = targets[general].sig.clone();
    sig.borrowed[index] = first_borrowed;
    sig.params[index] = first;
    Ok(Some(sig))
}

// Convert an argument to the parameter at `index` of an override, `sig`, where
// the overridden method takes `general`. ty lets an argument be wider than a
// parameter typed `Self`, which this rejects. An object never has a class
// whose type variables do not fit, so those need no check.
pub(super) fn override_argument(
    sig: &Signature,
    index: usize,
    value: Typed,
    general: RustType,
    at: &impl Ranged,
) -> Result<Typed> {
    let target = sig.params[index];
    if general != RustType::Value && expr::casts(value.1, target) {
        return Err(Unsupported::operation(
            at,
            format!(
                "code that can call `{}` with a type that it does not accept",
                classes::original(&sig.name)
            ),
        ));
    }
    Ok(expr::specialized(value, general, target))
}

#[cfg(test)]
mod tests;
