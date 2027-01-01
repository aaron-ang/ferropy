use std::rc::Rc;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprName, Number, Stmt};

use super::{Emitter, Shared, call_free, expr::Typed};
use crate::rust_type::RustType;
use crate::{
    analysis::{self, aliases, decorators},
    hir::resolve::builtins,
    program::Program,
    syntax,
};

#[derive(Clone)]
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
    if let Some(value) = builtins::signed_literal(expr) {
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
// module's names. An imported module cannot reach this one: the gate
// rejects imports of the entry module and eager import cycles. The emitter
// skips this analysis for every module that participates in a cycle
// through a function.
pub(super) fn inert(program: &Program, module: usize, stmt: &Stmt) -> bool {
    let model = &program.modules[module].model;
    match stmt {
        _ if aliases::type_name(model, stmt).is_some() => true,
        Stmt::FunctionDef(def) => {
            call_free::literal_defaults(def) && !decorators::decorated(program, module, def)
        }
        Stmt::ClassDef(class) => {
            class.arguments.is_none() && class.body.iter().all(|stmt| inert(program, module, stmt))
        }
        Stmt::Pass(_) | Stmt::Import(_) | Stmt::ImportFrom(_) => true,
        Stmt::Expr(s) => syntax::inert(&s.value),
        // Storing in an element or attribute evaluates the target.
        Stmt::Assign(s) => s.targets.iter().all(Expr::is_name_expr) && syntax::constant(&s.value),
        Stmt::AnnAssign(s) => s.value.as_deref().is_none_or(syntax::constant),
        _ => false,
    }
}

impl Emitter<'_, '_> {
    // A Final literal can be constant only if no code can read it before binding.
    pub(super) fn find_constants(&mut self, suite: &[&Stmt]) {
        let mut slot = 0;
        for &stmt in suite {
            if !inert(self.program, self.module, stmt) {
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
                Rc::make_mut(&mut self.shared.constants).insert(key, constant);
                slot += 1;
            }
        }
    }

    pub(super) fn is_final_constant(&self, name: &ExprName) -> bool {
        let key = (self.module, name.id.to_string());
        self.shared.constants.contains_key(&key)
    }

    // Demote an unconvertible constant to module state and re-emit.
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
            self.shared.path(module, &id)
        };
        let value = match constant.ty {
            RustType::Int => quote!(PyInt::from(#path)),
            RustType::String => quote!(String::from(#path)),
            _ => path,
        };
        if let Some(value) = super::expr::convert((value, constant.ty), narrowed) {
            return Some((value, narrowed));
        }
        Rc::make_mut(&mut self.shared.constants).remove(&key);
        self.shared.retry = true;
        None
    }
}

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
