use std::rc::Rc;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprName, Stmt};

use super::{Emitter, Shared, call_free, expr::Typed};
use crate::analysis::{aliases, decorators};
use crate::hir::decl::{HirLiteral, HirModule};
use crate::program::Program;
use crate::rust_type::RustType;
use crate::syntax;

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

// Return the Rust type and value of a lowered constant literal.
fn render_literal(literal: &HirLiteral) -> (TokenStream, TokenStream, RustType) {
    match literal {
        HirLiteral::Int(value) => (quote!(i64), quote!(#value), RustType::Int),
        HirLiteral::Float(value) => (quote!(f64), super::expr::float(*value), RustType::F64),
        HirLiteral::Bool(value) => (quote!(bool), quote!(#value), RustType::Bool),
        HirLiteral::String(value) => (quote!(&str), quote!(#value), RustType::String),
    }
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
    pub(super) fn find_constants(&mut self, hir_module: &HirModule) {
        let inert_end = hir_module
            .reachable
            .iter()
            .take_while(|&&stmt| inert(self.program, self.module, stmt))
            .count();
        let mut slot = 0;
        for global in &hir_module.globals {
            if global.stmt_index >= inert_end {
                break;
            }
            if !global.is_final {
                continue;
            }
            let Some(literal) = &global.literal else {
                continue;
            };
            let (item, value, ty) = render_literal(literal);
            let constant = Constant {
                slot,
                item,
                value,
                ty,
            };
            let key = (self.module, global.name.clone());
            Rc::make_mut(&mut self.shared.constants).insert(key, constant);
            slot += 1;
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
