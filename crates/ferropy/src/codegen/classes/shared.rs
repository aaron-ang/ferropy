//! Decide which inherited instance methods can be emitted once taking
//! `&E{owner}` instead of one `copy_key` copy per concrete subclass.

use std::collections::HashSet;

use ruff_python_ast::{
    Expr, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::{
    Db, SemanticModel,
    types::{Type, TypeVarKind},
};

use crate::{
    analysis::{
        self,
        aliases::{self, InferredType},
        classes::{Classes, Lookup, Role, generic_base},
        decorators,
    },
    program::Program,
    rust_type::{self, RustType},
};

// Collect `(owner, method_name)` pairs eligible for a single shared `&E{owner}`
// method instead of per-subclass `copy_key` monomorphization.
pub(in crate::codegen) fn collect(
    program: &Program,
    classes: &Classes,
) -> HashSet<(usize, String)> {
    let mut shared = HashSet::new();
    for (owner, entry) in classes.entries.iter().enumerate() {
        if classes.is_metaclass(owner) || entry.enumeration.is_some() {
            continue;
        }
        let RustType::Object(owner_class) = program.classes.object(owner) else {
            continue;
        };
        if !owner_class.extended {
            continue;
        }
        let model = &program.modules[entry.module].model;
        if entry.statement.type_params.is_some()
            || entry
                .statement
                .bases()
                .iter()
                .any(|base| generic_base(model, base))
        {
            continue;
        }
        for stmt in &entry.statement.body {
            if analysis::unreachable(model, stmt.range()) {
                continue;
            }
            let Some(def) = stmt.as_function_def_stmt() else {
                continue;
            };
            if decorators::overload(model, def) {
                continue;
            }
            let (name, role) = classes.role_of(owner, def);
            if eligible(program, classes, model, owner, def, &name, role) {
                shared.insert((owner, name));
            }
        }
    }
    shared
}

fn eligible(
    program: &Program,
    classes: &Classes,
    model: &SemanticModel,
    owner: usize,
    def: &StmtFunctionDef,
    name: &str,
    role: Role,
) -> bool {
    if role != Role::Method || classes.is_dynamic_method(owner, role, name) {
        return false;
    }
    // Keep dunders and special exception-group hooks on per-subclass copies.
    if (name.starts_with("__") && name.ends_with("__"))
        || (classes.is_group(owner) && name == "derive")
    {
        return false;
    }
    if def.is_async || analysis::yields(def) || def.type_params.is_some() {
        return false;
    }
    if decorators::overloaded_method(model, classes.entries[owner].statement, name) {
        return false;
    }
    let Some(self_param) = def.parameters.iter_non_variadic_params().next() else {
        return false;
    };
    if self_param.parameter.annotation.is_some() {
        return false;
    }
    let self_name = self_param.name().as_str();
    if def
        .body
        .iter()
        .any(|stmt| analysis::stored_names(stmt).contains(&self_name))
    {
        return false;
    }
    // Only share when every class in `family(owner)` inherits this exact method.
    if !program.classes.family(owner).all(|concrete| {
        matches!(
            classes.lookup(concrete, name),
            Lookup::Function {
                owner: found,
                role: Role::Method,
                ..
            } if found == owner
        )
    }) {
        return false;
    }
    if signature_uses_typevar(program, model, owner, def) {
        return false;
    }
    let mut check = BodyCheck {
        program,
        classes,
        model,
        owner,
        self_name,
        ok: true,
    };
    for stmt in &def.body {
        check.visit_stmt(stmt);
        if !check.ok {
            return false;
        }
    }
    check.ok
}

// Report whether any parameter or return annotation of `def` is missing (for
// non-variadic parameters and the return type) or references `Self` / `TypeVar`.
fn signature_uses_typevar(
    program: &Program,
    model: &SemanticModel,
    owner: usize,
    def: &StmtFunctionDef,
) -> bool {
    for param in def.parameters.iter_non_variadic_params().skip(1) {
        let Some(annotation) = param.parameter.annotation.as_deref() else {
            return true;
        };
        let Some(ty) = annotation.inferred_type(model) else {
            return true;
        };
        if depends_on_subclass(program, model, owner, ty) {
            return true;
        }
    }
    for param in [&def.parameters.vararg, &def.parameters.kwarg]
        .into_iter()
        .flatten()
    {
        if let Some(annotation) = param.annotation.as_deref() {
            let Some(ty) = annotation.inferred_type(model) else {
                return true;
            };
            if depends_on_subclass(program, model, owner, ty) {
                return true;
            }
        }
    }
    let Some(returns) = def.returns.as_deref() else {
        return true;
    };
    let Some(ty) = returns.inferred_type(model) else {
        return true;
    };
    depends_on_subclass(program, model, owner, ty)
}

fn depends_on_subclass<'db>(
    program: &Program<'db>,
    model: &SemanticModel<'db>,
    owner: usize,
    ty: Type<'db>,
) -> bool {
    let db = model.db();
    if contains_typevar(db, ty) {
        return true;
    }
    let env = model.program_environment();
    let outside = rust_type::to_rust_type(db, &env, program.classes.scope(None), ty);
    let inside = rust_type::to_rust_type(db, &env, program.classes.scope(Some(owner)), ty);
    match (outside, inside) {
        (Ok(a), Ok(b)) => a != b,
        _ => true,
    }
}

fn contains_typevar<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    match aliases::expand(db, ty) {
        Type::TypeVar(variable) => matches!(
            variable.typevar(db).kind(db),
            TypeVarKind::TypingSelf { .. }
                | TypeVarKind::LegacyTypeVar
                | TypeVarKind::Pep695TypeVar
                | TypeVarKind::LegacyParamSpec
                | TypeVarKind::Pep695ParamSpec
        ),
        Type::Union(union) => union.elements(db).iter().any(|&t| contains_typevar(db, t)),
        Type::Intersection(intersection) => intersection
            .iter_positive(db)
            .any(|t| contains_typevar(db, t)),
        _ => false,
    }
}

struct BodyCheck<'a, 'db> {
    program: &'a Program<'db>,
    classes: &'a Classes<'a, 'db>,
    model: &'a SemanticModel<'db>,
    owner: usize,
    self_name: &'a str,
    ok: bool,
}

impl<'a> Visitor<'a> for BodyCheck<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if !self.ok {
            return;
        }
        match stmt {
            Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {
                self.ok = false;
                return;
            }
            Stmt::AnnAssign(assign)
                if assign
                    .annotation
                    .inferred_type(self.model)
                    .is_some_and(|ty| {
                        depends_on_subclass(self.program, self.model, self.owner, ty)
                    }) =>
            {
                self.ok = false;
                return;
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if !self.ok {
            return;
        }
        if analysis::is_super(self.model, expr) {
            self.ok = false;
            return;
        }
        match expr {
            Expr::Name(name) if name.id.as_str() == "super" => {
                self.ok = false;
                return;
            }
            Expr::Attribute(attr)
                if matches!(
                    attr.value.as_ref(),
                    Expr::Name(name) if name.id.as_str() == self.self_name
                ) =>
            {
                let attr_name = self.classes.mangled(Some(self.owner), &attr.attr);
                if !uniform_self_attribute(
                    self.program,
                    self.classes,
                    self.owner,
                    &attr_name,
                    attr.ctx.is_load(),
                ) {
                    self.ok = false;
                    return;
                }
            }
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}

// Report whether `self.<attr_name>` has uniform storage or dispatch across
// `family(owner)` so `&E{owner}` handles it identically for every subclass.
fn uniform_self_attribute(
    program: &Program,
    classes: &Classes,
    owner: usize,
    attr_name: &str,
    load: bool,
) -> bool {
    let home = classes.home(owner, attr_name);
    let uniform_instance = program.classes.family(owner).all(|concrete| {
        classes.declares(concrete, attr_name)
            && matches!(classes.lookup(concrete, attr_name), Lookup::Instance)
            && classes.home(concrete, attr_name) == home
    });
    if uniform_instance {
        return true;
    }
    if !load {
        return false;
    }
    match classes.lookup(owner, attr_name) {
        Lookup::Value {
            owner: val_owner,
            instance: false,
        } => program.classes.family(owner).all(|concrete| {
            matches!(
                classes.lookup(concrete, attr_name),
                Lookup::Value {
                    owner: found,
                    instance: false,
                } if found == val_owner
            )
        }),
        Lookup::Function {
            owner: fn_owner,
            role: fn_role @ (Role::Method | Role::Static),
            def,
        } => {
            if classes.is_dynamic_method(fn_owner, fn_role, attr_name) {
                return false;
            }
            let fn_model = &program.modules[classes.entries[fn_owner].module].model;
            if fn_role == Role::Method {
                let Some(def) = def else {
                    return false;
                };
                if signature_uses_typevar(program, fn_model, fn_owner, def) {
                    return false;
                }
            }
            program.classes.family(owner).all(|concrete| {
                matches!(
                    classes.lookup(concrete, attr_name),
                    Lookup::Function {
                        owner: found,
                        role,
                        ..
                    } if found == fn_owner && role == fn_role
                )
            })
        }
        _ => false,
    }
}
