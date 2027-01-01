//! Emit reads, writes, augmented assignments and deletions of attributes on
//! objects, classes, unions and `super()`.

use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::quote;
use ruff_python_ast::{Expr, ExprAttribute};
use ruff_text_size::Ranged;

use super::{ClassGuard, description, narrow, reads_as_value};
use crate::{
    analysis::{
        self, class_patterns,
        classes::{Descriptor, Lookup, Role},
        exceptions::Attribute,
        ownership::Operations,
    },
    codegen::{
        Emitter, Unsupported, class_values, dispatch, exceptions,
        expr::{self, Typed},
        imports,
        operands::Operand,
        projection::Consumption,
        stmt::{self, Source},
    },
    hir::nodes::{AttrNode, AugAssignNode},
    rust_type::{self, Class, Receivers, RustType, Union},
};

impl Emitter<'_, '_> {
    // Report whether the instances of every subclass of `class` alone hold
    // the attribute `name`, which one field then stores.
    fn uniform(&self, class: &'static Class, name: &str) -> bool {
        let home = self.classes.home(class.index, name);
        !class.extended
            || self.program.classes.family(class.index).all(|class| {
                self.classes.declares(class, name)
                    && matches!(self.classes.lookup(class, name), Lookup::Instance)
                    && self.classes.home(class, name) == home
            })
    }

    // Read the attribute `name` that a class pattern tests from an instance of
    // `class` at `receiver`. Only some of the subclasses may have it.
    pub(in crate::codegen) fn pattern_attribute(
        &mut self,
        node: &impl Ranged,
        receiver: &TokenStream,
        class: &'static Class,
        name: &str,
    ) -> Result<Typed> {
        let builtin = |class| matches!(self.classes.lookup(class, name), Lookup::Exception(_));
        if self.program.classes.family(class.index).all(builtin) {
            return exceptions::inherited(&(receiver.clone(), RustType::Object(class)), name);
        }
        if !self.uniform(class, name) {
            return self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                        unreachable!("a class has objects");
                    };
                    scope.pattern_attribute(node, &object, class, name)
                },
            );
        }
        let ty = class_patterns::attribute_type(self.program, self.classes, class.index, name);
        let Some(ty) = ty else {
            // Only other subclasses of the pattern's class set the attribute.
            let missing = quote!(rt::Exception::raised(
                rt::ExceptionKind::AttributeError,
                None
            ));
            return Ok((expr::raised(&missing, RustType::Value), RustType::Value));
        };
        let scope = self.program.classes.scope(Some(class.index));
        let environment = self.model.program_environment();
        let ty = rust_type::to_rust_type(self.model.db(), &environment, scope, ty)?;
        self.read_member(node, (receiver, class), name, ty, Consumption::Tagged)
    }

    // Read the attribute `name` of an instance of `class` at `receiver`.
    pub(in crate::codegen) fn read_member(
        &mut self,
        node: &impl Ranged,
        (receiver, class): (&TokenStream, &'static Class),
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        if !self.uniform(class, name) {
            let read = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                        unreachable!("a class has objects");
                    };
                    scope.read_member(node, (&object, class), name, narrowed, Consumption::Tagged)
                },
            )?;
            return narrow(read, narrowed, consumption);
        }
        let stored = match self.classes.lookup(class.index, name) {
            Lookup::Instance if !self.classes.declares(class.index, name) => {
                self.read_undeclared((receiver, class), name)
            }
            Lookup::Instance => {
                let (id, storage) = self.attribute_storage(class.index, name, narrowed);
                let code = if class.extended {
                    quote!(({ let object = &#receiver; object.#id().get(object.class(), #name)? }))
                } else {
                    let description = description(class.index);
                    quote!(#receiver.#id.get(&#description, #name)?)
                };
                (code, storage)
            }
            Lookup::Value { owner, instance } => {
                if !instance {
                    return self.read_class_value(owner, name, narrowed, consumption);
                }
                let (_, storage) = self.class_value(owner, name, narrowed);
                let (id, storage) = self.attribute_storage(class.index, name, storage);
                let (path, _) = self.class_value(owner, name, storage);
                (quote!(#receiver.#id.or_class(&#path)), storage)
            }
            Lookup::Property { owner } => {
                let sig = self.method_signature(owner, class.index, name, Role::Getter);
                let Some(sig) = sig else {
                    return self.undeclared_class(node, narrowed);
                };
                self.accessor(node.start(), sig, receiver, class.index, Vec::new())?
            }
            Lookup::Descriptor(desc) => {
                return self.read_descriptor_instance(
                    node,
                    (receiver, class),
                    name,
                    desc,
                    narrowed,
                    consumption,
                );
            }
            Lookup::Function { owner, role, .. } if reads_as_value(role) => {
                let Some(item) = self.method_item(node, owner, class.index, name, role)? else {
                    return self.undeclared_class(node, narrowed);
                };
                if matches!(role, Role::Method | Role::Decorated) {
                    let object = (quote!(#receiver.clone()), RustType::Object(class));
                    let object = self.converted(object, RustType::Value, node.start())?;
                    (quote!(#item.bind(#object)), RustType::Function)
                } else {
                    (quote!({ let _ = &#receiver; #item }), RustType::Function)
                }
            }
            _ => return self.undeclared_class(node, narrowed),
        };
        narrow(stored, narrowed, consumption)
    }

    // Read the attribute `name` of an object that one of several classes
    // defines, each with its own attribute.
    fn read_union(
        &mut self,
        node: &impl Ranged,
        union: &'static Union,
        receiver: &TokenStream,
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let read = self.dispatch(
            node.start(),
            receiver,
            Receivers::Union(union),
            |scope, concrete, object| {
                let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                // A built-in exception class defines the attribute for its subclasses.
                if let Lookup::Exception(_) = scope.classes.lookup(concrete, name) {
                    let exception = (object, RustType::Object(class));
                    let read = exceptions::inherited(&exception, name)?;
                    return Ok(read);
                }
                scope.read_member(node, (&object, class), name, narrowed, Consumption::Tagged)
            },
        )?;
        narrow(read, narrowed, consumption)
    }

    // Read the value that the body of the class `owner` gives `name`.
    pub(in crate::codegen) fn read_class_value(
        &mut self,
        owner: usize,
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let (path, storage) = self.class_value(owner, name, narrowed);
        let read = (quote!(rt::Global::get(&#path)), storage);
        narrow(read, narrowed, consumption)
    }

    // Read the attribute `name` of the class at `class` itself.
    pub(in crate::codegen) fn read_class(
        &mut self,
        node: &impl Ranged,
        class: usize,
        name: &str,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        match self.classes.lookup(class, name) {
            Lookup::Value { owner, .. } => {
                self.read_class_value(owner, name, narrowed, consumption)
            }
            Lookup::Descriptor(desc) => {
                self.read_descriptor_class(node, class, name, desc, narrowed, consumption)
            }
            Lookup::Function { owner, role, .. } if reads_as_value(role) => {
                let Some(item) = self.method_item(node, owner, class, name, role)? else {
                    return self.undeclared_class(node, narrowed);
                };
                narrow((item, RustType::Function), narrowed, consumption)
            }
            Lookup::Instance
                if let Some((meta, meta_lookup)) = self.classes.lookup_metaclass(class, name) =>
            {
                match meta_lookup {
                    Lookup::Value { owner, .. } => {
                        self.read_class_value(owner, name, narrowed, consumption)
                    }
                    Lookup::Descriptor(desc) => {
                        self.read_descriptor_class(node, meta, name, desc, narrowed, consumption)
                    }
                    Lookup::Function { owner, role, .. } if reads_as_value(role) => {
                        let Some(item) = self.method_item(node, owner, meta, name, role)? else {
                            return self.undeclared_class(node, narrowed);
                        };
                        let value = if matches!(role, Role::Method | Role::Decorated) {
                            let cls = class_values::program_class(class);
                            quote!(#item.bind(rt::Value::Class(#cls)))
                        } else {
                            item
                        };
                        narrow((value, RustType::Function), narrowed, consumption)
                    }
                    _ => self.undeclared_class(node, narrowed),
                }
            }
            _ => self.undeclared_class(node, narrowed),
        }
    }

    // Read an attribute that `super()` finds in a base class.
    fn super_member(
        &mut self,
        attr: &ExprAttribute,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let (Some(class), Some(defining)) = (self.class, self.defining) else {
            bail!("{}: super() outside a class", self.location(attr.start()));
        };
        let name = self.classes.mangled(self.defining, &attr.attr);
        match self.classes.lookup_after(class, defining, &name) {
            Lookup::Value { owner, .. } => {
                self.read_class_value(owner, &name, narrowed, consumption)
            }
            Lookup::Property { owner } => {
                let Some(sig) = self.method_signature(owner, class, &name, Role::Getter) else {
                    return self.undeclared_class(attr, narrowed);
                };
                let (object, _) = self.this(attr, false)?;
                self.accessor(attr.start(), sig, &object, class, Vec::new())
            }
            Lookup::Descriptor(desc) => {
                if self.class_parameter.is_some() {
                    self.read_descriptor_class(attr, class, &name, desc, narrowed, consumption)
                } else {
                    let (object, _) = self.this(attr, false)?;
                    let RustType::Object(exact) = self.program.classes.exact(class) else {
                        unreachable!("a class has objects");
                    };
                    self.read_descriptor_instance(
                        attr,
                        (&object, exact),
                        &name,
                        desc,
                        narrowed,
                        consumption,
                    )
                }
            }
            _ => self.undeclared_class(attr, narrowed),
        }
    }

    // Read an attribute of an object or a class, or return `None` when
    // `attr` reads neither.
    pub(in crate::codegen) fn member(
        &mut self,
        attr: &ExprAttribute,
        narrowed: RustType,
        consumption: Consumption,
    ) -> Result<Option<Typed>> {
        if attr.ctx.is_load() && matches!(consumption, Consumption::Typed) {
            self.check_attribute(attr)?;
        }
        if analysis::is_super(&self.model, &attr.value) {
            return self.super_member(attr, narrowed, consumption).map(Some);
        }
        let receiver = Operand::Expr(&attr.value);
        if let Some(classes) = self.held_classes(&receiver) {
            let class = self.inspected(&receiver)?;
            let name = self.classes.mangled(self.defining, &attr.attr);
            return self
                .read_through_class(attr, (&class, &classes), &name, narrowed, consumption)
                .map(Some);
        }
        if let Some((exception, attribute)) = self.exception_attribute(AttrNode::from_ast(attr))? {
            let read = exceptions::read(&exception, attribute);
            return narrow(read, narrowed, consumption).map(Some);
        }
        if let Some(union) = self.union_of(&attr.value) {
            let name = self.classes.mangled(self.defining, &attr.attr);
            let (receiver, _) = self.object_receivers(&attr.value)?;
            return self
                .read_union(attr, union, &receiver, &name, narrowed, consumption)
                .map(Some);
        }
        let Some((class, on_class)) = self.class_of(&attr.value)? else {
            return Ok(None);
        };
        let name = self.classes.mangled(self.defining, &attr.attr);
        if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(&attr.value, "reading")? else {
                return self.undeclared_class(attr, narrowed).map(Some);
            };
            let read = self.read_class(attr, class, &name, narrowed, consumption)?;
            return Ok(Some(imports::guarded(guard, read)));
        }
        let (receiver, class) = self.object(&attr.value)?;
        if !class.extended
            && let Lookup::Value {
                instance: false, ..
            } = self.classes.lookup(class.index, &name)
        {
            let effects = (!self.stable(&attr.value)).then(|| quote!(#receiver;));
            let read = self.read_class(attr, class.index, &name, narrowed, consumption)?;
            return Ok(Some(imports::guarded(effects, read)));
        }
        self.read_member(attr, (&receiver, class), &name, narrowed, consumption)
            .map(Some)
    }

    // Set the attribute `name` of an instance of `class` at `receiver`.
    fn write_member(
        &mut self,
        node: &impl Ranged,
        (receiver, class): (&TokenStream, &'static Class),
        name: &str,
        value: Typed,
    ) -> Result<()> {
        Self::storable(node, value.1)?;
        if let Lookup::Descriptor(_) = self.classes.lookup(class.index, name) {
            let (code, _) = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let Lookup::Descriptor(desc) = scope.classes.lookup(concrete, name) else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    scope.write_descriptor(node, &object, concrete, name, desc, value.clone())
                },
            )?;
            let code = stmt::ungroup(code);
            self.push(quote!(#code;));
            return Ok(());
        }
        if let Lookup::Property { .. } = self.classes.lookup(class.index, name) {
            let (code, _) = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let Lookup::Property { owner } = scope.classes.lookup(concrete, name) else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    let sig = scope.method_signature(owner, concrete, name, Role::Setter);
                    let Some(sig) = sig else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    let general = scope.classes.lookup(class.index, name);
                    let general = match general {
                        Lookup::Property { owner } => {
                            scope.method_signature(owner, class.index, name, Role::Setter)
                        }
                        _ => None,
                    };
                    let general = general.map_or(RustType::None, |sig| sig.params[1]);
                    let value = dispatch::override_argument(&sig, 1, value.clone(), general, node)?;
                    scope.accessor(node.start(), sig, &object, concrete, vec![value])
                },
            )?;
            let code = stmt::ungroup(code);
            self.push(quote!(#code;));
            return Ok(());
        }
        // An instance's own value hides the one its class has.
        for class in self.program.classes.family(class.index).collect::<Vec<_>>() {
            match self.classes.lookup(class, name) {
                Lookup::Value { owner, .. } => {
                    self.class_value(owner, name, value.1);
                }
                Lookup::Instance => {}
                _ => {
                    self.undeclared_class(node, RustType::None)?;
                    return Ok(());
                }
            }
        }
        let (id, storage) = self.attribute_storage(class.index, name, value.1);
        let value = stmt::ungroup(self.converted(value, storage, node.start())?);
        let place = field(receiver, class, &id);
        self.push(quote!(#place.set(#value);));
        Ok(())
    }

    // Set the attribute `name` of an object of one of several classes. The
    // value is evaluated once, before the class of the object is tested.
    fn write_union(
        &mut self,
        node: &ExprAttribute,
        receiver: &TokenStream,
        union: &'static Union,
        name: &str,
        value: Typed,
    ) -> Result<()> {
        Self::storable(node, value.1)?;
        let ty = value.1;
        let (code, _) = self.dispatch(
            node.start(),
            receiver,
            Receivers::Union(union),
            |scope, concrete, object| {
                let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                let block = scope.capture(|scope| {
                    let written = (quote!(written.clone()), ty);
                    // Another member of the union defines the attribute itself.
                    if let Lookup::Exception(_) = scope.classes.lookup(concrete, name)
                        && let Some(attribute) = Attribute::named(name)
                    {
                        let exception = (object, RustType::Object(class));
                        return scope.write_exception(
                            AttrNode::from_ast(node),
                            &exception,
                            attribute,
                            written,
                        );
                    }
                    scope.write_member(node, (&object, class), name, written)
                })?;
                Ok((quote!({ #block }), RustType::None))
            },
        )?;
        let (value, _) = value;
        let code = stmt::ungroup(code);
        self.push(quote!({ let written = #value; #code; }));
        Ok(())
    }

    // Set the attribute `name` of the class at `class` itself.
    pub(in crate::codegen) fn write_class(
        &mut self,
        node: &impl Ranged,
        class: usize,
        name: &str,
        value: Typed,
    ) -> Result<()> {
        Self::storable(node, value.1)?;
        let (owner, storage_hint) = match self.classes.lookup(class, name) {
            Lookup::Value { owner, .. } | Lookup::Descriptor(Descriptor { owner, .. }) => {
                (owner, value.1)
            }
            Lookup::Function { owner, role, .. }
                if self.classes.is_dynamic_method(owner, role, name) =>
            {
                (owner, RustType::Function)
            }
            _ => {
                self.undeclared_class(node, RustType::None)?;
                return Ok(());
            }
        };
        let (path, storage) = self.class_value(owner, name, storage_hint);
        let value = stmt::ungroup(self.converted(value, storage, node.start())?);
        self.push(quote!(rt::Global::store(&#path, #value);));
        Ok(())
    }

    // What an attribute target sets, unless its class did not declare.
    fn target(&mut self, attr: &ExprAttribute) -> Result<Option<Target>> {
        let receiver = Operand::Expr(&attr.value);
        if let Some(classes) = self.held_classes(&receiver) {
            return Ok(Some(Target::Held(self.inspected(&receiver)?, classes)));
        }
        if let Some((exception, attribute)) = self.exception_attribute(AttrNode::from_ast(attr))? {
            return Ok(Some(Target::Exception(exception, attribute)));
        }
        if let Some(union) = self.union_of(&attr.value) {
            let (receiver, _) = self.object_receivers(&attr.value)?;
            return Ok(Some(Target::Union(receiver, union)));
        }
        let Some((class, on_class)) = self.class_of(&attr.value)? else {
            bail!(
                "{}: unsupported assignment target",
                self.location(attr.start())
            );
        };
        if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(&attr.value, "reading")? else {
                return Ok(None);
            };
            self.push(quote!(#guard));
            return Ok(Some(Target::Class(class)));
        }
        let (receiver, class) = self.object(&attr.value)?;
        Ok(Some(Target::Object(receiver, class)))
    }

    fn write(&mut self, attr: &ExprAttribute, target: &Target, value: Typed) -> Result<()> {
        let name = self.classes.mangled(self.defining, &attr.attr);
        match target {
            Target::Class(class) => self.write_class(attr, *class, &name, value),
            Target::Held(class, classes) => {
                self.write_through_class(attr, (class, classes), &name, value)
            }
            Target::Object(object, class) => self.write_member(attr, (object, class), &name, value),
            Target::Union(object, union) => self.write_union(attr, object, union, &name, value),
            Target::Exception(exception, attribute) => {
                self.write_exception(AttrNode::from_ast(attr), exception, *attribute, value)
            }
        }
    }

    // Assign `value`, which the code before has evaluated, to an attribute.
    pub(in crate::codegen) fn set_attribute(
        &mut self,
        attr: AttrNode<'_>,
        value: TokenStream,
        source: Source,
    ) -> Result<()> {
        let attr = attr.as_ast();
        let value = match source {
            Source::Typed(ty) => (value, ty),
            Source::Boxed => expr::unbox(value, self.ty(attr)?)?,
        };
        let Some(target) = self.target(attr)? else {
            return Ok(());
        };
        self.write(attr, &target, value)
    }

    // Python evaluates the object once, reads the attribute, then evaluates
    // the right side.
    pub(in crate::codegen) fn augment_attribute(
        &mut self,
        assign: AugAssignNode<'_>,
        attr: AttrNode<'_>,
    ) -> Result<()> {
        let assign = assign.as_ast();
        let attr = attr.as_ast();
        let block = self.capture(|scope| {
            let Some(target) = scope.target(attr)? else {
                return Ok(());
            };
            let name = scope.classes.mangled(scope.defining, &attr.attr);
            let narrowed = scope.ty(attr)?;
            scope.check_attribute(attr)?;
            let (target, left) = match target {
                Target::Class(class) => {
                    let left =
                        scope.read_class(attr, class, &name, narrowed, Consumption::Typed)?;
                    (Target::Class(class), left)
                }
                Target::Held(class, classes) => {
                    let place = scope.bind_target(&attr.value, class);
                    let left = scope.read_through_class(
                        attr,
                        (&place, &classes),
                        &name,
                        narrowed,
                        Consumption::Typed,
                    )?;
                    (Target::Held(place, classes), left)
                }
                Target::Exception((object, ty), attribute) => {
                    let exception = (scope.bind_target(&attr.value, object), ty);
                    let read = exceptions::read(&exception, attribute);
                    let left = narrow(read, narrowed, Consumption::Typed)?;
                    (Target::Exception(exception, attribute), left)
                }
                Target::Object(object, class) => {
                    let place = scope.bind_target(&attr.value, object);
                    let receiver = (&place, class);
                    let left =
                        scope.read_member(attr, receiver, &name, narrowed, Consumption::Typed)?;
                    (Target::Object(place, class), left)
                }
                Target::Union(object, union) => {
                    let place = scope.bind_target(&attr.value, object);
                    let left = scope.read_union(
                        attr,
                        union,
                        &place,
                        &name,
                        narrowed,
                        Consumption::Typed,
                    )?;
                    (Target::Union(place, union), left)
                }
            };
            let (value, ty) = scope.augmented(
                assign.op.into(),
                &Operand::Expr(&assign.target),
                &Operand::Expr(&assign.value),
                left,
            )?;
            let value = stmt::ungroup(value);
            scope.push(quote!(let value = #value;));
            scope.write(attr, &target, (quote!(value), ty))
        })?;
        self.push(quote!({ #block }));
        Ok(())
    }

    // Bind the object that `expr` gives, which `code` reads, so that the right
    // side cannot change what the target is.
    fn bind_target(&mut self, expr: &Expr, code: TokenStream) -> TokenStream {
        let object = if self.stable(expr) {
            quote!(#code.clone())
        } else {
            code
        };
        let object = Operations::owned(object);
        self.push(quote!(let target = #object;));
        quote!(target)
    }

    pub(in crate::codegen) fn delete_attribute(&mut self, attr: AttrNode<'_>) -> Result<()> {
        let attr = attr.as_ast();
        let Some(target) = self.target(attr)? else {
            return Ok(());
        };
        let name = self.classes.mangled(self.defining, &attr.attr);
        match target {
            Target::Object(receiver, class) => self.delete_member(attr, &receiver, class, &name),
            Target::Union(receiver, union) => self.delete_union(attr, &receiver, union, &name),
            _ => Err(Unsupported::operation(
                attr,
                format!("deleting the class attribute `{name}`"),
            )),
        }
    }

    // Delete the attribute `name` of an object of one of several classes.
    fn delete_union(
        &mut self,
        node: &ExprAttribute,
        receiver: &TokenStream,
        union: &'static Union,
        name: &str,
    ) -> Result<()> {
        let (code, _) = self.dispatch(
            node.start(),
            receiver,
            Receivers::Union(union),
            |scope, concrete, object| {
                let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                let block =
                    scope.capture(|scope| scope.delete_member(node, &object, class, name))?;
                Ok((quote!({ #block }), RustType::None))
            },
        )?;
        self.push(quote!(#code;));
        Ok(())
    }

    // Delete the attribute `name` of an object of `class` at `receiver`.
    fn delete_member(
        &mut self,
        node: &ExprAttribute,
        receiver: &TokenStream,
        class: &'static Class,
        name: &str,
    ) -> Result<()> {
        if let Lookup::Descriptor(_) = self.classes.lookup(class.index, name) {
            let (code, _) = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let Lookup::Descriptor(desc) = scope.classes.lookup(concrete, name) else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    scope.delete_descriptor(node, &object, concrete, name, desc)
                },
            )?;
            let code = stmt::ungroup(code);
            self.push(quote!(#code;));
            return Ok(());
        }
        if let Lookup::Property { .. } = self.classes.lookup(class.index, name) {
            let (code, _) = self.dispatch(
                node.start(),
                receiver,
                Receivers::Class(class),
                |scope, concrete, object| {
                    let Lookup::Property { owner } = scope.classes.lookup(concrete, name) else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    let sig = scope.method_signature(owner, concrete, name, Role::Deleter);
                    let Some(sig) = sig else {
                        return scope.undeclared_class(node, RustType::None);
                    };
                    scope.accessor(node.start(), sig, &object, concrete, Vec::new())
                },
            )?;
            let code = stmt::ungroup(code);
            self.push(quote!(#code;));
            return Ok(());
        }
        let ty = self.ty(node).unwrap_or(RustType::None);
        let (id, _) = self.attribute_storage(class.index, name, ty);
        self.push(if class.extended {
            quote!({ let object = &#receiver; object.#id().delete(object.class(), #name)?; })
        } else {
            let description = description(class.index);
            quote!(#receiver.#id.delete(&#description, #name)?;)
        });
        Ok(())
    }
}

// What an assignment to an attribute sets it on.
enum Target {
    Class(usize),
    // A class that a value holds, one of these.
    Held(TokenStream, Vec<usize>),
    Object(TokenStream, &'static Class),
    // An object of one of several classes, which each define the attribute.
    Union(TokenStream, &'static Union),
    // The exception, with the attribute that a built-in class defines.
    Exception(Typed, Attribute),
}

// The place of the field `id` of an object of `class`.
fn field(receiver: &TokenStream, class: &'static Class, id: &Ident) -> TokenStream {
    if class.extended {
        quote!(#receiver.#id())
    } else {
        quote!(#receiver.#id)
    }
}
