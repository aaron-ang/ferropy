//! Compares the table with the typeshed stubs that ty bundles, as ty resolves
//! them on each supported release.

use std::{collections::HashSet, fmt, ptr};

use ruff_db::parsed;
use ruff_python_ast::{Expr, ExprAttribute, ParameterWithDefault, PythonVersion, StmtFunctionDef};
use ruff_text_size::Ranged as _;
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{
    SemanticModel,
    types::{Type, ide_support},
};

use super::{Function, Item, Kind, MODULES};
use crate::{
    PYTHON_RELEASES,
    analysis::{self, aliases::InferredType},
    rust_type::{self, ClassTable, RustType},
    testing,
};

// How the table differs from typeshed on purpose.
#[derive(Debug, PartialEq, Eq, Hash)]
enum Difference<'a> {
    // Typeshed calls the parameter `listed` of the table `declared`.
    Name {
        listed: &'a str,
        declared: &'a str,
    },
    // Typeshed gives the result the type `declared`, not `listed`.
    Returns {
        listed: RustType,
        declared: RustType,
    },
    // Typeshed spells out some of the positional arguments that the variadic
    // parameter `rest` takes, to type each one.
    Counted {
        rest: &'a str,
    },
}

// Each intended difference, by module and name, with its reason.
const EXCEPTIONS: &[(&str, &str, Difference, &str)] = &[
    (
        "asyncio",
        "gather",
        Difference::Counted {
            rest: "coros_or_futures",
        },
        "typeshed has an overload for each number of awaitables up to six",
    ),
    (
        "math",
        "factorial",
        Difference::Name {
            listed: "n",
            declared: "x",
        },
        "math.integer has the same function and calls this positional-only parameter `n`",
    ),
    (
        "math",
        "sumprod",
        Difference::Returns {
            listed: RustType::Value,
            declared: RustType::F64,
        },
        "the sum of integers is an `int`, but typeshed declares only `float`",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shape {
    name: String,
    kind: Kind,
    required: bool,
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let presence = if self.required {
            "required"
        } else {
            "optional"
        };
        write!(f, "{} ({:?}, {presence})", self.name, self.kind)
    }
}

fn join(shapes: &[Shape]) -> String {
    let shapes: Vec<_> = shapes.iter().map(Shape::to_string).collect();
    shapes.join(", ")
}

struct Signature {
    overloads: Vec<Vec<Shape>>,
    // What the overloads take together.
    parameters: Vec<Shape>,
    returns: RustType,
}

// Whether the release has the name, and its signature if it is a function.
struct Declared {
    exists: bool,
    signature: Option<Signature>,
}

fn shapes(def: &StmtFunctionDef) -> Vec<Shape> {
    let parameters = &def.parameters;
    assert!(
        parameters.kwarg.is_none(),
        "`Kind` cannot express the `**` parameter of `{}`",
        def.name
    );
    let of_kind = |kind| {
        move |parameter: &ParameterWithDefault| Shape {
            name: parameter.name().to_string(),
            kind,
            required: parameter.default.is_none(),
        }
    };
    let rest = parameters.vararg.iter().map(|rest| Shape {
        name: rest.name.to_string(),
        kind: Kind::Rest,
        required: false,
    });
    parameters
        .posonlyargs
        .iter()
        .map(of_kind(Kind::PositionalOnly))
        .chain(parameters.args.iter().map(of_kind(Kind::Positional)))
        .chain(rest)
        .chain(parameters.kwonlyargs.iter().map(of_kind(Kind::KeywordOnly)))
        .collect()
}

// The parameters of a function with `overloads`. A call can leave out a
// parameter that some overload lacks or gives a default. A parameter whose
// kind differs between overloads appears once for each kind, which matches no
// entry of the table.
fn merge(mut overloads: Vec<Vec<Shape>>) -> Vec<Shape> {
    overloads.sort_by_key(Vec::len);
    let mut merged = overloads.pop().unwrap_or_default();
    for overload in overloads {
        let find = |shapes: &[Shape], wanted: &Shape| {
            shapes
                .iter()
                .position(|shape| shape.name == wanted.name && shape.kind == wanted.kind)
        };
        for shape in &mut merged {
            shape.required &= find(&overload, shape).is_some_and(|at| overload[at].required);
        }
        for shape in overload {
            if find(&merged, &shape).is_none() {
                merged.push(Shape {
                    required: false,
                    ..shape
                });
            }
        }
    }
    merged
}

// The representation of a value that typeshed gives the type `ty`.
fn representation<'db>(model: &SemanticModel<'db>, ty: Type<'db>) -> RustType {
    let classes = ClassTable::new(&[]);
    let environment = model.program_environment();
    match rust_type::to_rust_type(model.db(), &environment, classes.scope(None), ty) {
        _ if matches!(ty, Type::Never) => RustType::None,
        // `float` also means `int` in an annotation, but not in the
        // documentation of these names.
        Ok(RustType::Number) => RustType::F64,
        Ok(ty) => ty,
        // The type depends on the arguments.
        Err(_) => RustType::Value,
    }
}

// What typeshed declares for the name that `attr` reads, on the release of
// `model`.
fn declared(model: &SemanticModel, attr: &ExprAttribute) -> Declared {
    let db = model.db();
    let mut exists = false;
    let mut overloads = Vec::new();
    let mut returns = Vec::new();
    for definition in ide_support::definitions_for_attribute(model, attr) {
        let Some(definition) = definition.definition() else {
            continue;
        };
        let parsed = parsed::parsed_module(db, definition.python_file(db)).load(db);
        let stub = SemanticModel::new(db, definition.program_file(db));
        // Skip a declaration for other releases.
        if analysis::unreachable(&stub, definition.full_range(db, &parsed).range()) {
            continue;
        }
        exists = true;
        let DefinitionKind::Function(def) = definition.kind(db) else {
            continue;
        };
        let def = def.node(&parsed);
        overloads.push(shapes(def));
        let ty = def
            .returns
            .as_deref()
            .and_then(|annotation| annotation.inferred_type(&stub))
            .expect("typeshed annotates every result");
        // The annotation of an `async` function is what its coroutine gives.
        returns.push(if def.is_async {
            RustType::Coroutine
        } else {
            representation(&stub, ty)
        });
    }
    // Overloads that return different types give a `Value`.
    let returns = returns
        .into_iter()
        .reduce(|one, other| if one == other { one } else { RustType::Value });
    Declared {
        exists,
        signature: returns.map(|returns| Signature {
            parameters: merge(overloads.clone()),
            overloads,
            returns,
        }),
    }
}

// The parameters that the table gives `function` on Python `version`, by
// typeshed's names where an exception renames one.
fn listed(
    function: &Function,
    version: PythonVersion,
    except: &mut impl FnMut(&Difference) -> bool,
    declared: &[Shape],
) -> Vec<Shape> {
    function
        .parameters
        .iter()
        .filter(|parameter| parameter.since <= version)
        .enumerate()
        .map(|(index, parameter)| {
            let renamed = declared.get(index).filter(|shape| {
                shape.name != parameter.name
                    && except(&Difference::Name {
                        listed: parameter.name,
                        declared: &shape.name,
                    })
            });
            Shape {
                name: renamed
                    .map_or(parameter.name, |shape| &shape.name)
                    .to_owned(),
                kind: parameter.kind,
                required: parameter.required,
            }
        })
        .collect()
}

// The parameters of a function with `overloads`, of which those without the
// parameter `rest` name the values that it takes one by one.
fn uncounted(overloads: &[Vec<Shape>], rest: &str) -> Vec<Shape> {
    let variadic = |overload: &[Shape]| overload.iter().any(|shape| shape.name == rest);
    let mut overloads = overloads.to_vec();
    for overload in &mut overloads {
        if !variadic(overload) {
            overload.retain(|shape| shape.kind != Kind::PositionalOnly);
        }
    }
    merge(overloads)
}

// Report how the table's `function` differs from typeshed's `signature`.
fn compare(
    function: &Function,
    signature: &Signature,
    version: PythonVersion,
    mut except: impl FnMut(&Difference) -> bool,
) -> Vec<String> {
    let mut problems = Vec::new();
    let listed = listed(function, version, &mut except, &signature.parameters);
    let rest = listed.iter().find(|shape| shape.kind == Kind::Rest);
    let counted = rest.is_some_and(|rest| {
        listed == uncounted(&signature.overloads, &rest.name)
            && except(&Difference::Counted { rest: &rest.name })
    });
    if listed != signature.parameters && !counted {
        problems.push(format!(
            "takes [{}] in typeshed but [{}] in the table. Correct `parameters`, and set `since` \
             on a parameter that earlier releases lack",
            join(&signature.parameters),
            join(&listed),
        ));
    }
    let (listed, declared) = (function.returns, signature.returns);
    if listed != declared && !except(&Difference::Returns { listed, declared }) {
        problems.push(format!(
            "returns {declared:?} in typeshed but {listed:?} in the table. Correct `returns`"
        ));
    }
    problems
}

// How typeshed's type `ty` of a constant or a class differs from `item`.
fn misrepresented(model: &SemanticModel, item: &Item, ty: Type) -> Option<String> {
    match item {
        Item::Constant { ty: listed, .. } => {
            let declared = representation(model, ty);
            (*listed != declared).then(|| {
                format!(
                    "is {declared:?} in typeshed but {listed:?} in the table. Correct `ty`, or \
                     list it as a function."
                )
            })
        }
        Item::Annotation if !matches!(ty, Type::ClassLiteral(_)) => {
            Some("is no class in typeshed.".to_owned())
        }
        Item::Annotation | Item::ClassSyntax | Item::Function(_) | Item::Module => None,
    }
}

#[test]
fn only_overloads_without_the_rest_count_its_values() {
    let shape = |name: &str, kind| Shape {
        name: name.to_owned(),
        kind,
        required: kind == Kind::PositionalOnly,
    };
    let one = shape("one", Kind::PositionalOnly);
    let rest = shape("rest", Kind::Rest);
    let variadic = vec![rest.clone()];
    assert_eq!(
        uncounted(&[vec![one.clone()], variadic.clone()], "rest"),
        variadic
    );
    assert_ne!(
        uncounted(&[vec![one.clone()], vec![one, rest]], "rest"),
        variadic
    );
}

#[test]
fn table_matches_typeshed() {
    let mut problems = Vec::new();
    let mut found = HashSet::new();
    let mut used = HashSet::new();
    for release in PYTHON_RELEASES {
        let version: PythonVersion = release.parse().unwrap();
        for (module, items) in MODULES {
            // A module that a release lacks would also hide the modules that
            // another import in the same source binds.
            let reads = items.iter().map(|(name, _)| format!("{module}.{name}\n"));
            let source = format!("import {module}\n{}", reads.collect::<String>());
            testing::with_model_on(version, &[("input.py", &source)], |model, body| {
                for ((name, item), stmt) in items.iter().zip(&body[1..]) {
                    if let Item::Module = item {
                        let full = format!("{module}.{name}");
                        if model.resolve_module(Some(&full), 0).is_some() {
                            found.insert((*module, *name));
                        }
                        continue;
                    }
                    let Some(Expr::Attribute(attr)) = stmt.as_expr_stmt().map(|stmt| &*stmt.value)
                    else {
                        unreachable!("each statement reads a name from its module")
                    };
                    let declared = declared(model, attr);
                    if !declared.exists {
                        continue;
                    }
                    found.insert((*module, *name));
                    let function = match item {
                        Item::Function(function) => function,
                        Item::Constant { .. } | Item::Annotation | Item::ClassSyntax => {
                            let ty = attr.inferred_type(model).unwrap();
                            problems.extend(misrepresented(model, item, ty).map(|difference| {
                                format!("{module}.{name} on Python {release} {difference}")
                            }));
                            continue;
                        }
                        Item::Module => unreachable!("handled above"),
                    };
                    let except = |difference: &Difference| {
                        let known = EXCEPTIONS.iter().position(|(of, function, known, _)| {
                            (of, function, known) == (module, name, difference)
                        });
                        used.extend(known);
                        known.is_some()
                    };
                    let differences = match &declared.signature {
                        Some(signature) => compare(function, signature, version, except),
                        None => vec!["is not a function in typeshed".to_owned()],
                    };
                    problems.extend(differences.into_iter().map(|difference| {
                        format!("{module}.{name} on Python {release} {difference}.")
                    }));
                }
            });
        }
    }
    let names = MODULES
        .iter()
        .flat_map(|(module, items)| items.iter().map(move |(name, item)| (module, name, item)));
    for (module, name, item) in names {
        if !found.contains(&(*module, *name)) {
            problems.push(format!(
                "{module}.{name} is in no supported release's typeshed. Correct the name or \
                 remove it."
            ));
        }
        if let Item::Function(function) = item
            && (function.name != *name
                || !super::function(function.module, name)
                    .is_some_and(|defined| ptr::eq(defined, *function)))
        {
            problems.push(format!(
                "{module}.{name} says that it is {}.{}, which is another function in the \
                 table. Correct the entry, or the function's `module` or `name`.",
                function.module, function.name
            ));
        }
    }
    for (index, (module, name, difference, _)) in EXCEPTIONS.iter().enumerate() {
        if !used.contains(&index) {
            problems.push(format!(
                "{module}.{name} no longer differs by {difference:?}. Remove it from `EXCEPTIONS`."
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "src/library.rs differs from typeshed:\n{}\nIf a difference is intended, add it to \
         `EXCEPTIONS` in src/library/tests.rs with the reason.",
        problems.join("\n")
    );
}
