use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::quote;

use super::{
    Emitter,
    expr::{self, ExprContext, Typed},
};
use crate::analysis::ownership::Operations;
use crate::hir::expr::{ExprId, HirConversion, HirFStringPart};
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
    pub(super) fn fstring(
        &mut self,
        ctx: ExprContext,
        parts: &[HirFStringPart],
    ) -> Result<TokenStream> {
        let mut template = Template::default();
        self.template(ctx, parts, &mut template)?;
        if template.args.is_empty() {
            let text = template.literal;
            return Ok(quote!(String::from(#text)));
        }
        Ok(template.format())
    }

    fn template(
        &mut self,
        ctx: ExprContext,
        parts: &[HirFStringPart],
        template: &mut Template,
    ) -> Result<()> {
        for part in parts {
            match part {
                HirFStringPart::Literal(text) => template.literal(text),
                HirFStringPart::Field {
                    expr,
                    debug_text,
                    conversion,
                    format_spec,
                } => self.field(
                    ctx,
                    *expr,
                    debug_text.as_deref(),
                    *conversion,
                    format_spec.as_deref(),
                    template,
                )?,
            }
        }
        Ok(())
    }

    fn field(
        &mut self,
        ctx: ExprContext,
        value: ExprId,
        debug_text: Option<&str>,
        mut conversion: HirConversion,
        format_spec: Option<&[HirFStringPart]>,
        template: &mut Template,
    ) -> Result<()> {
        // `{x=}` writes its source text and, without a conversion or spec,
        // the value's `repr`. An empty spec formats as `str`.
        if let Some(debug) = debug_text {
            template.literal(debug);
            if conversion == HirConversion::None && format_spec.is_none() {
                conversion = HirConversion::Repr;
            }
        }
        let text = match format_spec {
            Some(spec) if !spec.is_empty() => self.formatted(ctx, value, conversion, spec)?,
            // Python formats an object with `__format__` and the empty spec, which
            // `object` gives as `str`.
            _ if conversion == HirConversion::None && self.formats_by_method(ctx, value)? => {
                let (value, ty) = self.value(ctx, value, true)?;
                let object = expr::boxed((value, ty));
                quote!(#object.format("", PYTHON)?)
            }
            _ => {
                let typed = self.value(ctx, value, false)?;
                converted(typed, conversion, false)?
            }
        };
        template.field(text);
        Ok(())
    }

    // Read a field's value, borrowing a local unless boxing it to a tagged
    // value would move it. Only an optional boxes on every path; containers
    // box only to call `format`.
    fn value(&mut self, ctx: ExprContext, value: ExprId, boxed: bool) -> Result<Typed> {
        match self.ty_in(ctx, value)? {
            RustType::Optional(_) => self.expr_in(ctx, value),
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
                self.expr_in(ctx, value)
            }
            _ => self.borrowed_in(ctx, value),
        }
    }

    // Report whether a field without a spec calls a `__format__` of the program,
    // which the value of `ty` may hold.
    fn formats_by_method(&self, ctx: ExprContext, value: ExprId) -> Result<bool> {
        Ok(self.program_defines_format()
            && matches!(
                self.ty_in(ctx, value)?,
                RustType::Object(_)
                    | RustType::Exception
                    | RustType::Optional(_)
                    | RustType::Value
                    | RustType::Union(_)
            ))
    }

    fn spec_template(&mut self, ctx: ExprContext, spec: &[HirFStringPart]) -> Result<Template> {
        let mut template = Template::default();
        self.template(ctx, spec, &mut template)?;
        Ok(template)
    }

    fn spec(&mut self, ctx: ExprContext, spec: &[HirFStringPart]) -> Result<TokenStream> {
        let template = self.spec_template(ctx, spec)?;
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
        ctx: ExprContext,
        value: ExprId,
        conversion: HirConversion,
        spec: &[HirFStringPart],
    ) -> Result<TokenStream> {
        if conversion != HirConversion::None {
            let dynamic = spec
                .iter()
                .any(|part| matches!(part, HirFStringPart::Field { .. }));
            if dynamic && self.converts_fstring_after_spec() {
                let (owned, ty) = self.expr_in(ctx, value)?;
                let spec = self.spec_template(ctx, spec)?.format();
                let text = converted((quote!(value), ty), conversion, true)?;
                return Ok(quote!({
                    let value = #owned;
                    let spec = #spec;
                    rt::format::string(&#text, &spec, PYTHON)?
                }));
            }
            let typed = self.value(ctx, value, false)?;
            let text = converted(typed, conversion, true)?;
            let spec = self.spec(ctx, spec)?;
            return Ok(quote!(rt::format::string(&#text, #spec, PYTHON)?));
        }
        let (value, ty) = self.value(ctx, value, true)?;
        let spec = self.spec(ctx, spec)?;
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
fn converted((value, ty): Typed, conversion: HirConversion, owned: bool) -> Result<TokenStream> {
    let quoted = matches!(conversion, HirConversion::Repr | HirConversion::Ascii);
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
    Ok(if conversion == HirConversion::Ascii {
        quote!(rt::strings::ascii(&#repr))
    } else {
        repr
    })
}
