//! Emit the methods that `dataclass` or `Enum` adds to a class: the functions that code
//! and the runtime call as if the class's body defined them.

use std::rc::Rc;

use anyhow::Result;
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Emitter, Signature, Unsupported,
    classes::method_key,
    comparisons::order,
    defaults::default_key,
    expr,
    functions::{boundary, held, wide_id},
    operands::Operand,
    projection::Consumption,
    state::{Fallback, Kind},
    stmt,
};
use ferropy_hir::dunder::Dunder;
use ferropy_hir::ops::{HirCmpOp, HirPythonVersion};
use ferropy_hir::query::{DataclassDefault as Default, DataclassField as Field, Role};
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
    // Declare the methods that the class at `index` generates.
    pub(super) fn declare_generated(&mut self, index: usize, last_effect: Offset) -> Result<()> {
        for name in METHODS {
            if !self.classes.generates(index, name) {
                continue;
            }
            match self.generated_signature(index, name, last_effect) {
                Ok(signature) => {
                    Rc::make_mut(&mut self.functions).insert(signature.name.clone(), signature);
                }
                // The gate reports what the class holds.
                Err(_) if self.shared.rejected() => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn generated_signature(
        &mut self,
        index: usize,
        name: Dunder,
        last_effect: Offset,
    ) -> Result<Signature> {
        let object = self.classes.exact(index);
        let key = method_key(&self.classes.entries[index].key, name.into(), Role::Method);
        // Fields can have the name `self`, which no keyword gives the object.
        let mut signature = Signature {
            module: self.module,
            name: key.clone(),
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
            _ => (Kind::Positional, self.initialized(index)),
        };
        if kind == Kind::PositionalOnly {
            signature.params.push(RustType::Value);
            signature.annotated.push((RustType::Value, None));
            signature.borrowed.push(true);
            signature.names.push(Some(("other".to_owned(), kind)));
            signature.defaults.push(None);
        }
        for field in fields {
            let annotation = self.syntax.expr(field.annotation);
            let mut ty = held(self.annotation(annotation)?);
            signature.annotated.push((ty, self.admitted(annotation)));
            let default = self.field_default(field, &mut ty, default_key(&key, &field.name))?;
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

    // The fields of the class at `index`, in the order of the parameters of its
    // `__init__`.
    fn initialized(&self, index: usize) -> Vec<&'a Field> {
        let dataclass = self.classes.entries[index].dataclass.as_ref();
        dataclass.map_or_else(Vec::new, |dataclass| dataclass.parameters().collect())
    }

    // Find how a call takes the default of `field`, which `key` names in the
    // module state, and widen `ty` to hold it.
    fn field_default(
        &mut self,
        field: &Field,
        ty: &mut RustType,
        key: String,
    ) -> Result<Option<Fallback>> {
        Ok(match field.default {
            Default::Required => None,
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
            Default::Factory(factory) => Some(
                match self.empty_container(&Operand::Expr(self.syntax.expr(factory))) {
                    Some(value) => Fallback::Constant(value),
                    None => Fallback::Called(key),
                },
            ),
        })
    }

    // The container that a call of `factory` makes, if it names a built-in class.
    fn empty_container(&self, factory: &Operand) -> Option<expr::Typed> {
        Some(match self.dataclass_container_operand(factory)? {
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
        let mut fields = dataclass.fields.iter();
        let Some(field) = fields.find(|field| self.syntax.name(field.target).range() == target)
        else {
            return Ok(None);
        };
        Ok(Some(match field.default {
            Default::Value(value) => Given::Value(Operand::Expr(self.syntax.expr(value))),
            Default::Required => Given::Other,
            Default::Factory(factory) => {
                let factory_node = self.syntax.expr(factory);
                if self.empty_container(&Operand::Expr(factory_node)).is_some() {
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
        for (field, default) in self.initialized(index).into_iter().zip(&sig.defaults[1..]) {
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
        for field in self.fields(index) {
            let ty = held(self.annotation(self.syntax.expr(field.annotation))?);
            Self::storable(&self.syntax.name(field.target), ty)?;
        }
        let mut items = TokenStream::new();
        for name in METHODS {
            let class = &self.classes.entries[index].key;
            let key = method_key(class, name.into(), Role::Method);
            if !self.classes.generates(index, name) || !self.functions.contains_key(&key) {
                continue;
            }
            items.extend(self.scope(|scope| {
                scope.in_class(index, index, |scope| {
                    scope.generated_method(index, name, &key, false)
                })
            })?);
            if self.functions[&key].needs_wide {
                self.wide_body = true;
                let wide = self.scope(|scope| {
                    scope.in_class(index, index, |scope| {
                        scope.generated_method(index, name, &key, true)
                    })
                });
                self.wide_body = false;
                items.extend(wide?);
            }
        }
        Ok(items)
    }

    fn generated_method(
        &mut self,
        index: usize,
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
        let RustType::Object(class) = self.classes.exact(index) else {
            unreachable!("a class has objects");
        };
        let (parameters, body) = match name {
            _ if self.classes.entries[index].enumeration.is_some() => {
                self.enum_method_body(class, name)
            }
            Dunder::Repr => (TokenStream::new(), self.repr_body(class)?),
            Dunder::Hash => (TokenStream::new(), self.hash_body(class)?),
            Dunder::Eq => (quote!(other: &Value), self.eq_body(class)?),
            Dunder::Lt => (quote!(other: &Value), self.order_body(class, HirCmpOp::Lt)?),
            Dunder::Le => (
                quote!(other: &Value),
                self.order_body(class, HirCmpOp::LtE)?,
            ),
            Dunder::Gt => (quote!(other: &Value), self.order_body(class, HirCmpOp::Gt)?),
            Dunder::Ge => (
                quote!(other: &Value),
                self.order_body(class, HirCmpOp::GtE)?,
            ),
            _ => self.init_body(class, &sig)?,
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
        class: &'static Class,
        sig: &Signature,
    ) -> Result<(TokenStream, TokenStream)> {
        let parameters = self.initialized(class.index);
        let ids: Vec<Ident> = (0..parameters.len())
            .map(|position| format_ident!("p{position}"))
            .collect();
        let types = &sig.params[1..];
        let declared = quote!(#(#ids: #types),*);
        let body = self.capture(|scope| {
            for field in scope.fields(class.index) {
                let position = parameters
                    .iter()
                    .position(|parameter| parameter.target == field.target)
                    .expect("every field has a parameter");
                let (id, ty) = (&ids[position], types[position]);
                // An object's own value hides the one its class has.
                if let Default::Value(_) = field.default {
                    scope.class_value(class.index, &field.name, ty);
                }
                let (slot, storage) = scope.attribute_storage(class.index, &field.name, ty);
                let value = scope.converted(
                    (quote!(#id), ty),
                    storage,
                    scope.syntax.name(field.target).start(),
                )?;
                let value = stmt::ungroup(value);
                scope.push(quote!(object.#slot.set(#value);));
            }
            let range = scope.classes.entries[class.index].name_range;
            let hook = scope.method_call(
                range,
                Dunder::PostInit,
                class.index,
                &quote!(object),
                Vec::new(),
            )?;
            if let Some((call, _)) = hook {
                scope.push(quote!(#call;));
            }
            Ok(())
        })?;
        Ok((declared, quote!(#body Ok(()))))
    }

    // The fields of the class at `index`, in the order of its body.
    fn fields(&self, index: usize) -> &'a [Field] {
        let dataclass = self.classes.entries[index].dataclass.as_ref();
        dataclass.map_or(&[], |dataclass| &dataclass.fields)
    }

    // The value of `field`, a tagged one, in the object that `object` borrows.
    fn field_value(
        &mut self,
        class: &'static Class,
        field: &Field,
        object: &TokenStream,
    ) -> Result<TokenStream> {
        let target = self.syntax.name(field.target);
        let ty = held(self.annotation(self.syntax.expr(field.annotation))?);
        let read = self.read_member(
            &target,
            (object, class),
            &field.name,
            ty,
            Consumption::Tagged,
        )?;
        Ok(expr::boxed(read))
    }

    fn repr_body(&mut self, class: &'static Class) -> Result<TokenStream> {
        let mut fields = Vec::new();
        for field in self.fields(class.index) {
            let value = self.field_value(class, field, &quote!(object))?;
            let name = &field.name;
            fields.push(quote!((#name, |object| Ok(#value))));
        }
        Ok(quote!(object.repr_fields(&[#(#fields),*])))
    }

    // The values of the fields in the object that `object` borrows.
    fn field_values(
        &mut self,
        class: &'static Class,
        object: &TokenStream,
    ) -> Result<Vec<TokenStream>> {
        let fields = self.fields(class.index).iter();
        fields
            .map(|field| self.field_value(class, field, object))
            .collect()
    }

    fn hash_body(&mut self, class: &'static Class) -> Result<TokenStream> {
        let values = self.field_values(class, &quote!(object))?;
        Ok(quote!(Value::from(PyTuple::new(vec![#(#values),*])).hash()))
    }

    fn order_body(&mut self, class: &'static Class, op: HirCmpOp) -> Result<TokenStream> {
        for field in self.fields(class.index) {
            self.check_ordered_field(op, self.syntax.expr(field.annotation))?;
        }
        let left = self.field_values(class, &quote!(object))?;
        let right = self.field_values(class, &quote!(other))?;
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

    fn eq_body(&mut self, class: &'static Class) -> Result<TokenStream> {
        let left = self.field_values(class, &quote!(object))?;
        let right = self.field_values(class, &quote!(other))?;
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
