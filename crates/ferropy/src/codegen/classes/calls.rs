//! Emit class construction, method calls, `super()` calls and decorated calls.

use std::iter;

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;

use super::{CALL, ClassGuard, new, original};
use crate::codegen::{
    Emitter, Signature, Unsupported, calls, class_values,
    dispatch::{Callee, Passed, Selector},
    expr::{self, Typed},
    imports,
    invocation::Receiver,
    operands::{self, CallSite, Operand},
    projection::Consumption,
    sequence::Sequence,
    state::Kind,
    stored,
};
use ferropy_hir::dunder::Dunder;
use ferropy_hir::query::{HirLookup as Lookup, Role};
use ferropy_hir::rust_type::{Class, Receivers, RustType, Union};
use ferropy_hir::span::{Offset, Spanned};
use ferropy_hir::syntax::{AttrNode, CallNode, ExprNode};

impl Emitter<'_> {
    // Emit a call that builds an object or calls a method the program
    // defines, or return `None` for any other call.
    pub(in crate::codegen) fn class_call(
        &mut self,
        call: CallNode<'_>,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let called = self.called_class(call, inferred)?;
        let inferred = self.result_type(inferred);
        called
            .map(|value| calls::specialized(value, inferred))
            .transpose()
    }

    fn called_class(&mut self, call: CallNode<'_>, inferred: RustType) -> Result<Option<Typed>> {
        let func = call.func();
        if let Some(attr) = func.as_attr()
            && self.resolve().is_super(attr.value())
        {
            return self.super_call(call, attr, inferred);
        }
        if let Some(called) = self.initialize_exception(call)? {
            return Ok(Some(called));
        }
        if self.union_of(func).is_some() || matches!(self.class_of(func)?, Some((_, false))) {
            return self.called_object(call, inferred).map(Some);
        }
        if let Some((class, true)) = self.class_of(func)? {
            let ClassGuard::Declared(guard) = self.class_guard(func, "calling")? else {
                return self.undeclared_class(&call, inferred).map(Some);
            };
            let object = self.construct(call, class, inferred)?;
            return Ok(Some(imports::guarded(guard, object)));
        }
        let Some(attr) = func.as_attr() else {
            return Ok(None);
        };
        let receiver = Operand::from_node(attr.value());
        if let Some(classes) = self.held_classes(&receiver) {
            return self.call_through_class(
                CallSite::from_node(call),
                &receiver,
                attr.attr(),
                &classes,
                inferred,
            );
        }
        if let Some(union) = self.union_of(attr.value()) {
            return self.called_union_method(call, attr, union, inferred);
        }
        let Some((class, on_class)) = self.class_of(attr.value())? else {
            return Ok(None);
        };
        let name = self.classes.mangled(self.defining, attr.attr());
        let dunder = name.parse::<Dunder>().ok();
        let text = dunder.filter(|dunder| dunder.converts_to_text());
        let role = match self.classes.lookup(class, &name) {
            Lookup::Function { role, .. } => Some(role),
            // What `object` or a built-in exception defines.
            Lookup::Instance if dunder == Some(Dunder::Init) => None,
            Lookup::Instance | Lookup::Exception(_) if text.is_some() => None,
            Lookup::Exception(_)
                if !on_class && matches!(name.as_str(), "split" | "subgroup" | "derive") =>
            {
                let args = call.args_vec();
                return self.group_method(attr, &args, inferred).map(Some);
            }
            _ if self.held_function(call) => return Ok(None),
            _ => None,
        };
        if on_class {
            let ClassGuard::Declared(guard) = self.class_guard(attr.value(), "reading")? else {
                return self.undeclared_class(&call, inferred).map(Some);
            };
            return self
                .unbound_call(call, guard, class, &name, inferred)
                .map(Some);
        }
        if let Some(text) = text {
            let (value, class) = self.object(attr.value())?;
            return self.text_call(call, &value, class, text).map(Some);
        }
        let Some(role) = role else {
            return self.undeclared_class(&call, inferred).map(Some);
        };
        if self.classes.is_metaclass(class) {
            return self.called_metaclass_method(call, attr, class, &name, inferred);
        }
        let (value, class) = self.object(attr.value())?;
        if self.decorated(class, &name) {
            let selector = Selector::Object(Receivers::Class(class));
            let object = (attr.value(), (value, selector));
            return self.call_decorated(call, &name, object, inferred).map(Some);
        }
        let Some(mut targets) = self.targets(class, &name, |concrete| concrete) else {
            return self.undeclared_class(&call, inferred).map(Some);
        };
        let label = original(&targets[0].sig.name).to_owned();
        if class.extended {
            if let Some(sig) = shared_target(&targets, class) {
                let receiver = Receiver::Object(attr.value(), (value, RustType::Object(class)));
                return self.invoke_on(call, sig, &label, &receiver).map(Some);
            }
            let selector = Selector::Object(Receivers::Class(class));
            return self
                .invoke_dispatched(call, &label, (attr.value(), (value, selector)), &targets)
                .map(Some);
        }
        let sig = targets.remove(0).sig;
        if role == Role::Method {
            let receiver = Receiver::Object(attr.value(), (value, RustType::Object(class)));
            return self.invoke_on(call, sig, &label, &receiver).map(Some);
        }
        let effects = (!self.stable(attr.value())).then(|| quote!(#value;));
        let called = self.invoke(call, sig, &label)?;
        Ok(Some(imports::guarded(effects, called)))
    }

    fn called_metaclass_method(
        &mut self,
        call: CallNode<'_>,
        attr: AttrNode<'_>,
        class: usize,
        name: &str,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let (value, _) = self.borrowed(attr.value())?;
        let Lookup::Function { owner, role, .. } = self.classes.lookup(class, name) else {
            return self.undeclared_class(&call, inferred).map(Some);
        };
        let Some(sig) = self.method_signature(owner, class, name, role) else {
            return self.undeclared_class(&call, inferred).map(Some);
        };
        let label = original(&sig.name).to_owned();
        if role == Role::Method {
            let receiver = Receiver::This((value, RustType::Class));
            return self.invoke_on(call, sig, &label, &receiver).map(Some);
        }
        self.invoke(call, sig, &label).map(Some)
    }

    // Call the method `attr` of an object of one of a union's classes. Return
    // `None` if a class lacks it.
    fn called_union_method(
        &mut self,
        call: CallNode<'_>,
        attr: AttrNode<'_>,
        union: &'static Union,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let name = self.classes.mangled(self.defining, attr.attr());
        let concrete = self.classes.concrete(Receivers::Union(union));
        // A decorated method or a function held in an attribute is called
        // as a value, which the class of each member decides.
        let tagged = concrete.iter().any(|&class| {
            matches!(
                self.classes.lookup(class, &name),
                Lookup::Function { owner, role, .. }
                    if self.classes.is_dynamic_method(owner, role, &name)
            ) || matches!(
                self.classes.lookup(class, &name),
                Lookup::Instance | Lookup::Value { .. }
            )
        });
        if tagged {
            let (value, receivers) = self.object_receivers(attr.value())?;
            let object = (attr.value(), (value, Selector::Object(receivers)));
            return self.call_decorated(call, &name, object, inferred).map(Some);
        }
        let methods = concrete
            .iter()
            .all(|&class| matches!(self.classes.lookup(class, &name), Lookup::Function { .. }));
        if !methods {
            if matches!(name.as_str(), "split" | "subgroup" | "derive")
                && concrete.iter().all(|&class| self.classes.is_group(class))
            {
                let args = call.args_vec();
                return self.group_method(attr, &args, inferred).map(Some);
            }
            return Ok(None);
        }
        self.union_call(call, attr, union, inferred).map(Some)
    }

    // Call the method `attr` of an object of one of a union's classes. Each
    // class's method is found by the same rules as for one class, and the call
    // runs the method of the class that the object has.
    fn union_call(
        &mut self,
        call: CallNode<'_>,
        attr: AttrNode<'_>,
        union: &'static Union,
        inferred: RustType,
    ) -> Result<Typed> {
        let name = self.classes.mangled(self.defining, attr.attr());
        let Some(targets) = self.union_targets(union, &name) else {
            return self.undeclared_class(&call, inferred);
        };
        let label = original(&targets[0].sig.name).to_owned();
        let (value, receivers) = self.object_receivers(attr.value())?;
        let object = (attr.value(), (value, Selector::Object(receivers)));
        self.invoke_dispatched(call, &label, object, &targets)
    }

    // Call the `__call__` of the object that `call` calls, which takes the
    // arguments of the call as a method takes them.
    fn called_object(&mut self, call: CallNode<'_>, inferred: RustType) -> Result<Typed> {
        let func = call.func();
        if let Some(union) = self.union_of(func) {
            let Some(targets) = self.union_targets(union, CALL) else {
                return self.undeclared_class(&call, inferred);
            };
            let label = original(&targets[0].sig.name).to_owned();
            let (value, receivers) = self.object_receivers(func)?;
            let object = (func, (value, Selector::Object(receivers)));
            return self.invoke_dispatched(call, &label, object, &targets);
        }
        let (value, class) = self.object(func)?;
        let Some(mut targets) = self.targets(class, CALL, |concrete| concrete) else {
            return self.undeclared_class(&call, inferred);
        };
        let label = original(&targets[0].sig.name).to_owned();
        if class.extended {
            let selector = Selector::Object(Receivers::Class(class));
            let object = (func, (value, selector));
            return self.invoke_dispatched(call, &label, object, &targets);
        }
        let sig = targets.remove(0).sig;
        let receiver = Receiver::Object(func, (value, RustType::Object(class)));
        self.invoke_on(call, sig, &label, &receiver)
    }

    // Report whether an object of `class` can have a decorated or runtime-replaced method `name`.
    fn decorated(&self, class: &'static Class, name: &str) -> bool {
        self.classes.family(class.index).any(|class| {
            matches!(
                self.classes.lookup(class, name),
                Lookup::Function { owner, role, .. }
                    if self.classes.is_dynamic_method(owner, role, name)
            )
        })
    }

    // Read the function that an object holds in its attribute `name`, as an
    // `Option` that is empty for a class that defines a method instead. Return
    // `None` when every class defines a method.
    fn read_held(
        &mut self,
        node: &impl Spanned,
        object: &TokenStream,
        selector: Selector,
        name: &str,
    ) -> Result<Option<TokenStream>> {
        let holds = |lookup| matches!(lookup, Lookup::Instance | Lookup::Value { .. });
        let concrete = match selector {
            Selector::Object(receivers) => self.classes.concrete(receivers),
            Selector::Class(classes) => classes.to_vec(),
        };
        if !concrete
            .into_iter()
            .any(|class| holds(self.classes.lookup(class, name)))
        {
            return Ok(None);
        }
        let ty = RustType::Function.optional();
        let (held, _) =
            self.select(node.start(), object, selector, |scope, concrete, object| {
                if !holds(scope.classes.lookup(concrete, name)) {
                    return Ok((quote!(None), ty));
                }
                if let Selector::Class(_) = selector {
                    let function = RustType::Function;
                    let (read, _) =
                        scope.read_class(node, concrete, name, function, Consumption::Typed)?;
                    return Ok((quote!(Some(#read)), ty));
                }
                let RustType::Object(class) = scope.program.classes.exact(concrete) else {
                    unreachable!("a class has objects");
                };
                let receiver = (&object, class);
                let function = RustType::Function;
                let (read, _) =
                    scope.read_member(node, receiver, name, function, Consumption::Typed)?;
                Ok((quote!(Some(#read)), ty))
            })?;
        Ok(Some(held))
    }

    // Call the method `name` of an object, which some of its classes decorate
    // or hold as a function. Each class calls its own, and a method of a
    // class that takes no object is called with the arguments alone.
    pub(in crate::codegen) fn call_decorated(
        &mut self,
        call: CallNode<'_>,
        name: &str,
        (object, (value, selector)): (ExprNode<'_>, (TokenStream, Selector)),
        inferred: RustType,
    ) -> Result<Typed> {
        let mut statements = Sequence::default();
        let object = statements.hold_code(self.stable(object), "object", value);
        // Python reads the attribute before it evaluates the arguments, which can
        // store another function in it.
        if let Some(held) = self.read_held(&call, &object, selector, name)? {
            statements.bind("held", held);
        }
        let passing = match self.passing(call)? {
            stored::Passing::Values { values, names } => {
                let held = values.into_iter().enumerate();
                let held = held.map(|(i, value)| statements.bind(&format!("a{i}"), value));
                let values = held.collect();
                stored::Passing::Values { values, names }
            }
            stored::Passing::Merged(merged) => {
                statements.run(quote!(let mut rest = rt::arguments::Arguments::new(#name);));
                statements.run(merged.into_iter().collect());
                stored::Passing::Merged(Vec::new())
            }
        };
        let at = call.start();
        let called = self.select(at, &object, selector, |scope, concrete, object| match scope
            .classes
            .lookup(concrete, name)
        {
            Lookup::Function { owner, role, .. }
                if scope.classes.is_dynamic_method(owner, role, name) =>
            {
                let (function, _) = scope.class_value(owner, name, RustType::Function);
                // Reading a function through its class binds no object.
                let object = matches!(selector, Selector::Object(_)).then(|| {
                    let ty = scope.program.classes.exact(concrete);
                    expr::boxed((quote!(#object.clone()), ty))
                });
                let callee = quote!(rt::Global::get(&#function));
                Ok((passing.call(&callee, object), RustType::Value))
            }
            Lookup::Function { owner, role, .. } => {
                let Some(sig) = scope.method_signature(owner, concrete, name, role) else {
                    return scope.undeclared_class(&call, inferred);
                };
                let object = (role == Role::Method).then_some((object, concrete));
                scope.call_tagged(sig, object, &passing, at)
            }
            Lookup::Instance | Lookup::Value { .. } => {
                let callee = quote!(rt::object::present(held.as_ref())?);
                Ok((passing.call(&callee, None), RustType::Value))
            }
            _ => scope.undeclared_class(&call, inferred),
        })?;
        let (code, ty) = expr::checked(expr::boxed(called), inferred)?;
        Ok((statements.value(code), ty))
    }

    #[allow(clippy::too_many_arguments)]
    fn metaclass_method_call(
        &mut self,
        call: CallNode<'_>,
        class: usize,
        meta: usize,
        owner: usize,
        role: Role,
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        if self.classes.is_dynamic_method(owner, role, name) {
            let passing = self.passing(call)?;
            let (function, _) = self.class_value(owner, name, RustType::Function);
            let cls = expr::boxed((class_values::program_class(class), RustType::Class));
            let code = passing.bound_in_place(&quote!(rt::Global::get(&#function)), cls, name);
            return expr::checked(code, inferred);
        }
        let Some(sig) = self.method_signature(owner, meta, name, role) else {
            return self.undeclared_class(&call, inferred);
        };
        let receiver = if role == Role::Method {
            Receiver::This((class_values::program_class(class), RustType::Class))
        } else {
            Receiver::None
        };
        let label = original(&sig.name).to_owned();
        self.invoke_on(call, sig, &label, &receiver)
    }

    // Call a function that a class names, such as `Class.method(object)`,
    // after `guard`.
    pub(in crate::codegen) fn unbound_call(
        &mut self,
        call: CallNode<'_>,
        guard: Option<TokenStream>,
        class: usize,
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        let dunder = name.parse::<Dunder>().ok();
        let called = match self.classes.lookup(class, name) {
            Lookup::Function { owner, role, .. }
                if self.classes.is_dynamic_method(owner, role, name) =>
            {
                let passing = self.passing(call)?;
                let (function, _) = self.class_value(owner, name, RustType::Function);
                let code = passing.evaluated(&quote!(rt::Global::get(&#function)));
                expr::checked(code, inferred)?
            }
            Lookup::Function {
                owner,
                role: Role::Method,
                ..
            } => {
                let Some(object) = call.args().next() else {
                    return Err(without_object(call));
                };
                if object.is_starred() {
                    return Err(without_object(call));
                }
                let (value, own) = self.object(object)?;
                // `Self` of a class method names an object of the class that
                // defines it, and `cls` can be a class that inherits from that.
                let own = RustType::Object(own);
                let base = self.classes.object(owner);
                let narrows = expr::casts(own, base);
                let value = if narrows {
                    quote!((#value).clone())
                } else {
                    value
                };
                let (value, RustType::Object(own)) = expr::cast((value, own), base)? else {
                    unreachable!("an object stays one")
                };
                let Some(targets) = self.targets(own, name, |_| class) else {
                    return self.undeclared_class(&call, inferred);
                };
                let label = original(&targets[0].sig.name).to_owned();
                if !narrows
                    && let Some(sig) = match targets.as_slice() {
                        [target] => Some(target.sig.clone()),
                        _ => shared_target(&targets, own),
                    }
                {
                    return Ok(imports::guarded(guard, self.invoke(call, sig, &label)?));
                }
                // The object is the first argument of the call, not a receiver.
                let mut targets = targets;
                for target in &mut targets {
                    target.passed = Passed::Explicit;
                }
                let selector = Selector::Object(Receivers::Class(own));
                let object = (object, (value, selector));
                self.invoke_dispatched(call, &label, object, &targets)?
            }
            Lookup::Function { owner, role, .. } => {
                let Some(sig) = self.method_signature(owner, class, name, role) else {
                    return self.undeclared_class(&call, inferred);
                };
                let label = original(&sig.name).to_owned();
                self.invoke(call, sig, &label)?
            }
            Lookup::Exception(builtin) if dunder == Some(Dunder::Init) => {
                self.initialize_first(call, builtin)?
            }
            Lookup::Instance if dunder == Some(Dunder::Init) => match call.args().next() {
                Some(object) if !object.is_starred() => {
                    let held = self.hold(object)?;
                    let called = self.initialize_object(call, 1, inferred)?;
                    imports::guarded(held, called)
                }
                _ => return Err(without_object(call)),
            },
            Lookup::Instance
                if let Some((meta, Lookup::Function { owner, role, .. })) =
                    self.classes.lookup_metaclass(class, name) =>
            {
                self.metaclass_method_call(call, class, meta, owner, role, name, inferred)?
            }
            Lookup::Instance | Lookup::Exception(_)
                if let Some(text) = dunder.filter(|dunder| dunder.converts_to_text()) =>
            {
                let args = call.args_vec();
                match args.as_slice() {
                    [object]
                        if !object.is_starred()
                            && matches!(self.ty(object)?, RustType::Object(_)) =>
                    {
                        let (value, own) = self.object(*object)?;
                        self.dispatch(
                            call.start(),
                            &value,
                            Receivers::Class(own),
                            |_, _, object| Ok(default_text(&object, text)),
                        )?
                    }
                    _ => return Err(without_object(call)),
                }
            }
            _ => return self.undeclared_class(&call, inferred),
        };
        Ok(imports::guarded(guard, called))
    }

    // Call the `__str__` or `__repr__` of an object of `class`.
    fn text_call(
        &mut self,
        call: CallNode<'_>,
        receiver: &TokenStream,
        class: &'static Class,
        name: Dunder,
    ) -> Result<Typed> {
        self.dispatch(
            call.start(),
            receiver,
            Receivers::Class(class),
            |scope, concrete, object| {
                let Lookup::Function { owner, .. } = scope.classes.lookup(concrete, name.into())
                else {
                    return Ok(default_text(&object, name));
                };
                let sig = scope.method_signature(owner, concrete, name.into(), Role::Method);
                let Some(sig) = sig else {
                    return scope.undeclared_class(&call, RustType::String);
                };
                scope.accessor(call.start(), sig, &object, concrete, Vec::new())
            },
        )
    }

    // The object that the method being emitted runs for, which `super()`
    // reads from the first parameter.
    pub(super) fn this(&mut self, node: &impl Spanned, owned: bool) -> Result<Typed> {
        let class = self.class.expect("a method has a class");
        let object = if self.classes.is_metaclass(class) {
            RustType::Class
        } else {
            self.classes.exact(class)
        };
        self.first_parameter(node.range(), owned)
            .filter(|(_, ty)| *ty == object)
            .ok_or_else(|| {
                Unsupported::operation(
                    node,
                    "`super()` after the method rebinds its first parameter",
                )
            })
    }

    // Call `object.__init__`, which does nothing but reject any argument after
    // the `leading` ones.
    fn initialize_object(
        &mut self,
        call: CallNode<'_>,
        leading: usize,
        inferred: RustType,
    ) -> Result<Typed> {
        let done = (quote!(()), RustType::None);
        if call.args().count() == leading && !call.has_keywords() {
            return Ok(done);
        }
        match self.pass_nothing(call, "object.__init__", leading)? {
            Some(checks) => Ok(imports::guarded(Some(checks), done)),
            None => self.undeclared_class(&call, inferred),
        }
    }

    // Call a function that `super()` finds in a base class.
    fn super_call(
        &mut self,
        call: CallNode<'_>,
        attr: AttrNode<'_>,
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let (Some(class), Some(defining)) = (self.class, self.defining) else {
            bail!("{}: super() outside a class", self.location(call.start()));
        };
        let name = self.classes.mangled(self.defining, attr.attr());
        let dunder = name.parse::<Dunder>().ok();
        let called = match self.classes.lookup_after(class, defining, &name) {
            Lookup::Function { owner, role, .. }
                if self.classes.is_dynamic_method(owner, role, &name) =>
            {
                let object = expr::boxed(self.this(&attr, true)?);
                let passing = self.passing(call)?;
                let (function, _) = self.class_value(owner, &name, RustType::Function);
                let callee = quote!(rt::Global::get(&#function));
                let code = passing.bound_in_place(&callee, object, name.as_str());
                expr::checked(code, inferred)
            }
            Lookup::Function { owner, role, .. } => {
                let Some(sig) = self.method_signature(owner, class, &name, role) else {
                    return self.undeclared_class(&call, inferred).map(Some);
                };
                let receiver = if role == Role::Method {
                    let owned = !sig.borrowed[0] || sig.params[0] != self.classes.exact(class);
                    Receiver::This(self.this(&attr, owned)?)
                } else {
                    Receiver::None
                };
                let label = original(&sig.name).to_owned();
                self.invoke_super(call, sig, &label, &receiver, class != defining)
            }
            Lookup::Exception(builtin) if dunder == Some(Dunder::Init) => {
                let object = self.this(&attr, false)?;
                let args = call.args_vec();
                self.initialize(&object, builtin, &args)
            }
            Lookup::Instance
                if self.classes.is_metaclass(class) && dunder == Some(Dunder::Call) =>
            {
                let (cls, _) = self.this(&attr, false)?;
                let passing = self.passing(call)?;
                expr::checked(passing.evaluated_type(&cls), inferred)
            }
            Lookup::Instance if self.classes.is_metaclass(class) && dunder == Some(Dunder::New) => {
                let mut effects = TokenStream::new();
                for arg in call.args() {
                    let (val, _) = self.expr(arg)?;
                    effects.extend(quote!(let _ = #val;));
                }
                for kw in call.keywords() {
                    let (val, _) = self.expr(kw.value())?;
                    effects.extend(quote!(let _ = #val;));
                }
                let created = (quote!({ #effects rt::Class::creating()? }), RustType::Class);
                let code = self.converted(created, inferred, call.start())?;
                Ok((code, inferred))
            }
            Lookup::Instance
                if self.classes.is_metaclass(class) && dunder == Some(Dunder::Init) =>
            {
                let mut effects = TokenStream::new();
                for arg in call.args() {
                    let (val, _) = self.expr(arg)?;
                    effects.extend(quote!(let _ = #val;));
                }
                for kw in call.keywords() {
                    let (val, _) = self.expr(kw.value())?;
                    effects.extend(quote!(let _ = #val;));
                }
                Ok((quote!({ #effects }), RustType::None))
            }
            Lookup::Instance if dunder == Some(Dunder::Init) => {
                self.initialize_object(call, 0, inferred)
            }
            Lookup::Instance | Lookup::Exception(_) if dunder == Some(Dunder::InitSubclass) => {
                self.end_init_subclass(call, inferred)
            }
            Lookup::Instance | Lookup::Exception(_)
                if let Some(text) = dunder.filter(|dunder| dunder.converts_to_text()) =>
            {
                let (object, _) = self.this(&attr, false)?;
                Ok(default_text(&object, text))
            }
            Lookup::Exception(_) if matches!(name.as_str(), "split" | "subgroup" | "derive") => {
                let (object, _) = self.this(&attr, true)?;
                let args = call.args_vec();
                self.super_group_method(attr, &object, &args, inferred)
            }
            _ if self.held_function(call) => return Ok(None),
            _ => self.undeclared_class(&call, inferred),
        };
        called.map(Some)
    }

    // Report whether a call calls a value that is a function.
    fn held_function(&self, call: CallNode<'_>) -> bool {
        matches!(self.ty(call.func()), Ok(RustType::Function))
    }

    // An override can return a narrower type than the method it replaces, and
    // a copied method calls the override directly. Give the value the type
    // that ty saw where the method was defined.
    pub(in crate::codegen) fn widened(
        &self,
        value: Typed,
        inferred: RustType,
        at: Offset,
    ) -> Result<Typed> {
        let narrower = value.1 != inferred
            && (inferred == RustType::Iterable || inferred.join(value.1) == inferred);
        if self.class == self.defining || !narrower {
            return Ok(value);
        }
        let none = value.1 == RustType::None;
        let mut code = self.converted(value, inferred, at)?;
        // A `None` alone does not tell Rust its type.
        if none && matches!(inferred, RustType::Optional(_)) {
            code = quote!(<#inferred>::from(#code));
        }
        Ok((code, inferred))
    }

    // The statement that holds the value of `expr` until the end of a call, if
    // evaluating it has any effect.
    fn hold(&mut self, expr: ExprNode<'_>) -> Result<Option<TokenStream>> {
        if self.stable(expr) {
            return Ok(None);
        }
        let (value, _) = self.expr(expr)?;
        Ok(Some(quote!(let object = #value;)))
    }

    pub(in crate::codegen) fn construct_empty(
        &mut self,
        expr: ExprNode<'_>,
        class: usize,
        inferred: RustType,
    ) -> Result<Typed> {
        if let Some(meta) = self.classes.metaclass(class)
            && let Lookup::Function { owner, role, .. } =
                self.classes.lookup(meta, Dunder::Call.into())
        {
            self.call_later([class], &expr);
            let Some(sig) = self.method_signature(owner, meta, Dunder::Call.into(), role) else {
                return self.undeclared_class(&expr, inferred);
            };
            let label = self.classes.entries[class].name.clone();
            let receiver = Receiver::This((class_values::program_class(class), RustType::Class));
            let called = self.invoke_empty(&expr, sig, &label, &receiver)?;
            return if called.1 == inferred {
                Ok(called)
            } else {
                expr::checked(expr::boxed(called), inferred)
            };
        }
        if self.classes.entries[class].enumeration.is_some() {
            return self.member_by_value(&expr, &[], &[], class);
        }
        let (owner, role) = match self.classes.lookup(class, Dunder::Init.into()) {
            Lookup::Function { owner, role, .. } => (owner, role),
            Lookup::Instance => return Ok((new(class), self.classes.exact(class))),
            Lookup::Exception(builtin) => return self.instantiate(class, builtin, &[]),
            _ => return self.undeclared_class(&expr, inferred),
        };
        let Some(sig) = self.method_signature(owner, class, Dunder::Init.into(), role) else {
            return self.undeclared_class(&expr, inferred);
        };
        let label = self.classes.entries[class].name.clone();
        self.invoke_empty(&expr, sig, &label, &Receiver::New(class))
    }

    pub(in crate::codegen) fn construct(
        &mut self,
        call: CallNode<'_>,
        class: usize,
        inferred: RustType,
    ) -> Result<Typed> {
        if let Some(meta) = self.classes.metaclass(class)
            && let Lookup::Function { owner, role, .. } =
                self.classes.lookup(meta, Dunder::Call.into())
        {
            self.call_later([class], &call);
            let Some(sig) = self.method_signature(owner, meta, Dunder::Call.into(), role) else {
                return self.undeclared_class(&call, inferred);
            };
            let label = self.classes.entries[class].name.clone();
            let receiver = Receiver::This((class_values::program_class(class), RustType::Class));
            let called = self.invoke_on(call, sig, &label, &receiver)?;
            return if called.1 == inferred {
                Ok(called)
            } else {
                expr::checked(expr::boxed(called), inferred)
            };
        }
        if self.classes.entries[class].enumeration.is_some() {
            let pos = operands::call_positional_args(call);
            let kw = operands::call_keyword_args(call);
            return self.member_by_value(&call, &pos, &kw, class);
        }
        let (owner, role) = match self.classes.lookup(class, Dunder::Init.into()) {
            Lookup::Function { owner, role, .. } => (owner, role),
            Lookup::Instance if call.is_empty_args() => {
                return Ok((new(class), self.classes.exact(class)));
            }
            Lookup::Instance => {
                let name = self.classes.entries[class].name.as_str();
                let Some(checks) = self.pass_nothing(call, name, 0)? else {
                    return self.undeclared_class(&call, inferred);
                };
                let object = (new(class), self.classes.exact(class));
                return Ok(imports::guarded(Some(checks), object));
            }
            Lookup::Exception(builtin) => {
                let args = call.args_vec();
                return self.instantiate(class, builtin, &args);
            }
            _ => return self.undeclared_class(&call, inferred),
        };
        let Some(sig) = self.method_signature(owner, class, Dunder::Init.into(), role) else {
            return self.undeclared_class(&call, inferred);
        };
        let label = self.classes.entries[class].name.clone();
        self.invoke_on(call, sig, &label, &Receiver::New(class))
    }

    // Call an accessor of a property with the instance at `receiver`.
    pub(in crate::codegen) fn accessor(
        &mut self,
        at: Offset,
        sig: Signature,
        receiver: &TokenStream,
        class: usize,
        mut values: Vec<Typed>,
    ) -> Result<Typed> {
        let object_ty = self.classes.exact(class);
        let object = if sig.borrowed[0] && sig.params[0] == object_ty {
            receiver.clone()
        } else {
            quote!(#receiver.clone())
        };
        let object = (object, object_ty);
        // A call that gives no argument for a parameter passes its default.
        for index in values.len() + 1..sig.params.len() {
            values.push(match sig.kind(index) {
                Some(Kind::Variadic) => (quote!(PyTuple::new(Vec::new())), RustType::Tuple),
                Some(Kind::Keywords) => (quote!(PyDict::new()), RustType::Dict),
                _ => self.fallback(&sig, index, at)?,
            });
        }
        let arguments: Vec<_> = iter::once(object)
            .chain(values)
            .map(|value| Some((at, value)))
            .collect();
        let count = arguments.len();
        if sig.params.len() != count {
            bail!("{}: accessor with other parameters", self.location(at));
        }
        self.call_copy(sig, arguments, &vec![true; count], &vec![None; count])
    }
}

// Call the `__str__` or `__repr__` that a class without its own inherits from
// a built-in class.
fn default_text(object: &TokenStream, dunder: Dunder) -> Typed {
    let text = if dunder == Dunder::Repr {
        quote!(#object.default_repr()?)
    } else {
        quote!(#object.default_str()?)
    };
    (text, RustType::String)
}

fn without_object(call: CallNode<'_>) -> anyhow::Error {
    Unsupported::operation(
        &call,
        "calling a method of a class without the object as the first positional argument",
    )
}

// When every target in `targets` resolves to the same shared family method
// whose `self` parameter holds `class`, return its signature for a direct call.
fn shared_target(targets: &[Callee], class: &'static Class) -> Option<Signature> {
    let first = targets.first()?;
    if first.passed != Passed::Bound {
        return None;
    }
    let Some(RustType::Object(base)) = first.sig.params.first() else {
        return None;
    };
    if !base.holds(class) {
        return None;
    }
    targets
        .iter()
        .all(|target| {
            target.passed == Passed::Bound
                && target.sig.module == first.sig.module
                && target.sig.name == first.sig.name
        })
        .then(|| first.sig.clone())
}
