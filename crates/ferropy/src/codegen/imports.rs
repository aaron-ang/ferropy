//! Emit import statements and check that the names they bind are bound
//! where code reads them.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{
    Alias, Decorator, Expr, ExprAttribute, ExprList, ExprName, ExprTuple, Identifier, Stmt,
    StmtClassDef, StmtFunctionDef, StmtImportFrom,
};
use ruff_text_size::Ranged;
use ty_module_resolver::Module as ResolvedModule;
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::types::Type;

use super::{
    Emitter, Signature, Unsupported,
    expr::{self, Typed},
    finals,
    scope::{Access, BoundGlobal},
};
use crate::analysis::{
    self, Annotations,
    aliases::{self, InferredType},
    decorators, exceptions,
};
use crate::program::{self, Binding, Source, bound_name};
use crate::rust_type::RustType;

fn bound_names<'s>(stmts: impl IntoIterator<Item = &'s Stmt>) -> HashSet<String> {
    let mut names = HashSet::new();
    for stmt in stmts {
        let (aliases, from) = match stmt {
            Stmt::Import(import) => (&import.names, false),
            Stmt::ImportFrom(import) => (&import.names, true),
            _ => continue,
        };
        names.extend(
            aliases
                .iter()
                .map(|alias| bound_name(alias, from).to_owned()),
        );
    }
    names
}

// Run `guard`, if any, before evaluating `value`.
pub(super) fn guarded(guard: Option<TokenStream>, (value, ty): Typed) -> Typed {
    match guard {
        Some(guard) => (quote!({ #guard #value }), ty),
        None => (value, ty),
    }
}

impl Emitter<'_, '_> {
    // Find the names that the module binds before it runs any code that
    // could call its functions. Its functions read imported ones without a
    // check, and may read any of them where a builtin shares the name. The
    // gate rejects `del`, so no code unbinds them later.
    pub(super) fn find_early_bindings(&mut self, suite: &[&Stmt]) {
        let prefix = suite
            .iter()
            .copied()
            .take_while(|&stmt| finals::inert(self.program, self.module, stmt))
            .collect::<Vec<_>>();
        let mut early = bound_names(prefix.iter().copied());
        for stmt in &prefix {
            let targets = match stmt {
                Stmt::ClassDef(class) => {
                    early.insert(class.name.to_string());
                    continue;
                }
                Stmt::FunctionDef(def) => {
                    early.insert(def.name.to_string());
                    continue;
                }
                Stmt::Assign(assign) => assign.targets.iter().collect(),
                Stmt::AnnAssign(assign) if assign.value.is_some() => vec![assign.target.as_ref()],
                _ => continue,
            };
            early.extend(
                targets
                    .into_iter()
                    .filter_map(Expr::as_name_expr)
                    .map(|name| name.id.to_string()),
            );
        }
        self.early = Rc::new(early);
        let mut early_modules = HashMap::<_, Vec<_>>::new();
        for stmt in prefix {
            let (aliases, from) = match stmt {
                Stmt::Import(import) => (&import.names, false),
                Stmt::ImportFrom(import) => (&import.names, true),
                _ => continue,
            };
            for alias in aliases {
                let modules = early_modules
                    .entry(bound_name(alias, from).to_owned())
                    .or_default();
                // Any other import binds the name to something else.
                if from || alias.asname.is_some() {
                    modules.clear();
                } else {
                    modules.push(alias.name.to_string());
                }
            }
        }
        self.early_modules = Rc::new(early_modules);
    }

    // Run the initializers of the modules an import names, in order, then
    // bind the names it imports. A module or function has no runtime value,
    // since ty resolves every use of a module and functions are called by
    // path, so its name only records that the import ran. Importing `typing`
    // has no effect a program can observe.
    fn run_imports(&mut self, modules: Vec<usize>) {
        for module in modules {
            let module = format_ident!("m{module}");
            self.push(quote!(crate::#module::run()?;));
        }
    }

    pub(super) fn import(&mut self, stmt: &Stmt) -> Result<()> {
        let import = match stmt {
            Stmt::ImportFrom(import) => import,
            Stmt::Import(import) => {
                for alias in &import.names {
                    if import.is_lazy {
                        let modules = if alias.asname.is_none() && alias.name.contains('.') {
                            self.program.import_top_level(self.module, alias)
                        } else {
                            self.program.import_alias(self.module, alias)
                        };
                        self.bind_lazy_marker(bound_name(alias, false), &modules, None);
                    } else {
                        self.run_imports(self.program.import_alias(self.module, alias));
                        self.bind_import(bound_name(alias, false));
                    }
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        if let Source::Library(module) =
            self.program
                .source(self.module, import.module.as_deref(), import.level)
        {
            return self.library_import(import, &module);
        }
        if !import.is_lazy {
            self.run_imports(self.program.import_from(self.module, import));
        }
        let source = self.program.source_index(self.module, import);
        let package = self
            .model
            .resolve_module(import.module.as_deref(), import.level);
        for alias in &import.names {
            self.import_from_alias(import, source, package, alias)?;
        }
        Ok(())
    }

    fn import_from_alias(
        &mut self,
        import: &StmtImportFrom,
        source: Option<usize>,
        package: Option<ResolvedModule<'_>>,
        alias: &Alias,
    ) -> Result<()> {
        let name = alias.asname.as_ref().unwrap_or(&alias.name);
        let ty = alias.inferred_type(&self.model);
        let binding = source.map(|source| self.program.binding(source, &alias.name));
        // A variable can hold a function too.
        let function = source.map_or_else(
            || matches!(ty, Some(Type::FunctionLiteral(_))),
            |source| self.program.names_function(source, &alias.name),
        );
        // A module holds an exception class of `asyncio` as a value.
        let library = matches!(binding, Some(Binding::External))
            && ty.is_some_and(|ty| exceptions::nearest(&self.model, ty).is_some());
        let class = !library && matches!(ty, Some(Type::ClassLiteral(_)));
        // Calls reach a function by path, so the function a module binds
        // must not depend on the path the module took.
        if (function || class)
            && let Some(Binding::Block(module)) = binding
        {
            let module = &self.program.modules[module].name;
            return Err(Unsupported::operation(
                alias,
                format!(
                    "importing `{}`, which `{module}` binds in a block",
                    alias.name
                ),
            ));
        }
        let type_name = ty.is_some_and(|ty| aliases::is_type_object(&self.model, ty))
            || source.is_some_and(|source| self.program.names_alias(source, &alias.name));
        if type_name && self.returns.is_none() && self.stores_value(name) {
            return Err(Unsupported::operation(
                alias,
                format!("importing the type variable or alias `{name}` over a value"),
            ));
        }
        // Importing a submodule needs no name that the package binds.
        // Another module needs a check unless the source always binds it.
        let reexport = matches!(ty, Some(Type::ModuleLiteral(_)))
            && package
                .is_some_and(|package| program::submodule(&self.model, package, alias).is_none())
            && (source.is_some_and(|source| self.program.modules[source].cyclic)
                || !matches!(binding, Some(Binding::Module | Binding::External)));
        if reexport && let Some(source) = source {
            self.check_reexport(source, alias.name.as_str(), alias)?;
        }
        let marker = type_name || function || class || matches!(ty, Some(Type::ModuleLiteral(_)));
        let source_lazy = source.is_some_and(|source| {
            self.program.modules[source]
                .lazy_names
                .contains(alias.name.as_str())
        });
        let needs_check = source.is_some_and(|source| {
            type_name
                || reexport
                || source_lazy
                || (self.program.modules[source].cyclic || self.block_function(source, alias))
                    && (function || class)
        });
        if import.is_lazy {
            return self.bind_lazy_from_alias(
                import,
                source,
                alias,
                marker,
                type_name,
                needs_check,
            );
        }
        match source {
            Some(source) if !marker => {
                let narrowed = self.ty(alias)?;
                let (value, ty) =
                    self.read_global(source, alias.name.as_str(), narrowed, Access::Import)?;
                self.bind(name.as_str(), name.range(), value, ty)?;
            }
            Some(source) if needs_check => {
                let (check, _) =
                    self.read_global(source, alias.name.as_str(), RustType::None, Access::Import)?;
                self.push(quote!(#check;));
                if type_name {
                    self.bind_type(name.as_str());
                } else {
                    self.bind_import(name.as_str());
                }
            }
            None if program::imports_type_checking(import, alias) => {
                self.bind(name.as_str(), name.range(), quote!(false), RustType::Bool)?;
            }
            _ => self.bind_import(name.as_str()),
        }
        Ok(())
    }

    fn bind_lazy_from_alias(
        &mut self,
        import: &StmtImportFrom,
        source: Option<usize>,
        alias: &Alias,
        marker: bool,
        type_name: bool,
        needs_check: bool,
    ) -> Result<()> {
        let name = alias.asname.as_ref().unwrap_or(&alias.name);
        let modules = self.program.import_from_alias(self.module, import, alias);
        match source {
            Some(source) if !marker => {
                self.bind_lazy_value(name.as_str(), source, alias, &modules)?;
            }
            Some(source) => {
                let check = if needs_check {
                    Some(
                        self.read_global(
                            source,
                            alias.name.as_str(),
                            RustType::None,
                            Access::Import,
                        )?
                        .0,
                    )
                } else {
                    None
                };
                self.bind_lazy_marker(name.as_str(), &modules, check);
                if type_name {
                    self.unbind_valued_type(name.as_str());
                }
            }
            None if program::imports_type_checking(import, alias) => {
                self.bind(name.as_str(), name.range(), quote!(false), RustType::Bool)?;
            }
            None => self.bind_import(name.as_str()),
        }
        Ok(())
    }

    // Bind a name to a lazy resolver for a module, function, class or type.
    fn bind_lazy_marker(&mut self, key: &str, modules: &[usize], check: Option<TokenStream>) {
        self.bound.insert(key.to_owned());
        self.poisoned.remove(key);
        let (path, _) = self.global(self.module, key, RustType::None);
        let storage = self.widen_global(self.module, key, RustType::None);
        let unit =
            expr::convert((quote!(()), RustType::None), storage).expect("storage holds unit");
        if modules.is_empty() && check.is_none() {
            self.push(quote!(rt::Global::store(&#path, #unit);));
            return;
        }
        let runs = modules.iter().map(|module| {
            let module = format_ident!("m{module}");
            quote!(crate::#module::run()?;)
        });
        let check = check.map(|check| quote!(#check;));
        self.push(quote!(rt::Global::store_lazy(&#path, || { #(#runs)* #check Ok(#unit) });));
    }

    // Bind a name to a lazy resolver for a value imported from `source`.
    // When `source` is already loaded and has bound the name, Python binds
    // the value immediately instead of storing a lazy proxy.
    fn bind_lazy_value(
        &mut self,
        key: &str,
        source: usize,
        alias: &Alias,
        modules: &[usize],
    ) -> Result<()> {
        let narrowed = self.ty(alias)?;
        let (path, _) = self.global(self.module, key, narrowed);
        let storage = self.widen_global(self.module, key, narrowed);
        self.bound.insert(key.to_owned());
        self.poisoned.remove(key);
        let (resolved, resolved_ty) =
            self.read_global(source, alias.name.as_str(), narrowed, Access::Import)?;
        let resolved = expr::convert((resolved, resolved_ty), storage)
            .expect("storage holds every assigned type");
        let runs = modules.iter().map(|module| {
            let module = format_ident!("m{module}");
            quote!(crate::#module::run()?;)
        });
        let lazy = quote!(rt::Global::store_lazy(&#path, || { #(#runs)* Ok(#resolved) }););
        let src_mod = format_ident!("m{source}");
        match self.read_bound_global(source, alias.name.as_str(), narrowed)? {
            BoundGlobal::Constant(constant) => {
                let eager =
                    expr::convert(constant, storage).expect("storage holds every assigned type");
                self.push(quote! {
                    if rt::Module::loaded(&crate::#src_mod::MODULE) {
                        rt::Global::store(&#path, #eager);
                    } else {
                        #lazy
                    }
                });
            }
            BoundGlobal::Slot {
                path: src_path,
                value,
            } => {
                let eager =
                    expr::convert(value, storage).expect("storage holds every assigned type");
                self.push(quote! {
                    if rt::Module::loaded(&crate::#src_mod::MODULE)
                        && let Some(bound) = rt::Global::try_bound(&#src_path)
                    {
                        rt::Global::store(&#path, #eager);
                    } else {
                        #lazy
                    }
                });
            }
        }
        Ok(())
    }

    // Reject a read at `node` of a module that `module` binds as `name` more
    // than once in an import cycle, where the read can run between them. Uses
    // of a module resolve to the last one.
    fn check_reexport(&self, module: usize, name: &str, node: &impl Ranged) -> Result<()> {
        let module = &self.program.modules[module];
        if module.cyclic && analysis::global_definitions(&module.model, name).len() > 1 {
            let module = &module.name;
            return Err(Unsupported::operation(
                node,
                format!("reading the module `{name}`, which `{module}` binds more than once"),
            ));
        }
        Ok(())
    }

    // Check that the names of the typing decorators in `decorators` are bound.
    // Nothing else about them runs.
    pub(super) fn check_markers(&mut self, decorators: &[Decorator]) -> Result<()> {
        for decorator in decorators {
            if decorators::marks(&self.model, decorator) {
                // A class body can bind the name too, but only later.
                let body = self.class_body.take();
                let checks = self.check_bound(&decorator.expression);
                self.class_body = body;
                self.push(checks?);
            }
        }
        Ok(())
    }

    // Check that the names in `annotation` are bound, if Python evaluates it
    // when it runs the code around it.
    pub(super) fn check_annotation(&mut self, annotation: &Expr) -> Result<()> {
        let suite = self.program.modules[self.module].parsed.suite();
        if analysis::annotations(suite, self.python()) == Annotations::Evaluated {
            let checks = self.check_bound(annotation)?;
            self.push(checks);
        }
        Ok(())
    }

    // Check the annotations of `def` in the order that Python evaluates them.
    pub(super) fn check_signature(&mut self, def: &StmtFunctionDef) -> Result<()> {
        let parameters = &def.parameters;
        let annotations = [&parameters.args, &parameters.posonlyargs]
            .into_iter()
            .flatten()
            .map(|parameter| &parameter.parameter)
            .chain(parameters.vararg.as_deref())
            .chain(
                parameters
                    .kwonlyargs
                    .iter()
                    .map(|parameter| &parameter.parameter),
            )
            .chain(parameters.kwarg.as_deref())
            .filter_map(|parameter| parameter.annotation())
            .chain(def.returns.as_deref());
        for annotation in annotations {
            self.check_annotation(annotation)?;
        }
        Ok(())
    }

    // Report whether `name`, in a class body, reads what the body binds.
    fn reads_member(&self, name: &ExprName) -> bool {
        let db: &dyn ty_python_core::Db = self.model.db();
        let scope = self.model.scope(name.into());
        self.model
            .reaching_definitions(name)
            .is_some_and(|reaching| {
                let mut definitions = reaching.definitions().iter();
                definitions.any(|definition| Some(definition.file_scope(db)) == scope)
            })
    }

    // Return the checks that the names in `value`, a type or a default that
    // nothing uses, are bound, which Python makes when it evaluates it.
    pub(super) fn check_bound(&mut self, value: &Expr) -> Result<TokenStream> {
        let mut checks = TokenStream::new();
        match value {
            Expr::Name(name) => {
                if self.class_body.is_some()
                    && self.reads_member(name)
                    && let Some((value, _)) = self.class_name(name)?
                {
                    return Ok(quote!(let _ = #value;));
                }
                // A type parameter is bound wherever code can name it.
                let db: &dyn ty_python_core::Db = self.model.db();
                let bound = self
                    .model
                    .reaching_definitions(name)
                    .is_none_or(|reaching| {
                        let mut definitions = reaching.definitions().iter();
                        definitions.all(|definition| {
                            matches!(
                                definition.kind(db),
                                DefinitionKind::TypeVar(_)
                                    | DefinitionKind::ParamSpec(_)
                                    | DefinitionKind::TypeVarTuple(_)
                            )
                        })
                    });
                if !bound && !self.poisoned.contains(name.id.as_str()) {
                    let guard = self.guard(name)?;
                    checks.extend(quote!(#guard));
                    let key = name.id.as_str();
                    // A call may have run a function that deletes the name.
                    if self.rebound.contains(key)
                        && (self.declared.contains(key)
                            || analysis::module_level(&self.model, name))
                    {
                        let (path, _) = self.global(self.module, key, RustType::None);
                        checks.extend(quote!(rt::Global::name(&#path, #key)?;));
                    }
                }
            }
            Expr::Attribute(attr) => {
                checks.extend(
                    if self.program.module_of(self.module, &attr.value).is_some() {
                        self.attribute_checks(attr)?
                    } else {
                        self.check_bound(&attr.value)?
                    },
                );
            }
            Expr::Starred(starred) => checks.extend(self.check_bound(&starred.value)?),
            Expr::Subscript(subscript) => {
                checks.extend(self.check_bound(&subscript.value)?);
                checks.extend(self.check_bound(&subscript.slice)?);
            }
            Expr::BinOp(union) => {
                checks.extend(self.check_bound(&union.left)?);
                checks.extend(self.check_bound(&union.right)?);
            }
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for element in elts {
                    checks.extend(self.check_bound(element)?);
                }
            }
            _ => {}
        }
        Ok(checks)
    }

    // Return the checks that a read of the module attribute `attr`, as in
    // `module.NAME`, runs before the read: that its module is bound, and that
    // a module in an import cycle has bound `NAME`.
    pub(super) fn attribute_checks(&mut self, attr: &ExprAttribute) -> Result<TokenStream> {
        let guard = self.guard_module(&attr.value)?;
        let mut checks = quote!(#guard);
        if let Some(module) = self.program.module_of(self.module, &attr.value) {
            let name = attr.attr.as_str();
            if self.program.modules[module].cyclic
                || self.program.modules[module].lazy_names.contains(name)
            {
                let (check, _) =
                    self.read_global(module, name, RustType::None, Access::Attribute)?;
                checks.extend(quote!(#check;));
            } else if let Binding::Block(owner) = self.program.binding(module, name) {
                let owner = &self.program.modules[owner].name;
                return Err(Unsupported::operation(
                    attr,
                    format!("reading `{name}`, which `{owner}` binds in a block"),
                ));
            }
        }
        Ok(checks)
    }

    // Report whether the module's state holds values under `name`.
    fn stores_value(&self, name: &str) -> bool {
        let key = (self.module, name.to_owned());
        let global = self.shared.globals.get(&key);
        global.is_some_and(|(_, ty)| *ty != RustType::None)
    }

    // Report whether `module` binds the name that `alias` imports by a def
    // in a block, which may not have run.
    fn block_function(&self, module: usize, alias: &Alias) -> bool {
        match self.program.binding(module, &alias.name) {
            Binding::Function(source, def) => {
                source == module
                    && self.shared.signatures[source]
                        .get(def.name.as_str())
                        .is_some_and(|sig| sig.block)
            }
            _ => false,
        }
    }

    // Bind a name that an import gives no runtime value. Module state
    // records the binding when a function checks it.
    pub(super) fn bind_import(&mut self, name: &str) {
        self.bound.insert(name.to_owned());
        self.poisoned.remove(name);
        let key = (self.module, name.to_owned());
        if self.returns.is_none()
            && (self.program.modules[self.module].cyclic
                || self.program.modules[self.module].lazy_names.contains(name)
                || matches!(self.shared.globals.get(&key), Some((_, RustType::None))))
        {
            // The gate rejects reads of a type from another module, so state
            // that later holds a value needs no record of the type.
            if let (path, RustType::None) = self.global(self.module, name, RustType::None) {
                self.push(quote!(rt::Global::store(&#path, ());));
            }
        }
    }

    // Bind a name to a type. A name that the module also gives values stays
    // unbound, because native code can read it only after such a value.
    pub(super) fn bind_type(&mut self, name: &str) {
        self.bind_import(name);
        self.unbind_valued_type(name);
    }

    fn unbind_valued_type(&mut self, name: &str) {
        let definitions = analysis::global_definitions(&self.model, name);
        let valued = definitions.len() > 1
            && definitions
                .iter()
                .any(|&definition| !self.program.binds_alias(definition));
        if self.returns.is_none() && valued {
            self.bound.remove(name);
        }
    }

    // Check the name at the base of a module expression such as `pkg.core`,
    // and that each submodule it reads through a package was imported.
    pub(super) fn guard_module(&mut self, expr: &Expr) -> Result<Option<TokenStream>> {
        let mut steps = Vec::new();
        let mut base = expr;
        while let Expr::Attribute(attr) = base {
            steps.push((base, attr));
            base = &attr.value;
        }
        let Expr::Name(name) = base else {
            return Ok(None);
        };
        let mut guard = self.guard(name)?;
        let mut dotted = name.id.to_string();
        for (expr, step) in steps.into_iter().rev() {
            dotted = format!("{dotted}.{}", step.attr);
            self.check_submodule(name, expr, step, &dotted)?;
            let Some(parent) = self.program.module_of(self.module, &step.value) else {
                continue;
            };
            let package = &self.program.modules[parent].name;
            let attr = step.attr.as_str();
            let submodule = self
                .program
                .module_of(self.module, expr)
                .filter(|&child| self.program.modules[child].name == format!("{package}.{attr}"));
            if let Some(child) = submodule {
                if self.program.modules[parent].lazy_names.contains(attr) {
                    let (check, _) =
                        self.read_global(parent, attr, RustType::None, Access::Attribute)?;
                    guard = Some(quote! { #guard #check; });
                } else if self.program.modules[self.module]
                    .lazy_submodules
                    .contains(&dotted)
                {
                    let module = format_ident!("m{child}");
                    guard = Some(quote! { #guard crate::#module::run()?; });
                } else if self.program.modules[child].cyclic {
                    let module = format_ident!("m{child}");
                    guard = Some(
                        quote! { #guard rt::Module::submodule(&crate::#module::MODULE, #package, #attr)?; },
                    );
                }
            } else if self.program.modules[parent].cyclic
                || self.program.modules[parent].lazy_names.contains(attr)
            {
                self.check_reexport(parent, attr, step)?;
                let (check, _) =
                    self.read_global(parent, attr, RustType::None, Access::Attribute)?;
                guard = Some(quote! { #guard #check; });
            }
        }
        Ok(guard)
    }

    // Python sets a package's attribute for a submodule when the submodule's
    // import finishes. So reading `pkg.core` needs the package's own code to
    // bind `core`, or an import of `pkg.core` that ran first: the one that
    // binds `pkg` on every path, or, in a function, one that runs before any
    // call can.
    fn check_submodule(
        &self,
        base: &ExprName,
        expr: &Expr,
        step: &ExprAttribute,
        dotted: &str,
    ) -> Result<()> {
        let Some(package) = self.program.module_of(self.module, &step.value) else {
            return Ok(());
        };
        let package = &self.program.modules[package];
        if bound_names(package.parsed.suite()).contains(step.attr.as_str()) {
            return Ok(());
        }
        // Another module that the package imports in a block is bound only
        // on the paths that ran the import.
        let submodule = format!("{}.{}", package.name, step.attr);
        let target = self.program.module_of(self.module, expr);
        if target.is_some_and(|target| self.program.modules[target].name != submodule) {
            return Err(Unsupported::unbound(
                step,
                format!(
                    "reading `{dotted}` before every path of `{}` binds it",
                    package.name
                ),
            ));
        }
        let covers = |name: &str| {
            name.strip_prefix(dotted)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        };
        if self.returns.is_some()
            && analysis::module_level(&self.model, base)
            && self
                .early_modules
                .get(base.id.as_str())
                .is_some_and(|names| names.iter().any(|name| covers(name)))
        {
            return Ok(());
        }
        let db: &dyn ty_python_core::Db = self.model.db();
        let parsed = &self.program.modules[self.module].parsed;
        let imported = self
            .model
            .reaching_definitions(base)
            .is_some_and(|reaching| {
                let definitions = reaching.definitions();
                !definitions.is_empty()
                    && definitions
                        .iter()
                        .all(|definition| match definition.kind(db) {
                            DefinitionKind::Import(kind) => {
                                let alias = kind.alias(parsed);
                                alias.asname.is_none() && covers(&alias.name)
                            }
                            _ => false,
                        })
            });
        if imported {
            return Ok(());
        }
        Err(Unsupported::unbound(
            step,
            format!("reading submodule `{dotted}` before every path imports it"),
        ))
    }

    // All imports supplying this name must resolve to the same function.
    // `verb` names what the code does with the function in a rejection.
    pub(super) fn imported_function(
        &mut self,
        call: &impl Ranged,
        name: &ExprName,
        verb: &str,
    ) -> Result<Option<(Signature, Option<TokenStream>)>> {
        let db: &dyn ty_python_core::Db = self.model.db();
        let Some(reaching) = self.model.reaching_definitions(name) else {
            return Ok(None);
        };
        let definitions = reaching.definitions();
        if definitions.is_empty()
            || !definitions
                .iter()
                .all(|definition| definition.kind(db).is_import())
        {
            return Ok(None);
        }
        let parsed = &self.program.modules[self.module].parsed;
        let mut found = None;
        for definition in definitions {
            let binding = match definition.kind(db) {
                DefinitionKind::ImportFrom(kind) => {
                    match self.program.source_index(self.module, kind.import(parsed)) {
                        Some(source) => self
                            .program
                            .binding(source, kind.alias(parsed).name.as_str()),
                        None => Binding::External,
                    }
                }
                _ => Binding::Other,
            };
            let construct = match binding {
                Binding::Function(module, StmtFunctionDef { name: defined, .. })
                | Binding::Class(module, StmtClassDef { name: defined, .. })
                    if found.is_none_or(|(other, name): (usize, &Identifier)| {
                        other == module && name.range() == defined.range()
                    }) =>
                {
                    found = Some((module, defined));
                    continue;
                }
                Binding::Function(..) | Binding::Class(..) | Binding::Library(_) => format!(
                    "{verb} `{}`, which imports bind to different definitions",
                    name.id
                ),
                Binding::Block(module) => format!(
                    "{verb} `{}`, which `{}` binds in a block",
                    name.id, self.program.modules[module].name
                ),
                Binding::External => {
                    format!("{verb} `{}`, which this module does not define", name.id)
                }
                Binding::Module | Binding::Other => {
                    format!("{verb} `{}`, which is not a function", name.id)
                }
            };
            return Err(Unsupported::operation(call, construct));
        }
        let signature = found
            .and_then(|(source, name)| self.shared.signatures[source].get(name.as_str()).cloned());
        let Some(signature) = signature else {
            if found.is_some() {
                bail!("{}: undeclared function", self.location(call.start()));
            }
            return Err(Unsupported::operation(
                call,
                format!("{verb} `{}`, which is not a function", name.id),
            ));
        };
        let guard = self.guard(name)?;
        Ok(Some((signature, guard)))
    }

    // Return the check that a name an import binds is bound where code reads
    // it, which Python reports as a `NameError`. A function can run before
    // the module's import does, so it checks module state, unless the import
    // runs before any call can. Elsewhere, every path must have bound it.
    pub(super) fn guard(&mut self, name: &ExprName) -> Result<Option<TokenStream>> {
        let key = name.id.as_str();
        let lazy = self.program.modules[self.module].lazy_names.contains(key);
        if self.returns.is_some() && analysis::module_level(&self.model, name) {
            if self.early.contains(key) && !lazy {
                return Ok(None);
            }
            self.check_builtin_fallback(name)?;
            let (path, _) = self.global(self.module, key, RustType::None);
            return Ok(Some(quote!(rt::Global::name(&#path, #key)?;)));
        }
        if self.bound.contains(key) {
            if lazy && self.returns.is_none() {
                let (path, _) = self.global(self.module, key, RustType::None);
                return Ok(Some(quote!(rt::Global::name(&#path, #key)?;)));
            }
            return Ok(None);
        }
        Err(Unsupported::unbound(
            name,
            format!("reading `{key}` before every path assigns it"),
        ))
    }
}
