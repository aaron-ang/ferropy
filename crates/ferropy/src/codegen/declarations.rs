//! Collect signatures before bodies so recursive calls resolve.

use std::{collections::HashSet, ptr, rc::Rc, slice};

use anyhow::{Result, anyhow, bail};

use ruff_python_ast::{Stmt, StmtClassDef, StmtFunctionDef};
use ruff_text_size::{Ranged, TextSize};
use strum::IntoEnumIterator;
use ty_python_semantic::SemanticModel;

use super::call_free::{Reads, call_free};
use super::defaults::default_key;
use super::functions::{held, kind};
use super::{
    Emitter, Signature, classes,
    state::{Capture, Coroutine, Kind},
};
use crate::analysis::{
    self,
    classes::{Lookup, Role, Scope},
    decorators,
    dunder::Dunder,
};
use crate::exports;
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    pub(super) fn declare_all(&mut self, suite: &[&Stmt]) -> Result<()> {
        let mut last_effect = TextSize::default();
        // A display hashes the value that a name holds, which runs the
        // `__hash__` and `__eq__` of the program's classes.
        let reads = if self.classes.compares() {
            Reads::None
        } else {
            Reads::Names
        };
        let mut stored = HashSet::new();
        for &stmt in suite {
            // Replacing a global can drop a value, which runs code.
            let names = analysis::stored_names(stmt);
            let drops = self.classes.finalizes()
                && matches!(stmt, Stmt::Assign(_) | Stmt::AnnAssign(_))
                && names
                    .iter()
                    .any(|name| stored.contains(name) || self.rebound.contains(*name));
            stored.extend(names);
            if drops || !call_free(self.program, self.classes, self.module, stmt, false, reads) {
                last_effect = stmt.end();
            }
            if let Stmt::ClassDef(class) = stmt {
                self.declare_class(class, last_effect)?;
            }
            let body = slice::from_ref(stmt);
            for def in analysis::scope_functions(&self.model, body) {
                let key = def.name.to_string();
                let declared = self.declare(
                    def,
                    key.clone(),
                    None,
                    !direct(body, def),
                    last_effect,
                    None,
                );
                if self.undeclared(def, declared)? {
                    self.declare_nested(&mut vec![(def, key)])?;
                }
            }
        }
        let local_classes: Vec<&StmtClassDef> = self
            .classes
            .entries
            .iter()
            .filter(|entry| entry.module == self.module && matches!(entry.scope, Scope::Function))
            .map(|entry| entry.statement)
            .collect();
        for class in local_classes {
            self.declare_class(class, TextSize::default())?;
        }
        Ok(())
    }

    // Declare a class, whose signature only says when its name is bound, and
    // the functions in its body.
    fn declare_class(&mut self, class: &StmtClassDef, last_effect: TextSize) -> Result<()> {
        let index = self.classes.defined_by(&self.model, class);
        let class_key = self.classes.entries[index].key.clone();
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
                for (def, key, role) in scope.methods(index, class) {
                    let (name, _) = scope.classes.role_of(index, def);
                    if concrete != index && scope.is_shared_method(index, &name, role) {
                        continue;
                    }
                    let key = classes::copy_key(key, index, concrete);
                    let declared = scope.declare(def, key, None, false, last_effect, Some(role));
                    scope.undeclared(def, declared)?;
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
        Ok(())
    }

    // Declare the functions defined in the scope of the last function in
    // `chain`, which holds the functions around them outermost first with
    // their keys, and the functions nested in those.
    fn declare_nested(&mut self, chain: &mut Vec<(&StmtFunctionDef, String)>) -> Result<()> {
        let (outer, outer_key) = chain
            .last()
            .cloned()
            .expect("a function encloses nested ones");
        for nested in nested_functions(&self.model, outer) {
            let key = nested_key(&outer_key, &nested.name);
            let block = !direct(&outer.body, nested);
            let declared = self.captures(chain, nested).and_then(|captures| {
                self.declare(
                    nested,
                    key.clone(),
                    Some(captures),
                    block,
                    TextSize::default(),
                    None,
                )
            });
            if self.undeclared(nested, declared)? {
                chain.push((nested, key));
                self.declare_nested(chain)?;
                chain.pop();
            }
        }
        Ok(())
    }

    // Record a def that failed to declare in a rejected program, whose body
    // is then only checked, and report whether it declared.
    fn undeclared(&mut self, def: &StmtFunctionDef, declared: Result<()>) -> Result<bool> {
        let Err(error) = declared else {
            return Ok(true);
        };
        if !self.shared.rejected() {
            return Err(error);
        }
        Rc::make_mut(&mut self.shared.undeclared).push((self.module, def.name.range()));
        Ok(false)
    }

    // Report whether the emitter supports the kind of function `def` is. A
    // decorated module-level function must be `top`, which the gate ensures.
    fn translates(
        &self,
        def: &StmtFunctionDef,
        role: Option<Role>,
        top: bool,
        nested: bool,
    ) -> bool {
        let args = &def.parameters;
        match role {
            None => top || nested || !decorators::decorated(self.program, self.module, def),
            Some(Role::Static) => true,
            Some(Role::Decorated) if decorators::descriptor(&self.model, def).is_some() => false,
            Some(_) => !args.posonlyargs.is_empty() || !args.args.is_empty(),
        }
    }

    fn implicit_object_type(
        &self,
        class: usize,
        def: &StmtFunctionDef,
        role: Option<Role>,
    ) -> RustType {
        if self.classes.is_metaclass(class) {
            RustType::Class
        } else if self.defining.is_some_and(|owner| {
            role == Some(Role::Method)
                && class == owner
                && self.is_shared_method(owner, &self.classes.role_of(owner, def).0, Role::Method)
        }) {
            self.program.classes.object(class)
        } else {
            self.program.classes.exact(class)
        }
    }

    // Declare a function under `key`. A nested function has captures, and
    // keeps the defaults its def evaluates in locals that it captures too. A
    // function in a class body has a role, which says what its first
    // parameter takes.
    fn declare(
        &mut self,
        def: &StmtFunctionDef,
        key: String,
        captures: Option<Vec<(Capture, RustType)>>,
        block: bool,
        last_effect: TextSize,
        role: Option<Role>,
    ) -> Result<()> {
        let args = &def.parameters;
        let implicit = role.is_some_and(|role| role != Role::Static);
        let nested = captures.is_some();
        let top = !nested && !block;
        if !self.translates(def, role, top, nested) {
            bail!(
                "{}: unsupported function signature",
                self.location(def.start())
            );
        }
        let yields = analysis::yields(def);
        let mut captures = captures.unwrap_or_default();
        let mut params = Vec::new();
        let mut annotated = Vec::new();
        let mut names = Vec::new();
        let mut defaults = Vec::new();
        let mut class_parameter = None;
        for (index, param) in args.iter_non_variadic_params().enumerate() {
            let kind = kind(args, index);
            if implicit && index == 0 {
                let name = Some((param.name().to_string(), kind));
                // `cls` has no value: code in the class names it directly.
                if role == Some(Role::Class) {
                    class_parameter = name;
                } else {
                    let class = self.class.expect("a class holds its methods");
                    let ty = self.implicit_object_type(class, def, role);
                    params.push(ty);
                    annotated.push((ty, None));
                    names.push(name);
                    defaults.push(None);
                }
                continue;
            }
            let annotation = param.parameter.annotation.as_deref().ok_or_else(|| {
                anyhow!("{}: unannotated parameter", self.location(param.start()))
            })?;
            // Start with the annotation's representation. Only an `int`
            // (possibly optional) can widen when a caller supplies a `bool`.
            let mut ty = self.annotation(annotation)?;
            // A default, a generator and a coroutine outlive the call.
            if yields || def.is_async || param.default.is_some() {
                ty = held(ty);
            }
            annotated.push((ty, self.admitted(annotation)));
            let default = match param.default.as_deref() {
                Some(default) => {
                    let captures = nested.then_some(&mut captures);
                    let local = default_key(classes::original(&key), param.name());
                    Some(self.declare_default(default, &mut ty, local, captures)?)
                }
                None => None,
            };
            params.push(ty);
            names.push(Some((param.name().to_string(), kind)));
            defaults.push(default);
        }
        for (param, kind, ty) in [
            (&args.vararg, Kind::Variadic, RustType::Tuple),
            (&args.kwarg, Kind::Keywords, RustType::Dict),
        ] {
            if let Some(param) = param {
                params.push(ty);
                annotated.push((ty, None));
                names.push(Some((param.name.to_string(), kind)));
                defaults.push(None);
            }
        }
        let count = captures.len();
        let (captures, types): (Vec<Capture>, Vec<RustType>) = captures.into_iter().unzip();
        annotated.splice(0..0, types.iter().map(|&ty| (ty, None)));
        params.splice(0..0, types);
        names.splice(0..0, vec![None; count]);
        defaults.splice(0..0, vec![None; count]);
        let annotation = def
            .returns
            .as_deref()
            .ok_or_else(|| anyhow!("{}: unannotated return", self.location(def.start())))?;
        // The first definition keeps its signature, which its body emits with.
        if self.functions.contains_key(&key) {
            bail!("{}: duplicate function", self.location(def.start()));
        }
        let signature = Signature {
            module: self.module,
            name: key.clone(),
            last_effect,
            index: self.functions.len(),
            block,
            borrowed: borrows(&params, captures.len(), yields),
            captures,
            params,
            annotated,
            names,
            class_parameter,
            defaults,
            returns: self.declared_result(def, annotation, role)?,
            needs_wide: self.shared.kind.is_library()
                && self.module == 0
                && top
                && exports::selected(self.program, def),
            stored: false,
            coroutine: Coroutine::of(def, &key),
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

// The functions defined in the scope of `def`.
pub(super) fn nested_functions<'a>(
    model: &SemanticModel,
    def: &'a StmtFunctionDef,
) -> Vec<&'a StmtFunctionDef> {
    analysis::scope_functions(model, &def.body)
}

// The key of a function defined in the function with key `outer`, which no
// Python name can spell.
pub(super) fn nested_key(outer: &str, name: &str) -> String {
    format!("{outer}.<locals>.{name}")
}

// Report whether `def` is a statement of `body` rather than of a block in it.
fn direct(body: &[Stmt], def: &StmtFunctionDef) -> bool {
    body.iter().any(|stmt| {
        stmt.as_function_def_stmt()
            .is_some_and(|found| ptr::eq(found, def))
    })
}
