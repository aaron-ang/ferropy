//! Find the modules that code loads without an import statement.

use ruff_db::{parsed, source};
use ruff_python_ast::{
    Expr, ExprCall, ExprName, InterpolatedStringElement, Number,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_module_resolver::{ImportingFile, ModuleName, ResolverEnvironment, ResolverFile};
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{SemanticModel, types::Type};

use crate::analysis::{self, aliases::InferredType, dead::Dead};

/// What a call loads.
pub(crate) enum Load {
    /// Every submodule of a package, which `pkgutil` lists.
    Submodules(ModuleName),
    /// The submodule of a package that `__import__` loads by a computed name.
    Submodule(ModuleName),
    /// The modules that literals name.
    Modules(Vec<ModuleName>),
    /// The modules of a package that only running the program tells, which
    /// the named function of `pkgutil` lists.
    UnknownPackage(&'static str),
    /// A module that `__import__` loads by a computed name.
    UnknownModule,
}

/// Return what the calls in `model`'s file outside its `dead` code load, each
/// with the range of its call. `resolver` finds the modules that relative
/// imports name.
pub(crate) fn loads<'db>(
    model: &SemanticModel<'db>,
    resolver: ResolverEnvironment<'db>,
    dead: &Dead,
) -> Vec<(TextRange, Load)> {
    // Most modules load nothing this way, and need no inference to tell.
    let text = source::source_text(model.db(), model.file());
    if !["pkgutil", "__import__"]
        .iter()
        .any(|name| text.contains(name))
    {
        return Vec::new();
    }
    let mut loads = Loads {
        model,
        resolver,
        dead,
        found: Vec::new(),
    };
    // Inference knows only the nodes of ty's own parse.
    let parsed = parsed::parsed_module(model.db(), model.python_file()).load(model.db());
    loads.visit_body(parsed.suite());
    loads.found
}

struct Loads<'m, 'db> {
    model: &'m SemanticModel<'db>,
    resolver: ResolverEnvironment<'db>,
    dead: &'m Dead,
    found: Vec<(TextRange, Load)>,
}

impl<'a> Visitor<'a> for Loads<'_, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr
            && !self.dead.contains(call.range())
            && let Some(load) = load(self.model, self.resolver, call)
        {
            self.found.push((call.range(), load));
        }
        visitor::walk_expr(self, expr);
    }
}

fn load<'db>(
    model: &SemanticModel<'db>,
    resolver: ResolverEnvironment<'db>,
    call: &ExprCall,
) -> Option<Load> {
    let argument = |name, position| call.arguments.find_argument_value(name, position);
    if analysis::builtin(model, &call.func, "__import__") {
        let absolute = argument("level", 4).is_none_or(|level| {
            matches!(level, Expr::NumberLiteral(level)
                if matches!(&level.value, Number::Int(level) if *level == 0))
        });
        let name = argument("name", 0)?;
        let load = match name {
            _ if !absolute => None,
            Expr::StringLiteral(name) => imported(name.value.to_str(), argument("fromlist", 3)),
            name => package(model, resolver, name).map(Load::Submodule),
        };
        return Some(load.unwrap_or(Load::UnknownModule));
    }
    search(model, resolver, call)
}

// The module `name` and the submodules of it that `fromlist` may name, which
// are any of them unless it lists literals.
fn imported(name: &str, fromlist: Option<&Expr>) -> Option<Load> {
    let module = ModuleName::new(name)?;
    let names = match fromlist {
        None | Some(Expr::NoneLiteral(_)) => &[][..],
        Some(Expr::List(list)) => &list.elts,
        Some(Expr::Tuple(tuple)) => &tuple.elts,
        Some(_) => return Some(Load::Submodules(module)),
    };
    let mut modules = vec![module.clone()];
    for name in names {
        match name
            .as_string_literal_expr()
            .map(|name| name.value.to_str())
        {
            None | Some("*") => return Some(Load::Submodules(module)),
            // Programs pass names such as `""` only to get the submodule
            // itself.
            Some(name) => modules.extend(ModuleName::new(name).map(|name| module.join(&name))),
        }
    }
    Some(Load::Modules(modules))
}

// What a call to a function of `pkgutil` that lists modules finds.
fn search<'db>(
    model: &SemanticModel<'db>,
    resolver: ResolverEnvironment<'db>,
    call: &ExprCall,
) -> Option<Load> {
    let function = ["iter_modules", "walk_packages"]
        .into_iter()
        .find(|name| analysis::standard_function(model, &call.func, &["pkgutil"], &[name]))?;
    let package = call
        .arguments
        .find_argument_value("path", 0)
        .and_then(|path| searched(model, resolver, path));
    Some(package.map_or(Load::UnknownPackage(function), Load::Submodules))
}

// The package that holds the module whose computed name is `expr`, which
// starts with the package's name or comes from a loop over a search with such
// a prefix.
fn package<'db>(
    model: &SemanticModel<'db>,
    resolver: ResolverEnvironment<'db>,
    expr: &Expr,
) -> Option<ModuleName> {
    let mut parts = Vec::new();
    split(expr, &mut parts);
    match *parts.first()? {
        Part::Text(text) => ModuleName::new(text.rsplit_once('.')?.0),
        Part::Computed(expr) => {
            let named = match expr {
                Expr::Attribute(attribute) if attribute.attr.as_str() == "__name__" => {
                    module(model, resolver, &attribute.value)
                }
                Expr::Name(name) if !analysis::implicit(model, name) => None,
                Expr::Name(name) if name.id == "__name__" => own(model, resolver),
                Expr::Name(name) if name.id == "__package__" => {
                    let file = model.file().path(model.db()).as_system_path()?;
                    let module = own(model, resolver)?;
                    if file.file_stem() == Some("__init__") {
                        Some(module)
                    } else {
                        module.parent()
                    }
                }
                _ => None,
            };
            if let Some(named) = named {
                return matches!(parts.get(1), Some(Part::Text(text)) if text.starts_with('.'))
                    .then_some(named);
            }
            let name = match expr {
                Expr::Attribute(attribute) => &attribute.value,
                expr => expr,
            };
            let call = iterated(model, name.as_name_expr()?)?;
            search(model, resolver, &call)?;
            package(
                model,
                resolver,
                call.arguments.find_argument_value("prefix", 1)?,
            )
        }
    }
}

enum Part<'a> {
    Text(&'a str),
    Computed(&'a Expr),
}

// Split the text that `expr` computes into what it joins, or formats.
fn split<'a>(expr: &'a Expr, parts: &mut Vec<Part<'a>>) {
    match expr {
        Expr::StringLiteral(text) => parts.push(Part::Text(text.value.to_str())),
        Expr::FString(text) => parts.extend(text.value.elements().map(|element| match element {
            InterpolatedStringElement::Literal(text) => Part::Text(&text.value),
            InterpolatedStringElement::Interpolation(part) => Part::Computed(&part.expression),
        })),
        Expr::BinOp(operation) => {
            split(&operation.left, parts);
            split(&operation.right, parts);
        }
        Expr::Call(call)
            if let Some(attribute) = call.func.as_attribute_expr()
                && attribute.attr.as_str() == "format" =>
        {
            split(&attribute.value, parts);
        }
        expr => parts.push(Part::Computed(expr)),
    }
}

// The name of `model`'s own module.
fn own<'db>(model: &SemanticModel<'db>, resolver: ResolverEnvironment<'db>) -> Option<ModuleName> {
    let db = model.db();
    let file = ResolverFile::new(db, model.file(), resolver);
    Some(
        ty_module_resolver::file_to_module(db, file)?
            .name(db)
            .clone(),
    )
}

// The call that a loop over its result, itself or through one variable, takes
// `name` from.
fn iterated(model: &SemanticModel, name: &ExprName) -> Option<ExprCall> {
    let db = model.db();
    let parsed = parsed::parsed_module(db, model.python_file()).load(db);
    let mut iterable = match definition(model, name)? {
        DefinitionKind::For(target) => target.iterable(&parsed),
        DefinitionKind::Comprehension(target) => target.iterable(&parsed),
        _ => return None,
    };
    if let Expr::Name(name) = iterable
        && let DefinitionKind::Assignment(assignment) = definition(model, name)?
        && assignment.unpack().is_none()
    {
        iterable = assignment.value(&parsed);
    }
    iterable.as_call_expr().cloned()
}

// The package whose `__path__` is `path`, itself or through one variable.
fn searched<'db>(
    model: &SemanticModel<'db>,
    resolver: ResolverEnvironment<'db>,
    path: &Expr,
) -> Option<ModuleName> {
    let db = model.db();
    match path {
        Expr::Attribute(attribute) if attribute.attr.as_str() == "__path__" => {
            module(model, resolver, &attribute.value)
        }
        Expr::Name(name) if name.id == "__path__" && analysis::implicit(model, name) => {
            own(model, resolver)
        }
        Expr::Name(name) => {
            let DefinitionKind::Assignment(assignment) = definition(model, name)? else {
                return None;
            };
            let parsed = parsed::parsed_module(db, model.python_file()).load(db);
            match assignment.value(&parsed) {
                path @ Expr::Attribute(_) if assignment.unpack().is_none() => {
                    searched(model, resolver, path)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

// The module that `expr` is. ty does not find installed modules, which the
// import that binds them names.
fn module<'db>(
    model: &SemanticModel<'db>,
    resolver: ResolverEnvironment<'db>,
    expr: &Expr,
) -> Option<ModuleName> {
    let db = model.db();
    if let Some(Type::ModuleLiteral(literal)) = expr.inferred_type(model) {
        return Some(literal.module(db).name(db).clone());
    }
    let name = match expr {
        Expr::Attribute(attribute) => {
            let parent = module(model, resolver, &attribute.value)?;
            return Some(parent.join(&ModuleName::new(attribute.attr.as_str())?));
        }
        Expr::Name(name) => name,
        _ => return None,
    };
    let parsed = parsed::parsed_module(db, model.python_file()).load(db);
    match definition(model, name)? {
        DefinitionKind::Import(import) => {
            let alias = import.alias(&parsed);
            let module = ModuleName::new(alias.name.as_str())?;
            // `import a.b` binds `a`.
            if alias.asname.is_some() {
                Some(module)
            } else {
                ModuleName::new(module.first_component())
            }
        }
        DefinitionKind::ImportFrom(from) => {
            let importing = ImportingFile::File(model.file(), resolver);
            let package =
                ModuleName::from_import_statement(db, importing, from.import(&parsed)).ok()?;
            Some(package.join(&ModuleName::new(from.alias(&parsed).name.as_str())?))
        }
        _ => None,
    }
}

// What binds `name` where it is read, if only one statement of the file can.
fn definition<'db>(
    model: &SemanticModel<'db>,
    name: &ExprName,
) -> Option<&'db DefinitionKind<'db>> {
    let db = model.db();
    let reaching = model.reaching_definitions(name)?;
    let &[definition] = reaching.definitions() else {
        return None;
    };
    (reaching.identifies_all_bindings() && definition.file(db) == model.file())
        .then(|| definition.kind(db))
}
