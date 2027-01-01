use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::quote;
use ruff_python_ast::{
    ConversionFlag, Expr, ExprFString, FStringPartRef, InterpolatedElement,
    InterpolatedStringElement, InterpolatedStringElements, InterpolatedStringFormatSpec,
    PythonVersion,
};

use super::{Emitter, expr, expr::Typed};
use crate::analysis::ownership::Operations;
use crate::rust_type::RustType;

// A `format!` template and its arguments, in source order.
#[derive(Default)]
struct Template {
    text: String,
    literal: String,
    args: Vec<TokenStream>,
}

impl Template {
    fn literal(&mut self, text: &str) {
        self.literal.push_str(text);
        self.text
            .push_str(&text.replace('{', "{{").replace('}', "}}"));
    }

    fn field(&mut self, arg: TokenStream) {
        self.text.push_str("{}");
        self.args.push(arg);
    }

    fn format(self) -> TokenStream {
        let text = Literal::string(&self.text);
        let args = self.args;
        Operations::formatted(quote!(format!(#text, #(#args),*)))
    }
}

impl Emitter<'_, '_> {
    // Render fields before format! so later fields cannot change earlier values.
    pub(super) fn fstring(&mut self, fstring: &ExprFString) -> Result<TokenStream> {
        let mut template = Template::default();
        for part in &fstring.value {
            match part {
                FStringPartRef::Literal(literal) => template.literal(&literal.value),
                FStringPartRef::FString(fstring) => {
                    self.template(&fstring.elements, &mut template)?;
                }
            }
        }
        if template.args.is_empty() {
            let text = template.literal;
            return Ok(quote!(String::from(#text)));
        }
        Ok(template.format())
    }

    fn template(
        &mut self,
        elements: &InterpolatedStringElements,
        template: &mut Template,
    ) -> Result<()> {
        for element in elements {
            match element {
                InterpolatedStringElement::Literal(literal) => template.literal(&literal.value),
                InterpolatedStringElement::Interpolation(field) => self.field(field, template)?,
            }
        }
        Ok(())
    }

    fn field(&mut self, field: &InterpolatedElement, template: &mut Template) -> Result<()> {
        // `{x=}` writes its source text and, without a conversion or spec,
        // the value's `repr`. An empty spec formats as `str`.
        let mut conversion = field.conversion;
        if let Some(debug) = &field.debug_text {
            template.literal(debug.as_str());
            if conversion == ConversionFlag::None && field.format_spec.is_none() {
                conversion = ConversionFlag::Repr;
            }
        }
        let value = &field.expression;
        let text = match field.format_spec.as_deref() {
            Some(spec) if !spec.elements.is_empty() => self.formatted(value, conversion, spec)?,
            // Python formats an object with `__format__` and the empty spec, which
            // `object` gives as `str`.
            _ if conversion == ConversionFlag::None && self.formats_by_method(value)? => {
                let (value, ty) = self.value(value, true)?;
                let object = expr::boxed((value, ty));
                quote!(#object.format("", PYTHON)?)
            }
            _ => {
                let typed = self.value(value, false)?;
                converted(typed, conversion, false)?
            }
        };
        template.field(text);
        Ok(())
    }

    // Read a field's value, borrowing a local unless boxing it to a tagged
    // value would move it. Only an optional boxes on every path; containers
    // box only to call `format`.
    fn value(&mut self, value: &Expr, boxed: bool) -> Result<Typed> {
        match self.ty(value)? {
            RustType::Optional(_) => self.expr(value),
            RustType::List
            | RustType::Dict
            | RustType::Tuple
            | RustType::Bytes
            | RustType::Set
            | RustType::FrozenSet
            | RustType::Slice
            | RustType::Range
            | RustType::DictView
            | RustType::Object(_)
            | RustType::Function
            | RustType::Class
            | RustType::Coroutine
            | RustType::Generator
            | RustType::AsyncGenerator
            | RustType::Future
            | RustType::WeakRef
            | RustType::Exception
                if boxed =>
            {
                self.expr(value)
            }
            _ => self.borrowed(value),
        }
    }

    // Report whether a field without a spec calls a `__format__` of the program,
    // which the value of `ty` may hold.
    fn formats_by_method(&mut self, value: &Expr) -> Result<bool> {
        Ok(self.program_defines_format()
            && matches!(
                self.ty(value)?,
                RustType::Object(_)
                    | RustType::Exception
                    | RustType::Optional(_)
                    | RustType::Value
                    | RustType::Union(_)
            ))
    }

    fn spec_template(&mut self, spec: &InterpolatedStringFormatSpec) -> Result<Template> {
        let mut template = Template::default();
        self.template(&spec.elements, &mut template)?;
        Ok(template)
    }

    fn spec(&mut self, spec: &InterpolatedStringFormatSpec) -> Result<TokenStream> {
        let template = self.spec_template(spec)?;
        if template.args.is_empty() {
            let text = template.literal;
            return Ok(quote!(#text));
        }
        let text = template.format();
        Ok(quote!(&#text))
    }

    // Format a field's value with a spec. Python evaluates the value, then
    // the spec's fields. Python 3.11 and 3.12 convert the value after those
    // fields and later releases before them, which a field that mutates the
    // value can observe.
    fn formatted(
        &mut self,
        value: &Expr,
        conversion: ConversionFlag,
        spec: &InterpolatedStringFormatSpec,
    ) -> Result<TokenStream> {
        if conversion != ConversionFlag::None {
            let dynamic = spec.elements.interpolations().next().is_some();
            if dynamic && self.python() < PythonVersion::PY313 {
                let (owned, ty) = self.expr(value)?;
                let spec = self.spec_template(spec)?.format();
                let text = converted((quote!(value), ty), conversion, true)?;
                return Ok(quote!({
                    let value = #owned;
                    let spec = #spec;
                    rt::format::string(&#text, &spec, PYTHON)?
                }));
            }
            let typed = self.value(value, false)?;
            let text = converted(typed, conversion, true)?;
            let spec = self.spec(spec)?;
            return Ok(quote!(rt::format::string(&#text, #spec, PYTHON)?));
        }
        let (value, ty) = self.value(value, true)?;
        let spec = self.spec(spec)?;
        Ok(match ty {
            RustType::String => quote!(rt::format::string(&#value, #spec, PYTHON)?),
            RustType::Int => quote!(rt::format::int(&#value, #spec, PYTHON)?),
            RustType::Bool => quote!(rt::format::boolean(#value, #spec, PYTHON)?),
            RustType::F64 => quote!(rt::format::float(#value, #spec, PYTHON)?),
            RustType::Number | RustType::Value | RustType::Union(_) => {
                quote!(#value.format(#spec, PYTHON)?)
            }
            RustType::Complex => quote!(rt::format::complex(#value, #spec, PYTHON)?),
            RustType::Callable(_) => bail!("a borrowed function has no text"),
            RustType::Iterable => bail!("an iterable has no text"),
            RustType::List
            | RustType::Dict
            | RustType::Tuple
            | RustType::Bytes
            | RustType::Set
            | RustType::FrozenSet
            | RustType::Slice
            | RustType::Range
            | RustType::DictView
            | RustType::Object(_)
            | RustType::Function
            | RustType::Class
            | RustType::Coroutine
            | RustType::Generator
            | RustType::AsyncGenerator
            | RustType::Future
            | RustType::WeakRef
            | RustType::Exception
            | RustType::None
            | RustType::Optional(_) => {
                let value = expr::boxed((value, ty));
                quote!(#value.format(#spec, PYTHON)?)
            }
        })
    }
}

// Convert a value to text as `str`, `repr` or `ascii` does. With `owned`,
// the text is a `String` rather than any value that displays as one.
fn converted((value, ty): Typed, conversion: ConversionFlag, owned: bool) -> Result<TokenStream> {
    let quoted = matches!(conversion, ConversionFlag::Repr | ConversionFlag::Ascii);
    // Only text and objects differ between `str` and `repr`, and only they and
    // containers can hold code points outside ASCII.
    let repr = match ty {
        RustType::String if quoted => quote!(rt::strings::repr(&#value)),
        RustType::Value | RustType::Union(_) | RustType::None | RustType::Optional(_) if quoted => {
            let value = expr::boxed((value, ty));
            quote!(#value.repr()?)
        }
        RustType::Object(_)
        | RustType::Exception
        | RustType::Function
        | RustType::Coroutine
        | RustType::AsyncGenerator
        | RustType::Generator
            if quoted =>
        {
            quote!(Value::from(#value.clone()).repr()?)
        }
        RustType::Bool | RustType::F64 | RustType::Complex if owned => {
            let value = expr::displayed((value, ty))?;
            return Ok(quote!(#value.to_str()?));
        }
        _ if ty.is_numeric() => return expr::displayed((value, ty)),
        _ => expr::displayed((value, ty))?,
    };
    Ok(if conversion == ConversionFlag::Ascii {
        quote!(rt::strings::ascii(&#repr))
    } else {
        repr
    })
}
