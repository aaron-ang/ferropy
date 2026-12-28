//! Call the method that the class of an object selects.

use anyhow::{Result, anyhow};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall};
use ruff_text_size::Ranged;

use super::{
    Emitter, Mismatch, Signature, Unsupported, classes,
    expr::{self, Typed},
    state::Kind,
    stmt,
};
use crate::analysis;

use super::invocation::{Binding, Bound, Receiver, collect, keyword_item};
use super::unpacking::{Items, Step, steps, unpacks};
use crate::rust_type::{Class, Receivers, RustType};

impl Emitter<'_, '_> {
    // Bind the arguments to the parameters of every method in `targets`, the
    // one at `general` among them. The binding is `None` for a class that
    // fixes a `ParamSpec` to parameters that the call does not match, which the
    // object has only where its type is `Base[...]`. Return `None` where the
    // gate rejected a class that gives the methods of its bases different
    // parameters.
    fn bind_targets<'c>(
        &self,
        call: &'c ExprCall,
        targets: &[(usize, Signature)],
        name: &str,
        captured: usize,
        general: usize,
    ) -> Result<Option<Vec<Option<Binding<'c>>>>> {
        let collects = targets[general].1.variadic(Kind::Variadic).is_some();
        let mut bindings = Vec::new();
        for (position, (_, sig)) in targets.iter().enumerate() {
            match self.bind_arguments(call, sig, name, captured) {
                Ok(binding) => bindings.push(Some(binding)),
                Err(error) if !error.is::<Mismatch>() => return Err(error),
                Err(_) if self.shared.rejected() => return Ok(None),
                Err(_) if collects && position != general => bindings.push(None),
                Err(error) => return Err(error),
            }
        }
        Ok(Some(bindings))
    }

    // Call the method in `targets` for the class of `object`, which code
    // passes as the first argument when `explicit` is set.
    pub(super) fn invoke_dispatched(
        &mut self,
        call: &ExprCall,
        name: &str,
        (object, (value, class)): (&Expr, (TokenStream, &'static Class)),
        targets: &[(usize, Signature)],
        passed: Passed,
    ) -> Result<Typed> {
        let captured = usize::from(passed == Passed::Bound);
        let general = target_position(targets, class.index);
        let Some(bindings) = self.bind_targets(call, targets, name, captured, general)? else {
            return Ok((quote!(unreachable!()), targets[0].1.returns));
        };
        let mut statements = Vec::new();
        let object = if self.stable(object) {
            value
        } else {
            let value = stmt::ungroup(value);
            statements.push(quote!(let object = #value;));
            quote!(object)
        };
        if unpacks(call) {
            let (code, ty) =
                self.unpack_dispatched(call, (&object, class), targets, &bindings, passed)?;
            return Ok((quote!(({ #(#statements)* #code })), ty));
        }
        let general_bound = &bound_arguments(&bindings, general)?.0;
        let mut values = Vec::new();
        let given = usize::from(passed == Passed::Explicit);
        for (position, &(index, arg)) in general_bound.iter().enumerate().skip(given) {
            if analysis::unreachable(&self.model, arg.range()) {
                values.push((arg, false, (quote!(unreachable!()), RustType::None)));
                continue;
            }
            let sig = shared_parameter(targets, &bindings, (general, position), name)?;
            let (setup, mut value) = self.argument(&sig, index, arg)?;
            statements.push(setup);
            if !self.stable(arg) {
                let temporary = format_ident!("a{position}");
                let code = stmt::ungroup(value.0);
                statements.push(quote!(let #temporary = #code;));
                value.0 = quote!(#temporary);
            }
            values.push((arg, true, value));
        }
        let (code, ty) = self.dispatch(
            call.start(),
            &object,
            Receivers::Class(class),
            |scope, concrete, object| {
                let position = target_position(targets, concrete);
                let sig = targets[position].1.clone();
                let Some((bound, given)) = &bindings[position] else {
                    return Ok(refused(targets[general].1.returns));
                };
                let mut arguments = vec![None; sig.params.len()];
                let mut reachable = vec![true; sig.params.len()];
                let mut sources = vec![None; sig.params.len()];
                if passed != Passed::Unused {
                    let object = if sig.borrowed[0] {
                        object
                    } else {
                        quote!(#object.clone())
                    };
                    let object = (object, scope.program.classes.exact(concrete));
                    arguments[0] = Some((call.start(), object));
                }
                let explicit = usize::from(passed == Passed::Explicit);
                let (mut positional, mut keywords) = (Vec::new(), Vec::new());
                let indices = bound.iter().zip(general_bound).skip(explicit);
                for ((&(index, _), &(general_index, _)), (arg, runs, value)) in indices.zip(&values)
                {
                    let value = value.clone();
                    match sig.collects(index) {
                        Some(Kind::Variadic) => {
                            positional.push(expr::boxed(value));
                            continue;
                        }
                        Some(_) => {
                            keywords.push(keyword_item(call, arg, &expr::boxed(value)));
                            continue;
                        }
                        None => {}
                    }
                    let general = targets[general].1.taken(general_index);
                    let value = match runs {
                        true => override_argument(&sig, index, value, general, *arg)?,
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
        Ok(if statements.iter().all(TokenStream::is_empty) {
            (code, ty)
        } else {
            (quote!(({ #(#statements)* #code })), ty)
        })
    }

    // Call the method in `targets` for the class of `object` with arguments
    // that the call unpacks, which run in the arm for that class.
    fn unpack_dispatched(
        &mut self,
        call: &ExprCall,
        (object, class): (&TokenStream, &'static Class),
        targets: &[(usize, Signature)],
        bindings: &[Option<Binding>],
        passed: Passed,
    ) -> Result<Typed> {
        if passed == Passed::Explicit {
            return Err(Unsupported::error(
                call,
                "unsupported-operation",
                "argument unpacking after an explicit object in a call that can run several methods",
                false,
            ));
        }
        let general = target_position(targets, class.index);
        let general_bound = &bound_arguments(bindings, general)?.0;
        let general = &targets[general].1;
        let collects = general.variadic(Kind::Variadic).is_some();
        self.dispatch(
            call.start(),
            object,
            Receivers::Class(class),
            |scope, concrete, object| {
                let position = target_position(targets, concrete);
                let sig = targets[position].1.clone();
                let Some(binding) = &bindings[position] else {
                    return scope.refuse_unpacked(call, general, general_bound);
                };
                let receiver = if passed == Passed::Unused {
                    Receiver::None
                } else {
                    let object = if sig.borrowed[0] {
                        object
                    } else {
                        quote!(#object.clone())
                    };
                    Receiver::This((object, scope.program.classes.exact(concrete)))
                };
                scope.invoke_unpacking(call, sig, binding, &receiver, collects)
            },
        )
    }

    // Evaluate the arguments of a call that the method of the object's class
    // does not take, and raise `TypeError`. `bound` binds them to `sig`, the
    // method that ty checks the call against.
    fn refuse_unpacked(
        &mut self,
        call: &ExprCall,
        sig: &Signature,
        bound: &Bound,
    ) -> Result<Typed> {
        let function = classes::original(&sig.name);
        let mut statements = Vec::new();
        for step in steps(call, sig, bound) {
            if let Step::Pass(_, arg) = step {
                let (code, _) = self.expr(arg)?;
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

// How a call that depends on the class of an object passes the object.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Passed {
    // `object.method()` passes it before the arguments.
    Bound,
    // `Class.method(object)` passes it as the first argument.
    Explicit,
    // A static or class method does not receive it.
    Unused,
}

// Raise the `TypeError` of a call whose arguments do not fit, in place of a
// result of type `ty`.
fn refused(ty: RustType) -> Typed {
    (quote!(Err::<#ty, _>(rt::Exception::MISMATCH)?), ty)
}

fn target_position(targets: &[(usize, Signature)], class: usize) -> usize {
    let position = targets.iter().position(|(target, _)| *target == class);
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

// The signature that evaluates the argument at `position` for every method in
// `targets`.
fn shared_parameter(
    targets: &[(usize, Signature)],
    bindings: &[Option<Binding>],
    (general, position): (usize, usize),
    name: &str,
) -> Result<Signature> {
    let (index, arg) = bound_arguments(bindings, general)?.0[position];
    let params = || {
        let targets = targets.iter().zip(bindings);
        targets.filter_map(|((_, sig), binding)| {
            let index = binding.as_ref()?.0[position].0;
            let borrowed = sig.collects(index).is_none() && sig.borrowed[index];
            Some((sig.taken(index), borrowed))
        })
    };
    let mut sig = targets[general].1.clone();
    sig.borrowed[index] = params().all(|(_, borrowed)| borrowed);
    let first = params().next().map_or(RustType::Value, |(ty, _)| ty);
    sig.params[index] = first;
    let special = |ty| matches!(ty, RustType::Callable(_) | RustType::Iterable);
    if params().any(|(ty, _)| ty != first && (special(ty) || special(first))) {
        return Err(Unsupported::error(
            arg,
            "unsupported-operation",
            format!("argument that methods named `{name}` take as different types"),
            false,
        ));
    }
    Ok(sig)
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
        return Err(Unsupported::error(
            at,
            "unsupported-operation",
            format!(
                "code that can call `{}` with a type that it does not accept",
                classes::original(&sig.name)
            ),
            false,
        ));
    }
    Ok(expr::specialized(value, general, target))
}
