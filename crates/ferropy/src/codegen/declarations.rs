//! Collect signatures before bodies so recursive calls resolve.

use std::{collections::HashSet, rc::Rc};

use anyhow::{Result, anyhow, bail};
use strum::IntoEnumIterator;

use super::defaults::default_key;
use super::expr::{Admitted, render_admitted};
use super::{
    Emitter, Signature, classes,
    functions::held,
    operands::Operand,
    state::{Capture, Coroutine},
};
pub(super) use crate::hir::decl::nested_key;
use crate::hir::decl::{HirClass, HirClassRole, HirFunction, HirParameter, HirProgram};
use crate::hir::dunder::Dunder;
use crate::hir::nodes::{ExprNode, FunctionDefNode, StmtNode};
use crate::hir::resolve::{
    Lookup, Role,
    call_free::{self, Reads, call_free},
};
use crate::hir::span::{Offset, Span, Spanned};
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    pub(super) fn declare_all(&mut self, hir: &HirProgram, module_index: usize) -> Result<()> {
        let hir_module = &hir.modules[module_index];
        let mut last_effect = Offset::default();
        // A display hashes the value that a name holds, which runs the
        // `__hash__` and `__eq__` of the program's classes.
        let reads = if self.classes.compares() {
            Reads::None
        } else {
            Reads::Names
        };
        let mut stored = HashSet::new();
        let mut class_cursor = 0;
        let mut fn_cursor = 0;
        for (stmt_index, &stmt_handle) in hir_module.reachable.iter().enumerate() {
            let stmt = self.arena.stmt(stmt_handle);
            // Replacing a global can drop a value, which runs code.
            let names = self.resolve().stored_names(StmtNode::from_ast(stmt));
            let drops = self.classes.finalizes()
                && call_free::is_assignment(stmt)
                && names
                    .iter()
                    .any(|name| stored.contains(name) || self.rebound.contains(*name));
            stored.extend(names);
            if drops || !call_free(self.program, self.classes, self.module, stmt, false, reads) {
                last_effect = stmt_handle.end();
            }
            while let Some(&class_index) = hir_module.classes.get(class_cursor)
                && hir.classes[class_index].stmt_index == Some(stmt_index)
            {
                self.declare_class(&hir.classes[class_index], last_effect)?;
                class_cursor += 1;
            }
            while let Some(hir_fn) = hir_module.functions.get(fn_cursor)
                && hir_fn.stmt_index == Some(stmt_index)
            {
                let key = hir_fn.key.clone();
                let declared = self.declare(hir_fn, key, None, last_effect);
                let name_range = self.arena.function_def(hir_fn.def).name.range();
                if self.undeclared(name_range, declared)? {
                    self.declare_nested(&mut vec![hir_fn], &hir_fn.nested)?;
                }
                fn_cursor += 1;
            }
        }
        for &class_index in &hir_module.local_classes {
            self.declare_class(&hir.classes[class_index], Offset::default())?;
        }
        Ok(())
    }

    // Declare a class, whose signature only says when its name is bound, and
    // the functions in its body.
    fn declare_class(&mut self, hir_class: &HirClass, last_effect: Offset) -> Result<()> {
        let index = hir_class.index;
        let class_key = hir_class.key.clone();
        let signature = Signature {
            module: self.module,
            name: class_key.clone(),
            last_effect,
            index: self.functions.len(),
            block: false,
            captures: Vec::new(),
            params: Vec::new(),
            annotated: Vec::new(),
            borrowed: Vec::new(),
            names: Vec::new(),
            class_parameter: None,
            defaults: Vec::new(),
            returns: self.program.classes.object(index),
            needs_wide: false,
            stored: false,
            coroutine: None,
        };
        Rc::make_mut(&mut self.functions).insert(class_key, signature);
        // Each class that inherits a method has its own copy, whose `self` has
        // the type of that class's objects, unless the method is shared across
        // the family via `&E{index}`.
        for concrete in self.program.classes.family(index).collect::<Vec<_>>() {
            self.in_class(index, concrete, |scope| {
                for method in &hir_class.methods {
                    let def = scope.arena.function_def(method.def);
                    let (name, role) = scope.classes.role_of(index, def);
                    if concrete != index && scope.is_shared_method(index, &name, role) {
                        continue;
                    }
                    let key = classes::copy_key(method.key.clone(), index, concrete);
                    let declared = scope.declare(method, key, None, last_effect);
                    scope.undeclared(def.name.range(), declared)?;
                }
                Ok::<_, anyhow::Error>(())
            })?;
        }
        self.declare_generated(index, last_effect)?;
        // The runtime calls these copies, which no code names.
        for name in Dunder::iter().filter(|name| name.called_by_runtime()) {
            if let Some(owner) = self.classes.method_owner(index, name)
                && owner != index
            {
                let owner_class = &self.classes.entries[owner];
                let key = classes::method_key(&owner_class.key, name.into(), Role::Method);
                let key = classes::copy_key(key, owner, index);
                Rc::make_mut(&mut self.shared.inherited).insert((owner_class.module, key));
            }
        }
        if self.classes.is_group(index)
            && let Lookup::Function {
                owner,
                role: Role::Method,
                ..
            } = self.classes.lookup(index, "derive")
            && owner != index
        {
            let owner_class = &self.classes.entries[owner];
            let key = classes::method_key(&owner_class.statement.name, "derive", Role::Method);
            let key = classes::copy_key(key, owner, index);
            Rc::make_mut(&mut self.shared.inherited).insert((owner_class.module, key));
        }
        let _ = matches!(hir_class.role, HirClassRole::Metaclass);
        Ok(())
    }

    // Declare the functions defined in the scope of the last function in
    // `chain`, which holds the functions around them outermost first, and the
    // functions nested in those.
    fn declare_nested<'a>(
        &mut self,
        chain: &mut Vec<&'a HirFunction>,
        nested_fns: &'a [HirFunction],
    ) -> Result<()> {
        for nested in nested_fns {
            let key = nested.key.clone();
            let declared = self
                .captures(chain, nested)
                .and_then(|captures| self.declare(nested, key, Some(captures), Offset::default()));
            let name_range = self.arena.function_def(nested.def).name.range();
            if self.undeclared(name_range, declared)? {
                chain.push(nested);
                self.declare_nested(chain, &nested.nested)?;
                chain.pop();
            }
        }
        Ok(())
    }

    // Record a def that failed to declare in a rejected program, whose body
    // is then only checked, and report whether it declared.
    fn undeclared(&mut self, name_range: Span, declared: Result<()>) -> Result<bool> {
        let Err(error) = declared else {
            return Ok(true);
        };
        if !self.shared.rejected() {
            return Err(error);
        }
        Rc::make_mut(&mut self.shared.undeclared).push((self.module, name_range));
        Ok(false)
    }

    // Report whether the emitter supports the kind of function `hir_fn` is. A
    // decorated module-level function must be `top`, which the gate ensures.
    fn translates(&self, hir_fn: &HirFunction, top: bool, nested: bool) -> bool {
        let def = self.arena.function_def(hir_fn.def);
        let args = &def.parameters;
        match hir_fn.role {
            None => top || nested || !hir_fn.decorated,
            Some(Role::Static) => true,
            Some(Role::Decorated)
                if self
                    .resolve()
                    .is_descriptor_def(FunctionDefNode::from_ast(def)) =>
            {
                false
            }
            Some(_) => !args.posonlyargs.is_empty() || !args.args.is_empty(),
        }
    }

    fn implicit_object_type(&self, class: usize, hir_fn: &HirFunction) -> RustType {
        if self.classes.is_metaclass(class) {
            RustType::Class
        } else if self.defining.is_some_and(|owner| {
            hir_fn.role == Some(Role::Method)
                && class == owner
                && self.is_shared_method(
                    owner,
                    &self
                        .classes
                        .role_of(owner, self.arena.function_def(hir_fn.def))
                        .0,
                    Role::Method,
                )
        }) {
            self.program.classes.object(class)
        } else {
            self.program.classes.exact(class)
        }
    }

    fn resolve_parameter(
        &self,
        hir_fn: &HirFunction,
        param: &HirParameter,
        same_class: bool,
    ) -> Result<(RustType, Option<Admitted>)> {
        let annotation = param.annotation.ok_or_else(|| {
            anyhow!(
                "{}: unannotated parameter",
                self.location(hir_fn.def.start())
            )
        })?;
        let annotation = self.arena.expr(annotation);
        if same_class && let Some(lowered_ty) = param.ty {
            return Ok((lowered_ty, param.admitted.clone().map(render_admitted)));
        }
        let mut ty = self.annotation(annotation)?;
        // A default, a generator and a coroutine outlive the call.
        if hir_fn.kind.yields() || hir_fn.kind.is_async() || param.default.is_some() {
            ty = held(ty);
        }
        Ok((ty, self.admitted(annotation)))
    }

    // Declare a function under `key`. A nested function has captures, and
    // keeps the defaults its def evaluates in locals that it captures too. A
    // function in a class body has a role, which says what its first
    // parameter takes.
    #[allow(clippy::too_many_lines)]
    fn declare(
        &mut self,
        hir_fn: &HirFunction,
        key: String,
        captures: Option<Vec<(Capture, RustType)>>,
        last_effect: Offset,
    ) -> Result<()> {
        let def = hir_fn.def;
        let role = hir_fn.role;
        let nested = captures.is_some();
        let top = !nested && !hir_fn.block;
        if !self.translates(hir_fn, top, nested) {
            bail!(
                "{}: unsupported function signature",
                self.location(def.start())
            );
        }
        let yields = hir_fn.kind.yields();
        let same_class = self.class == self.defining;
        let mut captures = captures.unwrap_or_default();
        let mut params = Vec::new();
        let mut annotated = Vec::new();
        let mut names = Vec::new();
        let mut defaults = Vec::new();
        let mut class_parameter = None;
        for param in &hir_fn.params {
            if param.kind.is_variadic() {
                let ty = param.ty.expect("variadic parameter has a fixed type");
                params.push(ty);
                annotated.push((ty, None));
                names.push(Some((param.name.clone(), param.kind)));
                defaults.push(None);
                continue;
            }
            if param.is_implicit {
                let name = Some((param.name.clone(), param.kind));
                // `cls` has no value: code in the class names it directly.
                if role == Some(Role::Class) {
                    class_parameter = name;
                } else {
                    let class = self.class.expect("a class holds its methods");
                    let ty = self.implicit_object_type(class, hir_fn);
                    params.push(ty);
                    annotated.push((ty, None));
                    names.push(name);
                    defaults.push(None);
                }
                continue;
            }
            // Start with the annotation's representation. Only an `int`
            // (possibly optional) can widen when a caller supplies a `bool`.
            let (mut ty, admitted) = self.resolve_parameter(hir_fn, param, same_class)?;
            annotated.push((ty, admitted));
            let default = if let Some(default) = param.default {
                let captures = nested.then_some(&mut captures);
                let local = default_key(classes::original(&key), &param.name);
                let default = Operand::Expr(ExprNode::from_ast(self.arena.expr(default)));
                Some(self.declare_default(&default, &mut ty, local, captures)?)
            } else {
                None
            };
            params.push(ty);
            names.push(Some((param.name.clone(), param.kind)));
            defaults.push(default);
        }
        let count = captures.len();
        let (captures, types): (Vec<Capture>, Vec<RustType>) = captures.into_iter().unzip();
        annotated.splice(0..0, types.iter().map(|&ty| (ty, None)));
        params.splice(0..0, types);
        names.splice(0..0, vec![None; count]);
        defaults.splice(0..0, vec![None; count]);
        let annotation = hir_fn
            .returns
            .annotation
            .map(|ann| ExprNode::from_ast(self.arena.expr(ann)))
            .ok_or_else(|| anyhow!("{}: unannotated return", self.location(def.start())))?;
        // The first definition keeps its signature, which its body emits with.
        if self.functions.contains_key(&key) {
            bail!("{}: duplicate function", self.location(def.start()));
        }
        let returns = if same_class && let Some(lowered_returns) = hir_fn.returns.ty {
            lowered_returns
        } else {
            self.declared_result(
                FunctionDefNode::from_ast(self.arena.function_def(def)),
                annotation,
                role,
            )?
        };
        let coroutine = hir_fn
            .kind
            .coroutine_resists_exit()
            .map(|resists_exit| Coroutine {
                name: classes::original(&key).to_owned(),
                resists_exit,
            });
        let signature = Signature {
            module: self.module,
            name: key.clone(),
            last_effect,
            index: self.functions.len(),
            block: hir_fn.block,
            borrowed: borrows(&params, captures.len(), yields),
            captures,
            params,
            annotated,
            names,
            class_parameter,
            defaults,
            returns,
            needs_wide: hir_fn.exported && !nested,
            stored: false,
            coroutine,
        };
        Rc::make_mut(&mut self.functions).insert(key, signature);
        Ok(())
    }
}

// Report which parameters a function borrows. It reads its first `captured`
// ones by value, and a generator outlives the call.
fn borrows(params: &[RustType], captured: usize, yields: bool) -> Vec<bool> {
    let parameters = params.iter().enumerate();
    parameters
        .map(|(index, ty)| index >= captured && !ty.is_copy() && !yields)
        .collect()
}
