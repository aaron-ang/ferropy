//! Emit the methods that `dataclass` or `Enum` adds to a class: the functions that code
//! and the runtime call as if the class's body defined them.

use std::rc::Rc;

use anyhow::{Context, Result};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Emitter, Signature, Unsupported,
    classes::{copy_key, method_key},
    comparisons::order,
    defaults::default_key,
    expr,
    functions::{boundary, held, wide_id},
    operands::Operand,
    ordering,
    projection::Consumption,
    state::{Fallback, Kind},
    stmt,
};
use ferropy_hir::dunder::Dunder;
use ferropy_hir::handles::ExprHandle;
use ferropy_hir::ops::{HirCmpOp, HirPythonVersion};
use ferropy_hir::query::{
    DataclassDefault as Default, DataclassField as Field, HirLookup, OrderRejection, QueryContext,
    Role,
};
use ferropy_hir::rust_type::{Class, RustType};
use ferropy_hir::span::{Offset, Span, Spanned};

// The methods that a dataclass or an enumeration can generate.
const METHODS: [Dunder; 10] = [
    Dunder::Init,
    Dunder::Repr,
    Dunder::Str,
    Dunder::Format,
    Dunder::Eq,
    Dunder::Lt,
    Dunder::Le,
    Dunder::Gt,
    Dunder::Ge,
    Dunder::Hash,
];

// What a statement in the body of a dataclass gives a field.
pub(super) enum Given<'a> {
    // The value of the class attribute.
    Value(Operand<'a>),
    // A function that makes the value for each object, or nothing.
    Other,
}

impl<'a> Emitter<'a> {
    // Declare the methods that the class at `index` generates, with a copy for
    // each class that inherits from it.
    pub(super) fn declare_generated(&mut self, index: usize, last_effect: Offset) -> Result<()> {
        for name in METHODS {
            if !self.classes.generates(index, name) {
                continue;
            }
            for concrete in self.classes.family(index).collect::<Vec<_>>() {
                match self.generated_signature(index, concrete, name, last_effect) {
                    Ok(signature) => {
                        Rc::make_mut(&mut self.functions).insert(signature.name.clone(), signature);
                    }
                    // The gate reports what the class holds.
                    Err(_) if self.shared.rejected() => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    fn generated_signature(
        &mut self,
        index: usize,
        concrete: usize,
        name: Dunder,
        last_effect: Offset,
    ) -> Result<Signature> {
        let object = self.classes.exact(concrete);
        let key = method_key(&self.classes.entries[index].key, name.into(), Role::Method);
        // Fields can have the name `self`, which no keyword gives the object.
        let mut signature = Signature {
            module: self.module,
            name: copy_key(key.clone(), index, concrete),
            last_effect,
            index: self.functions.len(),
            block: false,
            captures: Vec::new(),
            params: vec![object],
            annotated: vec![(object, None)],
            borrowed: vec![true],
            names: vec![Some(("self".to_owned(), Kind::PositionalOnly))],
            class_parameter: None,
            defaults: vec![None],
            returns: RustType::None,
            needs_wide: false,
            stored: false,
            coroutine: None,
        };
        let (kind, fields) = match name {
            Dunder::Repr | Dunder::Str => {
                signature.returns = RustType::String;
                return Ok(signature);
            }
            Dunder::Format => {
                signature.returns = RustType::String;
                signature.params.push(RustType::String);
                signature.annotated.push((RustType::String, None));
                signature.borrowed.push(true);
                let spec = ("format_spec".to_owned(), Kind::Positional);
                signature.names.push(Some(spec));
                signature.defaults.push(None);
                return Ok(signature);
            }
            Dunder::Hash => {
                signature.returns = RustType::Int;
                return Ok(signature);
            }
            Dunder::Eq | Dunder::Lt | Dunder::Le | Dunder::Gt | Dunder::Ge => {
                signature.returns = RustType::Bool.optional();
                (Kind::PositionalOnly, Vec::new())
            }
            _ => (Kind::Positional, self.classes.field_parameters(index)),
        };
        if kind == Kind::PositionalOnly {
            signature.params.push(RustType::Value);
            signature.annotated.push((RustType::Value, None));
            signature.borrowed.push(true);
            signature.names.push(Some(("other".to_owned(), kind)));
            signature.defaults.push(None);
        }
        for field in fields {
            let mut ty = self.field_type(field)?;
            let admitted = self
                .frontend
                .admitted(self.field_context(field), field.annotation.into(), false)
                .map(expr::render_admitted);
            signature.annotated.push((ty, admitted));
            let default =
                self.field_default(index, field, &mut ty, default_key(&key, &field.name))?;
            signature.params.push(ty);
            signature.borrowed.push(false);
            let kind = if field.keyword_only {
                Kind::KeywordOnly
            } else {
                kind
            };
            signature.names.push(Some((field.name.clone(), kind)));
            signature.defaults.push(default);
        }
        Ok(signature)
    }

    // Where the annotation and the default of `field` have a meaning: in the class
    // that declares it, which can be in another module.
    fn field_context(&self, field: &Field) -> QueryContext {
        QueryContext {
            module: self.classes.entries[field.owner].module,
            class: Some(field.owner),
            defining: Some(field.owner),
        }
    }

    // The type of the values of `field`.
    fn field_type(&self, field: &Field) -> Result<RustType> {
        let context = self.field_context(field);
        let ty = self.frontend.annotation_type(context, field.annotation)?;
        Ok(held(ty))
    }

    // Find how a call of the class at `index` takes the default of `field`, which
    // `key` names in the module state, and widen `ty` to hold it.
    fn field_default(
        &mut self,
        index: usize,
        field: &Field,
        ty: &mut RustType,
        key: String,
    ) -> Result<Option<Fallback>> {
        Ok(match field.default {
            Default::Required => None,
            // The class statement copies the default of the base class.
            Default::Value(value) if field.owner != index => {
                let given = self.frontend.ty(self.field_context(field), value.into())?;
                if ty.join(given) != *ty {
                    *ty = boundary(*ty);
                }
                Some(Fallback::Stored(key))
            }
            // `__set_name__` can replace any value that the class holds.
            Default::Value(value)
                if self.syntax.expr(value).is_constant() && self.classes.names_values() =>
            {
                if ty.join(self.ty(value)?) != *ty {
                    *ty = boundary(*ty);
                }
                Some(Fallback::Stored(key))
            }
            Default::Value(value) => Some(self.declare_default(
                &Operand::Expr(self.syntax.expr(value)),
                ty,
                key,
                None,
            )?),
            Default::Factory(factory) => Some(match self.empty_container(field, factory) {
                Some(value) => Fallback::Constant(value),
                None => Fallback::Called(key),
            }),
        })
    }

    // The container that a call of the `factory` of `field` makes, if it names a
    // built-in class.
    fn empty_container(&self, field: &Field, factory: ExprHandle) -> Option<expr::Typed> {
        let context = self.field_context(field);
        Some(match self.frontend.dataclass_container(context, factory)? {
            "list" => (quote!(PyList::new(Vec::new())), RustType::List),
            "dict" => (quote!(PyDict::new()), RustType::Dict),
            _ => (quote!(PySet::new()), RustType::Set),
        })
    }

    // Check that the names from the standard library that the class statement at
    // `index` reads are bound.
    pub(super) fn check_library_names(&mut self, index: usize) -> Result<()> {
        let class = &self.classes.entries[index];
        let dataclass = class.dataclass.iter().flat_map(|found| &found.names);
        let enumeration = class.enumeration.iter().flat_map(|found| &found.names);
        for &name in dataclass.chain(enumeration) {
            match self.check_bound(self.syntax.expr(name)) {
                Ok(checks) => self.push(checks),
                Err(error) => self.rejected.push(error.downcast()?),
            }
        }
        Ok(())
    }

    // Run what the statement `stmt` in the body of the class at `index` does
    // for a field, and return what it leaves to the class. `None` when it
    // declares no field.
    pub(super) fn field_statement(
        &mut self,
        index: usize,
        ann_assign_target: Option<Span>,
    ) -> Result<Option<Given<'a>>> {
        let Some(dataclass) = &self.classes.entries[index].dataclass else {
            return Ok(None);
        };
        let Some(target) = ann_assign_target else {
            return Ok(None);
        };
        let mut fields = dataclass.own.iter();
        let Some(field) = fields.find(|field| self.syntax.name(field.target).range() == target)
        else {
            return Ok(None);
        };
        Ok(Some(match field.default {
            Default::Value(value) => Given::Value(Operand::Expr(self.syntax.expr(value))),
            Default::Required => Given::Other,
            Default::Factory(factory) => {
                let factory_node = self.syntax.expr(factory);
                if self.empty_container(field, factory).is_some() {
                    let checks = self.check_bound(factory_node)?;
                    self.push(checks);
                } else {
                    let function = self.expected(factory_node, RustType::Function)?;
                    if self.classes.generates(index, Dunder::Init) {
                        let key = self.stored_default(index, field);
                        self.bind(&key, factory_node.range(), function, RustType::Function)?;
                    } else {
                        self.push(quote!(let _ = #function;));
                    }
                }
                Given::Other
            }
        }))
    }

    fn stored_default(&self, index: usize, field: &Field) -> String {
        let class = &self.classes.entries[index].key;
        let init = method_key(class, Dunder::Init.into(), Role::Method);
        default_key(&init, &field.name)
    }

    // Store the defaults of the fields of the class at `index`, which its
    // attributes hold when the decorator runs.
    pub(super) fn store_field_defaults(&mut self, index: usize) -> Result<()> {
        let init = method_key(
            &self.classes.entries[index].key,
            Dunder::Init.into(),
            Role::Method,
        );
        let Some(sig) = self.functions.get(&init).cloned() else {
            return Ok(());
        };
        if !self.classes.generates(index, Dunder::Init) {
            return Ok(());
        }
        let fields = self.classes.field_parameters(index);
        for (field, default) in fields.into_iter().zip(&sig.defaults[1..]) {
            if field.owner != index {
                self.copy_default(index, field, default.as_ref())?;
                continue;
            }
            let (Default::Value(value), Some(Fallback::Stored(key))) = (field.default, default)
            else {
                continue;
            };
            let ty = self.ty(value)?;
            let (value, ty) = self.read_class_value(index, &field.name, ty, Consumption::Tagged)?;
            let (path, _) = self.global(self.module, key, ty);
            let storage = self.widen_global(self.module, key, ty);
            let value =
                stmt::ungroup(self.converted((value, ty), storage, field.target.start())?);
            self.push(quote!(rt::Global::store(&#path, #value);));
        }
        Ok(())
    }

    // Store what the base class that declares `field` gives it by default as the
    // `default` of the class at `index`.
    fn copy_default(
        &mut self,
        index: usize,
        field: &Field,
        default: Option<&Fallback>,
    ) -> Result<()> {
        let Some(Fallback::Stored(key) | Fallback::Called(key)) = default else {
            return Ok(());
        };
        let init = Dunder::Init.into();
        let Some(base) = self.method_signature(field.owner, field.owner, init, Role::Method) else {
            return Ok(());
        };
        let named = |name: &Option<(String, Kind)>| {
            matches!(name, Some((name, kind))
                if *name == field.name && *kind != Kind::PositionalOnly)
        };
        let position = base.names.iter().position(named);
        let position = position.context("a base class has no parameter for its field")?;
        let range = self.classes.entries[index].name_range;
        let (value, ty) = if let Some(Fallback::Called(key)) = &base.defaults[position] {
            let (path, storage) = self.global(base.module, key, RustType::Function);
            (quote!(rt::Global::get(&#path)), storage)
        } else {
            self.fallback(&base, position, range.start())?
        };
        self.bind(key, range, value, ty)
    }

    // Emit the methods that the class at `index` generates.
    pub(super) fn generated(&mut self, index: usize) -> Result<TokenStream> {
        match self.generated_methods(index) {
            Err(error) if error.is::<Unsupported>() => self.rejected.push(error.downcast()?),
            // The gate reports what the class holds.
            Err(_) if self.shared.rejected() => {}
            result => return result,
        }
        Ok(TokenStream::new())
    }

    fn generated_methods(&mut self, index: usize) -> Result<TokenStream> {
        let dataclass = self.classes.entries[index].dataclass.as_ref();
        for field in dataclass.iter().flat_map(|dataclass| &dataclass.own) {
            Self::storable(&self.syntax.name(field.target), self.field_type(field)?)?;
        }
        let mut items = TokenStream::new();
        for name in METHODS {
            let class = &self.classes.entries[index].key;
            let key = method_key(class, name.into(), Role::Method);
            if !self.classes.generates(index, name) {
                continue;
            }
            for concrete in self.classes.family(index).collect::<Vec<_>>() {
                let key = copy_key(key.clone(), index, concrete);
                let called = concrete == index
                    || self.shared.inherited.contains(&(self.module, key.clone()));
                if !called || !self.functions.contains_key(&key) {
                    continue;
                }
                items.extend(self.scope(|scope| {
                    scope.in_class(index, concrete, |scope| {
                        scope.generated_method(index, concrete, name, &key, false)
                    })
                })?);
                if self.functions[&key].needs_wide {
                    self.wide_body = true;
                    let wide = self.scope(|scope| {
                        scope.in_class(index, concrete, |scope| {
                            scope.generated_method(index, concrete, name, &key, true)
                        })
                    });
                    self.wide_body = false;
                    items.extend(wide?);
                }
            }
        }
        Ok(items)
    }

    fn generated_method(
        &mut self,
        index: usize,
        concrete: usize,
        name: Dunder,
        key: &str,
        wide: bool,
    ) -> Result<TokenStream> {
        let mut sig = self.functions[key].clone();
        let mut id = sig.id();
        if wide {
            id = wide_id(&sig);
            for ty in &mut sig.params {
                *ty = boundary(*ty);
            }
        }
        let RustType::Object(class) = self.classes.exact(concrete) else {
            unreachable!("a class has objects");
        };
        let (parameters, body) = match name {
            _ if self.classes.entries[index].enumeration.is_some() => {
                self.enum_method_body(class, name)
            }
            Dunder::Repr => (TokenStream::new(), self.repr_body(index, class)?),
            Dunder::Hash => (TokenStream::new(), self.hash_body(index, class)?),
            Dunder::Eq => (quote!(other: &Value), self.eq_body(index, class)?),
            Dunder::Lt => (
                quote!(other: &Value),
                self.order_body(index, class, HirCmpOp::Lt)?,
            ),
            Dunder::Le => (
                quote!(other: &Value),
                self.order_body(index, class, HirCmpOp::LtE)?,
            ),
            Dunder::Gt => (
                quote!(other: &Value),
                self.order_body(index, class, HirCmpOp::Gt)?,
            ),
            Dunder::Ge => (
                quote!(other: &Value),
                self.order_body(index, class, HirCmpOp::GtE)?,
            ),
            _ => self.init_body(index, class, &sig)?,
        };
        let (object, returns) = (sig.params[0], sig.returns);
        let visibility = self.shared.visibility(self.module);
        Ok(quote! {
            #visibility fn #id(object: &#object, #parameters) -> rt::Result<#returns> {
                #body
            }
        })
    }

    fn init_body(
        &mut self,
        index: usize,
        class: &'static Class,
        sig: &Signature,
    ) -> Result<(TokenStream, TokenStream)> {
        let parameters = self.classes.field_parameters(index);
        let ids: Vec<Ident> = (0..parameters.len())
            .map(|position| format_ident!("p{position}"))
            .collect();
        let types = &sig.params[1..];
        let declared = quote!(#(#ids: #types),*);
        let body = self.capture(|scope| {
            for field in scope.classes.fields(index) {
                let mut names = parameters.iter().map(|parameter| &parameter.name);
                let (value, ty) = if let Some(position) = names.position(|name| *name == field.name)
                {
                    let id = &ids[position];
                    (quote!(#id), types[position])
                } else if let Default::Factory(factory) = field.default {
                    scope.called_factory(field, factory)?
                } else {
                    continue;
                };
                // An object's own value hides the one its class has.
                if let Default::Value(_) = field.default {
                    let lookup = scope.classes.lookup(class.index, &field.name);
                    if let HirLookup::Value { owner, .. } = lookup {
                        scope.class_value(owner, &field.name, ty);
                    }
                }
                let (slot, storage) = scope.attribute_storage(class.index, &field.name, ty);
                let value = scope.converted(
                    (value, ty),
                    storage,
                    scope.syntax.name(field.target).start(),
                )?;
                let value = stmt::ungroup(value);
                scope.push(quote!(object.#slot.set(#value);));
            }
            // The decorator decides whether `__init__` calls one, which the object's
            // class can replace.
            if scope.classes.defined(index, Dunder::PostInit).is_none() {
                return Ok(());
            }
            let range = scope.classes.entries[class.index].name_range;
            let described = scope.classes.described_fields(index).into_iter();
            let given = described.filter(|field| field.init_only).map(|field| {
                let mut names = parameters.iter().map(|parameter| &parameter.name);
                let position = names.position(|name| *name == field.name);
                let position = position.expect("`__init__` takes every `InitVar`");
                let id = &ids[position];
                (expr::boxed((quote!(#id), types[position])), RustType::Value)
            });
            let given = given.collect();
            let hook =
                scope.method_call(range, Dunder::PostInit, class.index, &quote!(object), given)?;
            if let Some((call, _)) = hook {
                scope.push(quote!(#call;));
            }
            Ok(())
        })?;
        Ok((declared, quote!(#body Ok(()))))
    }

    // What the call of `factory` gives `field`, which is no parameter of `__init__`.
    fn called_factory(&mut self, field: &Field, factory: ExprHandle) -> Result<expr::Typed> {
        if let Some(empty) = self.empty_container(field, factory) {
            return Ok(empty);
        }
        let key = self.stored_default(field.owner, field);
        let module = self.classes.entries[field.owner].module;
        let (path, _) = self.global(module, &key, RustType::Function);
        let called = quote!(rt::Global::get(&#path).call(&mut [])?);
        expr::checked(called, boundary(self.field_type(field)?))
    }

    // The value of `field`, a tagged one, in the object that `object` borrows.
    fn field_value(
        &mut self,
        class: &'static Class,
        field: &Field,
        object: &TokenStream,
    ) -> Result<TokenStream> {
        let ty = self.field_type(field)?;
        let range = self.classes.entries[class.index].name_range;
        let read = self.read_member(
            &range,
            (object, class),
            &field.name,
            ty,
            Consumption::Tagged,
        )?;
        Ok(expr::boxed(read))
    }

    fn repr_body(&mut self, index: usize, class: &'static Class) -> Result<TokenStream> {
        let mut fields = Vec::new();
        for field in self.classes.fields(index) {
            if !field.repr {
                continue;
            }
            let value = self.field_value(class, field, &quote!(object))?;
            let name = &field.name;
            fields.push(quote!((#name, |object| Ok(#value))));
        }
        Ok(quote!(object.repr_fields(&[#(#fields),*])))
    }

    // The values of `fields` in the object of `class` that `object` borrows.
    fn field_values(
        &mut self,
        fields: &[&Field],
        class: &'static Class,
        object: &TokenStream,
    ) -> Result<Vec<TokenStream>> {
        fields
            .iter()
            .map(|field| self.field_value(class, field, object))
            .collect()
    }

    fn hash_body(&mut self, index: usize, class: &'static Class) -> Result<TokenStream> {
        let mut fields = self.classes.fields(index);
        fields.retain(|field| field.hash);
        let values = self.field_values(&fields, class, &quote!(object))?;
        Ok(quote!(Value::from(PyTuple::new(vec![#(#values),*])).hash()))
    }

    fn order_body(
        &mut self,
        index: usize,
        class: &'static Class,
        op: HirCmpOp,
    ) -> Result<TokenStream> {
        let fields = self.compared_fields(index);
        for &field in &fields {
            self.check_ordered_field(index, field, op)?;
        }
        let left = self.field_values(&fields, class, &quote!(object))?;
        let right = self.field_values(&fields, class, &quote!(other))?;
        let ty = RustType::Object(class);
        let order = order(op);
        Ok(quote! {
            let Some(other) = other.downcast::<#ty>() else {
                return Ok(None);
            };
            let left = PyTuple::new(vec![#(#left),*]);
            let right = PyTuple::new(vec![#(#right),*]);
            left.compare(&right, #order).map(Some)
        })
    }

    // Report a field of the class at `index` that holds objects whose methods may
    // not accept each other.
    fn check_ordered_field(&self, index: usize, field: &Field, op: HirCmpOp) -> Result<()> {
        let context = self.field_context(field);
        let checked = self
            .frontend
            .order_check_field(context, op, field.annotation);
        checked.map_err(|mut rejection| {
            // The annotation of an inherited field can be in another module.
            if field.owner != index {
                let (OrderRejection::Operation { range, .. }
                | OrderRejection::Planned { range, .. }) = &mut rejection;
                *range = self.classes.entries[index].name_range;
            }
            ordering::reject(rejection)
        })
    }

    // The fields of the class at `index` that comparisons read.
    fn compared_fields(&self, index: usize) -> Vec<&'a Field> {
        let mut fields = self.classes.fields(index);
        fields.retain(|field| field.compare);
        fields
    }

    fn eq_body(&mut self, index: usize, class: &'static Class) -> Result<TokenStream> {
        let fields = self.compared_fields(index);
        let left = self.field_values(&fields, class, &quote!(object))?;
        let right = self.field_values(&fields, class, &quote!(other))?;
        let ty = RustType::Object(class);
        let test = if self.python() >= HirPythonVersion::PY313 {
            quote! {
                if object.is(&other) {
                    return Ok(Some(true));
                }
                #(
                    let (left, right) = (#left, #right);
                    if !left.equals(&right)? {
                        return Ok(Some(false));
                    }
                )*
                Ok(Some(true))
            }
        } else {
            quote! {
                let left = PyTuple::new(vec![#(#left),*]);
                let right = PyTuple::new(vec![#(#right),*]);
                left.equals(&right).map(Some)
            }
        };
        Ok(quote! {
            let Some(other) = other.downcast::<#ty>() else {
                return Ok(None);
            };
            #test
        })
    }
}
