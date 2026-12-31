//! The members of classes that inherit from `enum.Enum`.

use ruff_python_ast::{
    Decorator, Expr, ExprName, Number, Stmt, StmtClassDef, UnaryOp,
    name::UnqualifiedName,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::{
    SemanticModel,
    types::{Type, list_members},
};

use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Member, MemberKind, Role},
        dunder::Dunder,
    },
    syntax::{self, Unsupported},
};

const MODULE: &[&str] = &["enum"];

/// The attributes that `Enum` gives each member.
pub(crate) const ATTRIBUTES: [&str; 2] = ["name", "value"];

// The methods that `Enum` defines and a class can replace.
const METHODS: [Dunder; 3] = [Dunder::Repr, Dunder::Str, Dunder::Format];

/// A class that inherits from `enum.Enum`.
pub(crate) struct Enumeration<'a, 'db> {
    /// The members and the aliases, in the order the body binds them.
    pub(crate) variants: Vec<Variant<'a, 'db>>,
    /// The names from `enum` that the class statement reads.
    pub(crate) names: Vec<&'a Expr>,
    /// The code that this does not describe, which the gate reports.
    pub(crate) problems: Vec<(TextRange, Unsupported)>,
    // The methods of `Enum` that the class does not replace.
    generated: Vec<Dunder>,
}

/// A member of an enumeration, or another name of one.
pub(crate) struct Variant<'a, 'db> {
    pub(crate) name: &'a str,
    pub(crate) target: &'a ExprName,
    pub(crate) value: Given<'a>,
    /// The earlier member that the name means, if it is an alias.
    pub(crate) alias: Option<usize>,
    /// The type that ty gives the member.
    pub(crate) ty: Option<Type<'db>>,
}

/// Where the value of a member comes from.
#[derive(Clone, Copy)]
pub(crate) enum Given<'a> {
    Expr(&'a Expr),
    /// A call of `auto`, which gives this value.
    Auto(usize),
}

impl<'a, 'db> Enumeration<'a, 'db> {
    /// Read the members of `class`, whose body binds `members`. `None` unless
    /// `enum.Enum` is its only base.
    pub(super) fn read(
        model: &SemanticModel<'db>,
        class: &'a StmtClassDef,
        members: &[Member<'a>],
    ) -> Option<Self> {
        let [base] = class.bases() else {
            return None;
        };
        if !provides(model, base, "Enum") {
            return None;
        }
        let binds = |name: Dunder| members.iter().any(|member| member.dunder == Some(name));
        let mut found = Self {
            variants: Vec::new(),
            names: vec![base],
            problems: Vec::new(),
            generated: METHODS.into_iter().filter(|&name| !binds(name)).collect(),
        };
        for stmt in &class.body {
            found.read_statement(model, stmt);
        }
        found.resolve(model, class);
        found.check_members(members);
        let mut reads = Reads {
            variants: &found.variants,
            found: Vec::new(),
        };
        reads.visit_body(&class.body);
        for name in reads.found {
            let construct = format!("reading the enum member `{}` in the class body", name.id);
            found.reject(name, construct, false);
        }
        if let Some(decorator) = class
            .decorator_list
            .iter()
            .find(|item| is_unique(model, item))
        {
            found.names.push(&decorator.expression);
            if found.variants.iter().any(|variant| variant.alias.is_some()) {
                found.reject(decorator, "`unique` on an enum with an alias", false);
            }
        }
        Some(found)
    }

    /// The members, without their aliases.
    pub(crate) fn members(&self) -> impl Iterator<Item = &Variant<'a, 'db>> {
        self.variants
            .iter()
            .filter(|variant| variant.alias.is_none())
    }

    /// The types that ty gives the members.
    pub(crate) fn types(&self) -> Vec<Type<'db>> {
        self.members().filter_map(|member| member.ty).collect()
    }

    /// Report whether the class has the method `name` of `Enum`.
    pub(super) fn generates(&self, name: &str) -> bool {
        let mut generated = self.generated.iter();
        generated.any(|&generated| name == <&str>::from(generated))
    }

    /// Report whether `name` is a member or an alias.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.variants.iter().any(|variant| variant.name == name)
    }

    /// Report whether `target` is bound to a call of `auto`.
    pub(crate) fn numbers(&self, target: &ExprName) -> bool {
        self.variants.iter().any(|variant| {
            variant.target.range() == target.range() && matches!(variant.value, Given::Auto(_))
        })
    }

    fn reject(&mut self, node: impl Ranged, construct: impl Into<String>, planned: bool) {
        self.problems
            .push((node.range(), Unsupported::new(construct, planned)));
    }

    // Read a statement of the class body, which can bind a member.
    fn read_statement(&mut self, model: &SemanticModel, stmt: &'a Stmt) {
        let (target, value) = match stmt {
            Stmt::Assign(assign) if let [Expr::Name(target)] = assign.targets.as_slice() => {
                (target, assign.value.as_ref())
            }
            Stmt::FunctionDef(_) | Stmt::Pass(_) => return,
            Stmt::Expr(expr) if expr.value.is_string_literal_expr() => return,
            _ => {
                let construct =
                    "statement in the body of an enum other than a method or `NAME = value`";
                self.reject(stmt, construct, true);
                return;
            }
        };
        let name = target.id.as_str();
        if name.starts_with('_') || name == "mro" || ATTRIBUTES.contains(&name) {
            let construct = format!("binding `{name}` in the body of an enum");
            self.reject(target, construct, true);
            return;
        }
        let value = match value {
            Expr::Call(call) if provides(model, &call.func, "auto") => {
                self.names.push(&call.func);
                let automatic = |variant: &Variant| matches!(variant.value, Given::Auto(_));
                if !call.arguments.is_empty() || !self.variants.iter().all(automatic) {
                    let construct = "`auto` after an enum member with another value";
                    self.reject(call, construct, true);
                }
                Given::Auto(self.variants.len() + 1)
            }
            value => Given::Expr(value),
        };
        self.variants.push(Variant {
            name,
            target,
            value,
            alias: None,
            ty: None,
        });
    }

    // Find the members that are aliases. Python makes a member with the value
    // of an earlier one an alias of it. ty compares fewer values, and decides
    // tests of members by that.
    fn resolve(&mut self, model: &SemanticModel<'db>, class: &StmtClassDef) {
        let types = class.inferred_type(model).map(|class| {
            list_members::all_members(model.db(), &model.program_environment(), class)
        });
        let mut values = Vec::new();
        for index in 0..self.variants.len() {
            let Variant {
                name,
                target,
                value,
                ..
            } = self.variants[index];
            let constant = match value {
                Given::Auto(value) => Some(value.to_string()),
                Given::Expr(value) => constant(model, value),
            };
            if constant.is_none() {
                self.reject(
                    match value {
                        Given::Expr(value) => value.range(),
                        Given::Auto(_) => target.range(),
                    },
                    "enum member whose value ty cannot determine",
                    true,
                );
            }
            let alias = constant.as_ref().and_then(|value| {
                values
                    .iter()
                    .position(|other| other == &Some(value.clone()))
            });
            values.push(constant);
            let ty = types.iter().flatten().find(|member| member.name == name);
            let ty = ty.map(|member| member.ty);
            let first = &self.variants[alias.unwrap_or(index)];
            let agrees = ty.and_then(|ty| member_name(model, ty)) == Some(first.target.start());
            if !agrees {
                let construct = match alias {
                    Some(_) => format!(
                        "enum member `{name}` that ty does not take for an alias of `{}`",
                        first.name
                    ),
                    None => format!("enum member `{name}` that ty takes for another"),
                };
                self.reject(target, construct, false);
            }
            let variant = &mut self.variants[index];
            (variant.alias, variant.ty) = (alias, ty);
        }
        if self.variants.is_empty() {
            self.reject(&class.name, "enum without members", true);
        }
    }

    // Reject the names in the body that change how `Enum` makes or describes
    // a member.
    fn check_members(&mut self, members: &[Member]) {
        for member in members {
            let MemberKind::Function(_, role) = member.kind else {
                continue;
            };
            let name = member.name.as_str();
            // Every other name with underscores around it configures the class.
            let configures =
                name.starts_with('_') && name.ends_with('_') && !syntax::special_name(name)
                    || matches!(
                        member.dunder,
                        Some(
                            Dunder::Init
                                | Dunder::PostInit
                                | Dunder::Del
                                | Dunder::SetName
                                | Dunder::InitSubclass
                        )
                    );
            let construct = if configures || ATTRIBUTES.contains(&name) {
                format!("method `{name}` of an enum")
            } else if role == Role::Decorated {
                // The decorator can return a value, which makes a member.
                format!("decorator on the method `{name}` of an enum")
            } else {
                continue;
            };
            self.reject(member.range, construct, true);
        }
    }
}

/// Report whether `decorator` is `enum.unique`.
pub(crate) fn is_unique(model: &SemanticModel, decorator: &Decorator) -> bool {
    analysis::standard_function(model, &decorator.expression, MODULE, &["unique"])
}

/// Where the names of the members of `class` stand, if ty takes it for an
/// enumeration of any kind.
pub(crate) fn member_names(model: &SemanticModel, class: &StmtClassDef) -> Vec<TextSize> {
    if class.bases().is_empty() {
        return Vec::new();
    }
    let Some(ty) = class.inferred_type(model) else {
        return Vec::new();
    };
    let members = list_members::all_members(model.db(), &model.program_environment(), ty);
    let bound: Vec<_> = class
        .body
        .iter()
        .flat_map(|stmt| match stmt {
            Stmt::Assign(assign) => assign.targets.iter().map(Ranged::start).collect(),
            Stmt::AnnAssign(assign) => vec![assign.target.start()],
            _ => Vec::new(),
        })
        .collect();
    // A class attribute can hold a member of another enumeration.
    members
        .into_iter()
        .filter_map(|member| member_name(model, member.ty))
        .filter(|name| bound.contains(name))
        .collect()
}

// Where the name of the member that `ty` is the type of stands in this module.
fn member_name(model: &SemanticModel, ty: Type) -> Option<TextSize> {
    let Type::LiteralValue(literal) = ty else {
        return None;
    };
    let definition = literal
        .is_enum()
        .then(|| ty.definition(model.db(), &model.program_environment()))??;
    let name = definition.focus_range(model.db())?;
    (name.file() == model.file()).then(|| name.range().start())
}

// Report whether `expr` names the class `name` of the module `enum`.
fn provides(model: &SemanticModel, expr: &Expr, name: &str) -> bool {
    UnqualifiedName::from_expr(expr).is_some()
        && matches!(expr.inferred_type(model), Some(ty @ Type::ClassLiteral(_))
            if analysis::standard_definition(model, ty, MODULE, &[name]))
}

// A text for the value of `expr`, which is the same for two values exactly when
// they are equal in Python. `None` when ty does not know the value.
fn constant(model: &SemanticModel, expr: &Expr) -> Option<String> {
    match expr {
        Expr::Tuple(tuple) => {
            let items = tuple.iter().map(|item| constant(model, item));
            let items: Vec<_> = items.collect::<Option<_>>()?;
            Some(format!("({})", items.join(", ")))
        }
        Expr::NumberLiteral(number) if let Number::Float(value) = number.value => {
            Some(float(value))
        }
        Expr::UnaryOp(unary)
            if unary.op == UnaryOp::USub
                && let Expr::NumberLiteral(number) = unary.operand.as_ref()
                && let Number::Float(value) = number.value =>
        {
            Some(float(-value))
        }
        _ => {
            let ty = expr.inferred_type(model)?;
            let text = ty
                .display(model.db(), &model.program_environment())
                .to_string();
            if ty.is_none(model.db()) {
                return Some(text);
            }
            let Type::LiteralValue(literal) = ty else {
                return None;
            };
            let value = text.strip_prefix("Literal[")?.strip_suffix(']')?;
            (!literal.is_enum()).then(|| match value {
                "True" => "1".to_owned(),
                "False" => "0".to_owned(),
                value => value.to_owned(),
            })
        }
    }
}

// The digits of a float, which are those of the `int` with the same value.
fn float(value: f64) -> String {
    // Adding zero makes a negative zero positive. Without a precision, the
    // digits of a large value are only the shortest that identify it.
    let value = value + 0.0;
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

// The names of members that the class body itself reads. There they mean the
// values, and in a method they do not exist.
struct Reads<'v, 'a, 'db> {
    variants: &'v [Variant<'a, 'db>],
    found: Vec<&'a ExprName>,
}

impl<'a> Visitor<'a> for Reads<'_, 'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let Stmt::FunctionDef(def) = stmt else {
            visitor::walk_stmt(self, stmt);
            return;
        };
        for decorator in &def.decorator_list {
            self.visit_decorator(decorator);
        }
        self.visit_parameters(&def.parameters);
        if let Some(annotation) = def.returns.as_deref() {
            self.visit_annotation(annotation);
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr
            && name.ctx.is_load()
            && self.variants.iter().any(|variant| variant.name == name.id)
        {
            self.found.push(name);
        }
        visitor::walk_expr(self, expr);
    }
}
