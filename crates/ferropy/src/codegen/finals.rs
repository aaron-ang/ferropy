//! Emit module-level `Final` names bound to literals as Rust constants.

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprName, Number, Stmt};

use super::{Emitter, Shared, expr::Typed};
use crate::rust_type::RustType;
use crate::{analysis, syntax};

pub(super) struct Constant {
    slot: usize,
    // The Rust type of the item, which a read converts to `ty`.
    item: TokenStream,
    value: TokenStream,
    ty: RustType,
}

impl Constant {
    fn id(&self) -> Ident {
        format_ident!("K{}", self.slot)
    }
}

// Return the Rust type and value of a literal a constant can hold.
fn literal(expr: &Expr) -> Option<(TokenStream, TokenStream, RustType)> {
    if let Some(value) = super::expr::signed_literal(expr) {
        return Some((quote!(i64), quote!(#value), RustType::Int));
    }
    Some(match expr {
        Expr::NumberLiteral(n) if let Number::Float(f) = n.value => {
            (quote!(f64), super::expr::float(f), RustType::F64)
        }
        Expr::BooleanLiteral(b) => {
            let value = b.value;
            (quote!(bool), quote!(#value), RustType::Bool)
        }
        Expr::StringLiteral(s) => {
            let value = s.value.to_str();
            (quote!(&str), quote!(#value), RustType::String)
        }
        _ => return None,
    })
}

// Report whether a top-level statement runs no code that can read the
// module's names. Defaults are always literals, and an imported module
// cannot reach this one. The gate rejects imports of the entry module and
// eager import cycles. The emitter skips this analysis for every module
// that participates in a cycle through a function.
pub(super) fn inert(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::FunctionDef(_) | Stmt::Pass(_) | Stmt::Import(_) | Stmt::ImportFrom(_) => true,
        Stmt::Expr(s) => s.value.is_string_literal_expr(),
        // A subscript target can call a function even with a literal RHS.
        Stmt::Assign(s) => s.targets.iter().all(Expr::is_name_expr) && syntax::constant(&s.value),
        Stmt::AnnAssign(s) => s.value.as_deref().is_none_or(syntax::constant),
        _ => false,
    }
}

impl Emitter<'_, '_> {
    // Find the module's `Final` names that can be Rust constants. ty rejects
    // any other binding of a `Final` name, so a constant needs only a value
    // that no code can observe before it exists: a literal bound before the
    // module runs any code that could read it.
    pub(super) fn find_constants(&mut self, suite: &[&Stmt]) {
        let mut slot = 0;
        for &stmt in suite {
            if !inert(stmt) {
                break;
            }
            let Stmt::AnnAssign(assign) = stmt else {
                continue;
            };
            let (Expr::Name(name), Some(value)) = (assign.target.as_ref(), &assign.value) else {
                continue;
            };
            let Some((item, value, ty)) = literal(value) else {
                continue;
            };
            if analysis::is_final(&self.model, name) {
                let constant = Constant {
                    slot,
                    item,
                    value,
                    ty,
                };
                let key = (self.module, name.id.to_string());
                self.shared.constants.insert(key, constant);
                slot += 1;
            }
        }
    }

    // Report whether a name of this module's top level is a constant.
    pub(super) fn is_final_constant(&self, name: &ExprName) -> bool {
        let key = (self.module, name.id.to_string());
        self.shared.constants.contains_key(&key)
    }

    // Read a module's constant at the type ty narrows it to, if the name is
    // one. A constant no conversion reaches becomes module state, and the
    // program emits again.
    pub(super) fn read_constant(
        &mut self,
        module: usize,
        name: &str,
        narrowed: RustType,
    ) -> Option<Typed> {
        let key = (module, name.to_owned());
        let constant = self.shared.constants.get(&key)?;
        let id = constant.id();
        let path = if module == self.module {
            quote!(#id)
        } else {
            let module = format_ident!("m{module}");
            quote!(crate::#module::#id)
        };
        let value = match constant.ty {
            RustType::Int => quote!(PyInt::from(#path)),
            RustType::String => quote!(String::from(#path)),
            _ => path,
        };
        if let Some(value) = super::expr::convert((value, constant.ty), narrowed) {
            return Some((value, narrowed));
        }
        self.shared.constants.remove(&key);
        self.shared.retry = true;
        None
    }
}

// Declare a module's constants.
pub(super) fn declare_constants(shared: &Shared, index: usize) -> TokenStream {
    let mut constants = shared
        .constants
        .iter()
        .filter(|((module, _), _)| *module == index)
        .map(|((_, name), constant)| (name, constant))
        .collect::<Vec<_>>();
    constants.sort_by_key(|(_, constant)| constant.slot);
    let visibility = (index != 0).then(|| quote!(pub(crate)));
    let items = constants.into_iter().map(|(name, constant)| {
        let name = format!(" {name}");
        let (id, item, value) = (constant.id(), &constant.item, &constant.value);
        quote! {
            #[doc = #name]
            #visibility const #id: #item = #value;
        }
    });
    quote!(#(#items)*)
}
