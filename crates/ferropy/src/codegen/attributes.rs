//! Calls of `getattr`, `setattr`, `hasattr` and `delattr`.
//!
//! A call tests the object's class, then the name, and uses the field of the
//! attribute. An attribute that the program does not declare goes to storage
//! that only the classes that such a call can reach have.

use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::quote;
use ruff_python_ast::{Expr, StmtFunctionDef};
use ruff_text_size::{Ranged, TextSize};

use super::{
    Emitter, Unsupported, classes, expr, expr::Typed, functions, operands::Operand,
    projection::Consumption, stmt,
};
use crate::{
    analysis::{
        class_patterns,
        classes::{Lookup, MemberKind, Role},
        dunder::Dunder,
        ownership::Operations,
    },
    rust_type::{self, Class, Receivers, RustType},
    syntax,
};

// The names that `object` defines for every object, with the `__module__` that
// a class statement sets.
const OBJECT: [&str; 25] = [
    "__class__",
    "__delattr__",
    "__dir__",
    "__doc__",
    "__eq__",
    "__format__",
    "__ge__",
    "__getattribute__",
    "__getstate__",
    "__gt__",
    "__hash__",
    "__init__",
    "__init_subclass__",
    "__le__",
    "__lt__",
    "__module__",
    "__ne__",
    "__new__",
    "__reduce__",
    "__reduce_ex__",
    "__repr__",
    "__setattr__",
    "__sizeof__",
    "__str__",
    "__subclasshook__",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    Get,
    Set,
    Has,
    Delete,
}

impl Access {
    fn builtin(self) -> &'static str {
        match self {
            Self::Get => "getattr",
            Self::Set => "setattr",
            Self::Has => "hasattr",
            Self::Delete => "delattr",
        }
    }

    fn result(self) -> RustType {
        match self {
            Self::Get => RustType::Value,
            Self::Has => RustType::Bool,
            Self::Set | Self::Delete => RustType::None,
        }
    }
}

impl Emitter<'_, '_> {
    // Emit a call of the builtin for `access` with an object, a name and, for
    // `setattr`, a value or, for `getattr`, a default.
    pub(super) fn reflect(
        &mut self,
        node: &impl Ranged,
        access: Access,
        [object, name]: [&Operand; 2],
        value: Option<&Operand>,
    ) -> Result<Typed> {
        let literal = match name {
            Operand::Expr(Expr::StringLiteral(name)) => Some(name.value.to_str()),
            _ => None,
        };
        if access == Access::Get && literal.is_some() {
            return Err(Unsupported::planned(node, "`getattr` with a literal name"));
        }
        let mut result = None;
        let block = self.capture(|scope| {
            let (target, receivers) = scope.reflected(object, access)?;
            // The arguments that follow can bind the name again.
            let held = !matches!(object, Operand::Expr(object) if !scope.stable(object));
            let target = if held {
                quote!(#target.clone())
            } else {
                target
            };
            let target = Operations::owned(target);
            scope.push(quote!(let target = #target;));
            if literal.is_none() {
                let name = stmt::ungroup(scope.expected_operand(name, RustType::String)?);
                scope.push(quote!(let name = #name;));
            }
            if let Some(value) = value {
                let value = stmt::ungroup(scope.boxed_operand(value)?);
                scope.push(quote!(let value = #value;));
            }
            let Some(receivers) = receivers else {
                if let Some(name) = literal.filter(|name| syntax::special_name(name)) {
                    return Err(special(node, name));
                }
                let name = literal.map_or_else(|| quote!(&name), |name| quote!(#name));
                result = Some(expr::raised(&quote!(target.fixed(#name)), access.result()));
                return Ok(());
            };
            let (code, _) = scope.dispatch(
                node.start(),
                &quote!(target),
                receivers,
                |scope, concrete, object| {
                    let code = match literal {
                        Some(name) => {
                            scope.access_named(node, access, (concrete, &object), name)?
                        }
                        None => scope.access_computed(node, access, (concrete, &object))?,
                    };
                    Ok((code, access.result()))
                },
            )?;
            let code = stmt::ungroup(code);
            result = Some(if access == Access::Get && value.is_some() {
                quote! {
                    match (|| -> rt::Result<Value> { Ok(#code) })() {
                        Err(raised) if raised.is(rt::ExceptionKind::AttributeError) => value,
                        read => read?,
                    }
                }
            } else {
                code
            });
            Ok(())
        })?;
        Ok((quote!({ #block #result }), access.result()))
    }

    // The object that a call uses, with the classes it can have, or `None` for
    // a value of a built-in type whose attributes nothing can set.
    fn reflected(
        &mut self,
        object: &Operand,
        access: Access,
    ) -> Result<(TokenStream, Option<Receivers>)> {
        let (code, receivers) = match object {
            Operand::Expr(expr) if self.union_of(expr).is_some() => self.object_receivers(expr)?,
            _ => match self.borrowed_operand(object)? {
                (code, RustType::Object(class)) => (code, Receivers::Class(class)),
                (code, RustType::Union(union)) => (code, Receivers::Union(union)),
                (code, ty) if matches!(access, Access::Set | Access::Delete) && fixed(ty) => {
                    return Ok((expr::boxed((quote!(#code.clone()), ty)), None));
                }
                _ => {
                    let construct = format!(
                        "`{}` of a value other than an object of the program's classes",
                        access.builtin()
                    );
                    return Err(Unsupported::planned(&object.range(), construct));
                }
            },
        };
        let mut concrete = self.program.classes.concrete(receivers).into_iter();
        if concrete.any(|class| !self.classes.exceptions(class).is_empty()) {
            return Err(Unsupported::planned(
                &object.range(),
                format!("`{}` of an exception", access.builtin()),
            ));
        }
        Ok((code, Some(receivers)))
    }

    // Use the attribute whose name the call computes.
    fn access_computed(
        &mut self,
        node: &impl Ranged,
        access: Access,
        (concrete, object): (usize, &TokenStream),
    ) -> Result<TokenStream> {
        let mut arms = TokenStream::new();
        let mut names = self.classes.names(concrete);
        names.extend(self.classes.undeclared_slots(concrete));
        for name in names {
            // The runtime reports the special names that no arm handles.
            if syntax::special_name(&name) && access != Access::Has {
                continue;
            }
            let lookup = self.classes.lookup(concrete, &name);
            let unsupported = match access {
                Access::Get => match lookup {
                    Lookup::Function { role, .. } => !classes::reads_as_value(role),
                    lookup => matches!(lookup, Lookup::Other | Lookup::Exception(_)),
                },
                Access::Set => {
                    matches!(lookup, Lookup::Function { .. } | Lookup::Other)
                        && self.classes.has_slot(concrete, &name)
                }
                Access::Has | Access::Delete => false,
            };
            let code = if unsupported {
                let description = classes::description(concrete);
                expr::raised(&quote!(#description.unsupported(#name)), access.result())
            } else {
                stmt::ungroup(self.access_named(node, access, (concrete, object), &name)?)
            };
            arms.extend(quote!(#name => { #code }));
        }
        let open = self.classes.holds_undeclared(concrete)
            && (access != Access::Set || self.classes.has_slot(concrete, "__dict__"));
        let other =
            self.access_undeclared(node, access, (concrete, object), &quote!(name), open)?;
        Ok(quote!(match name.as_str() { #arms name => { #other } }))
    }

    // Use the attribute `name` of `object`, whose own class is `concrete`.
    fn access_named(
        &mut self,
        node: &impl Ranged,
        access: Access,
        (concrete, object): (usize, &TokenStream),
        name: &str,
    ) -> Result<TokenStream> {
        let declared = self.classes.declares(concrete, name);
        if syntax::special_name(name) && !(declared && access == Access::Has) {
            return match name.parse::<Dunder>() {
                _ if access == Access::Has && OBJECT.contains(&name) => Ok(quote!(true)),
                Ok(_) if access == Access::Has => Ok(quote!(false)),
                _ => Err(special(node, name)),
            };
        }
        if !declared {
            let open = self.classes.holds_undeclared(concrete)
                && (access != Access::Set || self.classes.has_slot(concrete, name));
            return self.access_undeclared(node, access, (concrete, object), &quote!(#name), open);
        }
        if access == Access::Get {
            let RustType::Object(class) = self.program.classes.exact(concrete) else {
                unreachable!("a class has objects");
            };
            let consumption = Consumption::Tagged;
            let read =
                self.read_member(node, (object, class), name, RustType::Value, consumption)?;
            return Ok(expr::boxed(read));
        }
        let description = classes::description(concrete);
        let missing = expr::raised(&quote!(#description.missing(#name)), access.result());
        Ok(match (self.classes.lookup(concrete, name), access) {
            (Lookup::Property { owner }, _) => {
                return self.reflect_property(node, access, (concrete, object), owner, name);
            }
            (Lookup::Descriptor(_), Access::Has) => {
                let RustType::Object(class) = self.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                let (read, _) = self.read_member(
                    node,
                    (object, class),
                    name,
                    RustType::Value,
                    Consumption::Tagged,
                )?;
                quote! {
                    match (|| -> rt::Result<()> { let _ = #read; Ok(()) })() {
                        Ok(()) => true,
                        Err(raised) if raised.is(rt::ExceptionKind::AttributeError) => false,
                        Err(raised) => return Err(raised),
                    }
                }
            }
            (Lookup::Descriptor(desc), Access::Set) => {
                if !desc.is_data() && !self.classes.has_slot(concrete, name) {
                    missing
                } else {
                    let (code, _) = self.write_descriptor(
                        node,
                        object,
                        concrete,
                        name,
                        desc,
                        (quote!(value), RustType::Value),
                    )?;
                    code
                }
            }
            (Lookup::Descriptor(desc), Access::Delete) => {
                let (code, _) = self.delete_descriptor(node, object, concrete, name, desc)?;
                code
            }
            (Lookup::Instance, Access::Has) => {
                let field = self.access_field(concrete, name)?.0;
                quote!(#object.#field.is_set())
            }
            (_, Access::Get) => unreachable!("the code above reads the attribute"),
            (_, Access::Has) => quote!(true),
            (Lookup::Instance | Lookup::Value { .. }, Access::Delete) => {
                let field = self.access_field(concrete, name)?.0;
                quote!(#object.#field.delete(&#description, #name)?)
            }
            (_, Access::Set) if !self.classes.has_slot(concrete, name) => missing,
            (Lookup::Value { instance: true, .. } | Lookup::Instance, Access::Set) => {
                let (field, value) = self.access_field(concrete, name)?;
                let (field, value) = (field, stmt::ungroup(value));
                quote!(#object.#field.set(#value))
            }
            (Lookup::Function { .. }, Access::Set) => {
                return Err(Unsupported::planned(
                    node,
                    format!("replacing the method `{name}`"),
                ));
            }
            (_, Access::Delete) => missing,
            (_, Access::Set) => {
                return Err(Unsupported::operation(node, format!("attribute `{name}`")));
            }
        })
    }

    // The field that holds the attribute `name` of the objects of the class
    // `concrete`, with the code that converts the tagged `value` to its type.
    fn access_field(&mut self, concrete: usize, name: &str) -> Result<(Ident, TokenStream)> {
        let held = class_patterns::held_type(self.program, self.classes, concrete, name);
        let Some(held) = held else {
            bail!("the attribute `{name}` has no type");
        };
        let scope = self.program.classes.scope(Some(concrete));
        let environment = self.model.program_environment();
        let ty = rust_type::to_rust_type(self.model.db(), &environment, scope, held)?;
        let ty = functions::held(ty);
        let value = expr::conforming(quote!(value), ty, self.admitted_type(held).as_ref())?;
        let (field, storage) = self.attribute_storage(concrete, name, value.1);
        if let Lookup::Value { owner, .. } = self.classes.lookup(concrete, name) {
            self.class_value(owner, name, storage);
        }
        let value = self.converted(value, storage, TextSize::default())?;
        Ok((field, value))
    }

    // Call the accessor for `access` of the property that the class at `owner`
    // defines.
    fn reflect_property(
        &mut self,
        node: &impl Ranged,
        access: Access,
        (concrete, object): (usize, &TokenStream),
        owner: usize,
        name: &str,
    ) -> Result<TokenStream> {
        let role = match access {
            Access::Set => Role::Setter,
            Access::Get | Access::Has => Role::Getter,
            Access::Delete => Role::Deleter,
        };
        let mut members = self.classes.entries[owner].members.iter();
        let def = members.find_map(|member| match member.kind {
            MemberKind::Function(def, found) if found == role && member.name == name => Some(def),
            _ => None,
        });
        let Some(def) = def else {
            let description = classes::description(concrete);
            return Ok(expr::raised(
                &quote!(#description.missing(#name)),
                access.result(),
            ));
        };
        let Some(sig) = self.method_signature(owner, concrete, name, role) else {
            return Ok(self.undeclared_class(node, access.result())?.0);
        };
        let values = if access == Access::Set {
            let admitted = value_annotation(def).and_then(|annotation| self.admitted(annotation));
            vec![expr::conforming(
                quote!(value),
                sig.params[1],
                admitted.as_ref(),
            )?]
        } else {
            Vec::new()
        };
        let (code, _) = self.accessor(node.start(), sig, object, concrete, values)?;
        let code = stmt::ungroup(code);
        Ok(if access == Access::Has {
            quote! {
                match (|| -> rt::Result<()> { #code; Ok(()) })() {
                    Ok(()) => true,
                    Err(raised) if raised.is(rt::ExceptionKind::AttributeError) => false,
                    Err(raised) => return Err(raised),
                }
            }
        } else {
            quote!({ #code; })
        })
    }

    // Use an attribute that the program does not declare. `open` tells whether
    // `object` has storage for it.
    fn access_undeclared(
        &mut self,
        node: &impl Ranged,
        access: Access,
        (concrete, object): (usize, &TokenStream),
        name: &TokenStream,
        open: bool,
    ) -> Result<TokenStream> {
        let description = classes::description(concrete);
        if open {
            return Ok(match access {
                Access::Get => quote!(#object.extra.get(&#description, #name)?),
                Access::Set => quote!(#object.extra.set(&#description, #name, value)?),
                Access::Has => quote!(#object.extra.has(&#description, #name)?),
                Access::Delete => quote!(#object.extra.delete(&#description, #name)?),
            });
        }
        if access == Access::Has {
            return Ok(quote!(!#description.lacks(#name)?));
        }
        if access == Access::Set && self.classes.has_slot(concrete, "__dict__") {
            return Err(Unsupported::planned(
                node,
                "`setattr` of an object whose class is not known",
            ));
        }
        Ok(expr::raised(
            &quote!(#description.missing(#name)),
            access.result(),
        ))
    }

    // Read the attribute `name`, which the program does not declare, of an
    // object of `class` itself at `receiver`.
    pub(super) fn read_undeclared(
        &self,
        (receiver, class): (&TokenStream, &'static Class),
        name: &str,
    ) -> Typed {
        let description = classes::description(class.index);
        let code = if self.classes.holds_undeclared(class.index) {
            quote!(#receiver.extra.get(&#description, #name)?)
        } else {
            let missing = quote!({ let _ = &#receiver; #description.missing(#name) });
            expr::raised(&missing, RustType::Value)
        };
        (code, RustType::Value)
    }
}

// The annotation of the value that a setter takes.
fn value_annotation(setter: &StmtFunctionDef) -> Option<&Expr> {
    setter
        .parameters
        .iter_non_variadic_params()
        .nth(1)?
        .annotation()
}

// Report whether nothing can set an attribute of the values of a built-in type.
fn fixed(ty: RustType) -> bool {
    matches!(
        ty,
        RustType::String
            | RustType::Bytes
            | RustType::List
            | RustType::Dict
            | RustType::Tuple
            | RustType::Set
            | RustType::FrozenSet
            | RustType::Slice
            | RustType::None
    ) || ty.is_numeric()
}

fn special(node: &impl Ranged, name: &str) -> anyhow::Error {
    Unsupported::planned(node, format!("attribute `{name}`"))
}
