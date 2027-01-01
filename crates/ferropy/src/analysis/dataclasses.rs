//! The fields and options of classes that `dataclasses.dataclass` decorates.

use std::collections::HashMap;

use ruff_python_ast::{
    Arguments, Decorator, Expr, ExprCall, ExprName, ExprRef, Stmt, StmtAnnAssign, StmtClassDef,
};
use ruff_python_stdlib::keyword;
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{
    TypeQualifiers,
    types::{SpecialFormType, Type},
};

use crate::analysis::Model;
use crate::hir::dunder::Dunder;
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        classes::{Member, MemberKind, mangle},
    },
    library,
    syntax::Unsupported,
};

const MODULE: &[&str] = &["dataclasses"];

/// What `@dataclass` does to a class.
pub(crate) struct Dataclass<'a> {
    /// The fields that the body declares, in order. [`Classes::fields`] adds
    /// those of the base classes.
    ///
    /// [`Classes::fields`]: super::classes::Classes::fields
    pub(crate) own: Vec<Field<'a>>,
    /// The annotation `KW_ONLY`, after which each field is keyword-only.
    pub(crate) marker: Option<TextRange>,
    /// The first `InitVar`, `ClassVar`, `KW_ONLY` or call of `field`.
    pub(crate) special: Option<TextRange>,
    /// The names from `dataclasses` and `typing` that the class statement reads.
    pub(crate) names: Vec<&'a Expr>,
    /// The code that this does not describe, which the gate reports.
    pub(crate) problems: Vec<(TextRange, Unsupported)>,
    /// Whether the decorator keeps code from changing the objects.
    pub(crate) frozen: bool,
    /// Whether the decorator makes a class that holds each field in a slot.
    pub(crate) slots: bool,
    /// Whether the decorator has `init=False`.
    pub(crate) no_init: bool,
    // The methods that the decorator adds to the class.
    pub(crate) generated: Vec<Dunder>,
}

/// A field of a dataclass.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an argument of `field` and independent of the others"
)]
pub(crate) struct Field<'a> {
    pub(crate) name: String,
    /// The class whose body declares the field.
    pub(crate) owner: usize,
    pub(crate) target: &'a ExprName,
    pub(crate) annotation: &'a Expr,
    pub(crate) default: Default<'a>,
    pub(crate) keyword_only: bool,
    /// Whether `__init__` takes the field as a parameter.
    pub(crate) init: bool,
    /// Whether only `__init__` and `__post_init__` see the field, whose annotation
    /// is an `InitVar`.
    pub(crate) init_only: bool,
    /// Whether `__repr__` shows the field.
    pub(crate) repr: bool,
    /// Whether comparisons read the field.
    pub(crate) compare: bool,
    /// Whether `__hash__` reads the field.
    pub(crate) hash: bool,
    /// The function that the class statement calls to describe the field.
    pub(crate) call: Option<&'a ExprCall>,
}

/// What a field holds when a call gives it no value.
#[derive(Clone, Copy)]
pub(crate) enum Default<'a> {
    /// The call must give a value.
    Required,
    /// The value, which the class statement evaluates once.
    Value(&'a Expr),
    /// The result of calling this function, which the class statement
    /// evaluates once.
    Factory(&'a Expr),
}

// The options that this describes, with their defaults.
const OPTIONS: [(&str, bool); 8] = [
    ("init", true),
    ("repr", true),
    ("eq", true),
    ("order", false),
    ("unsafe_hash", false),
    ("frozen", false),
    ("slots", false),
    ("kw_only", false),
];

// The value of each option.
struct Options(HashMap<&'static str, bool>);

impl Options {
    fn on(&self, name: &str) -> bool {
        self.0[name]
    }
}

impl<'a> Dataclass<'a> {
    /// Read what `@dataclass` does to `class`, which is at `index` and whose
    /// body binds `members`, and correct the members that `field()` calls give a
    /// value. `None` when nothing decorates the class with it.
    pub(super) fn read(
        model: &Model,
        index: usize,
        class: &'a StmtClassDef,
        members: &mut [Member<'a>],
    ) -> Option<Self> {
        let decorator = class
            .decorator_list
            .iter()
            .find(|decorator| is_dataclass(model, decorator))?;
        let mut found = Self {
            own: Vec::new(),
            marker: None,
            special: None,
            names: vec![dataclass_function(decorator)],
            problems: Vec::new(),
            frozen: false,
            slots: false,
            no_init: false,
            generated: Vec::new(),
        };
        let mut options = Options(HashMap::from(OPTIONS));
        if let Expr::Call(call) = &decorator.expression {
            found.read_options(&mut options, &call.arguments);
        }
        found.frozen = options.on("frozen");
        found.slots = options.on("slots");
        found.no_init = !options.on("init");
        found.generate(&options, decorator, members);
        let keyword_only = options.on("kw_only");
        found.collect(model, index, class, keyword_only);
        for field in &found.own {
            let mut bound = members
                .iter_mut()
                .filter(|member| member.name == field.name);
            if let Some(member) = bound.next() {
                member.kind = match field.default {
                    Default::Value(value) => MemberKind::Value(value),
                    Default::Required | Default::Factory(_) => MemberKind::Declaration,
                };
            }
            if let Some(again) = bound.next() {
                let construct = format!("binding the dataclass field `{}` twice", field.name);
                found
                    .problems
                    .push((again.range, Unsupported::new(construct, false)));
            }
        }
        Some(found)
    }

    /// Report whether the decorator adds the method `name` to the class.
    pub(super) fn generates(&self, name: &str) -> bool {
        let mut generated = self.generated.iter();
        self.problems.is_empty() && generated.any(|&generated| name == <&str>::from(generated))
    }

    // Find the methods that `options` add to the class, whose body binds
    // `members`.
    fn generate(&mut self, options: &Options, decorator: &Decorator, members: &[Member]) {
        let binds = |name: Dunder| members.iter().any(|member| member.dunder == Some(name));
        let kept = [
            (Dunder::Init, options.on("init")),
            (Dunder::Repr, options.on("repr")),
            (Dunder::Eq, options.on("eq")),
        ];
        let kept = kept.into_iter().filter(|&(name, on)| on && !binds(name));
        self.generated.extend(kept.map(|(name, _)| name));
        // ty reports `order` without `eq` or in a class that defines one of these.
        if options.on("order") {
            let ordering = [Dunder::Lt, Dunder::Le, Dunder::Gt, Dunder::Ge];
            self.generated.extend(ordering);
        }
        if options.on("unsafe_hash") && binds(Dunder::Hash) {
            let construct = "`dataclass` with `unsafe_hash` in a class with a `__hash__`";
            self.reject(decorator, construct, false);
        }
        if (options.on("unsafe_hash") || options.on("eq") && options.on("frozen"))
            && !binds(Dunder::Hash)
        {
            self.generated.push(Dunder::Hash);
        }
    }

    fn reject(&mut self, node: impl Ranged, construct: impl Into<String>, planned: bool) {
        self.problems
            .push((node.range(), Unsupported::new(construct, planned)));
    }

    // Read the `arguments` of the decorator.
    fn read_options(&mut self, options: &mut Options, arguments: &Arguments) {
        for arg in &arguments.args {
            self.reject(arg, "positional argument of `dataclass`", false);
        }
        for keyword in &arguments.keywords {
            let Some((name, value)) = keyword.arg.as_deref().zip(literal(&keyword.value)) else {
                self.reject(
                    keyword,
                    "`dataclass` with an option other than a literal `True` or `False`",
                    false,
                );
                continue;
            };
            if let Some(option) = options.0.get_mut(name) {
                *option = value;
                continue;
            }
            match (name, value) {
                ("match_args", true) | ("weakref_slot", false) => {}
                _ => {
                    let value = if value { "True" } else { "False" };
                    self.reject(keyword, format!("`dataclass` with `{name}={value}`"), true);
                }
            }
        }
    }

    // Check an annotation with a `ClassVar`, which makes no field.
    fn class_variable(&mut self, model: &Model, assign: &'a StmtAnnAssign) {
        let annotation = assign.annotation.as_ref();
        if !names_class_var(model, annotation) {
            let construct = "`ClassVar` in a dataclass, other than around the \
                             whole annotation,";
            self.reject(annotation, construct, false);
        }
        if let Some(Expr::Call(call)) = assign.value.as_deref()
            && is_field(model, &call.func)
        {
            self.reject(call, "`field` for a `ClassVar`", true);
        }
        self.names.push(match annotation {
            Expr::Subscript(subscript) => &subscript.value,
            annotation => annotation,
        });
    }

    // Collect the fields that the body of `class` annotates.
    fn collect(
        &mut self,
        model: &Model,
        index: usize,
        class: &'a StmtClassDef,
        mut keyword_only: bool,
    ) {
        for stmt in &class.body {
            let Stmt::AnnAssign(assign) = stmt else {
                continue;
            };
            let Expr::Name(target) = assign.target.as_ref() else {
                continue;
            };
            if analysis::unreachable(model, stmt.range()) {
                continue;
            }
            // Python does not record the annotation of a name in parentheses.
            if !assign.simple {
                let construct = "annotating a name in parentheses in a dataclass";
                self.reject(target, construct, false);
                continue;
            }
            let annotation = assign.annotation.as_ref();
            let qualifiers = model.type_qualifiers(ExprRef::Name(target));
            let init_only = qualifiers.contains(TypeQualifiers::INIT_VAR);
            let annotation = match annotation {
                Expr::Subscript(subscript)
                    if init_only && names_init_var(model, &subscript.value) =>
                {
                    self.names.push(&subscript.value);
                    &subscript.slice
                }
                _ if init_only => {
                    let construct = "`InitVar` other than around a whole annotation";
                    self.reject(annotation, construct, false);
                    continue;
                }
                annotation => annotation,
            };
            let marker = annotation
                .inferred_type(model)
                .is_some_and(|ty| analysis::standard_definition(model, ty, MODULE, &["KW_ONLY"]));
            if init_only || marker || qualifiers.contains(TypeQualifiers::CLASS_VAR) {
                self.special.get_or_insert(assign.annotation.range());
            }
            // Python looks for neither inside an `InitVar`.
            if init_only && (marker || qualifiers.contains(TypeQualifiers::CLASS_VAR)) {
                let construct = "`InitVar` around `ClassVar` or `KW_ONLY`";
                self.reject(annotation, construct, false);
                continue;
            }
            if qualifiers.contains(TypeQualifiers::CLASS_VAR) {
                self.class_variable(model, assign);
                continue;
            }
            if marker {
                if self.marker.is_some() {
                    self.reject(annotation, "`KW_ONLY` twice in a dataclass", false);
                } else if assign.value.is_some() || !names_from(model, annotation, "dataclasses") {
                    let construct = "`KW_ONLY` other than as the annotation of a name \
                                     without a value";
                    self.reject(annotation, construct, false);
                }
                self.marker = Some(annotation.range());
                self.names.push(annotation);
                keyword_only = true;
                continue;
            }
            let name = mangle(&class.name, &target.id);
            self.check_name(target, &name);
            let mut field = Field {
                name,
                owner: index,
                target,
                annotation,
                default: Default::Required,
                keyword_only,
                init: true,
                init_only,
                repr: true,
                compare: true,
                hash: true,
                call: None,
            };
            if unsubscripted_final(model, annotation) {
                self.reject(
                    annotation,
                    "`Final` without a type on a dataclass field",
                    false,
                );
            }
            match assign.value.as_deref() {
                Some(Expr::Call(call)) if is_field(model, &call.func) => {
                    field.call = Some(call);
                    self.special.get_or_insert(call.range());
                    self.names.push(&call.func);
                    self.specify(&mut field, &call.arguments);
                }
                Some(value) => field.default = Default::Value(value),
                None => {}
            }
            self.own.push(field);
        }
    }

    // Check the name of the field that `target` declares, which is `name` after
    // private name mangling.
    fn check_name(&mut self, target: &'a ExprName, name: &str) {
        if name != target.id.as_str() {
            self.reject(target, "dataclass field with a private name", false);
        } else if reserved(name) {
            let construct = format!("dataclass field named `{name}`, which Python uses itself,");
            self.reject(target, construct, false);
        }
    }

    // Read the `arguments` of the call of `field` that describes `field`.
    fn specify(&mut self, field: &mut Field<'a>, arguments: &'a Arguments) {
        for arg in &arguments.args {
            self.reject(arg, "positional argument of `field`", false);
        }
        let mut hash = None;
        for keyword in &arguments.keywords {
            let name = keyword.arg.as_deref().unwrap_or("**");
            match (name, literal(&keyword.value)) {
                ("default" | "default_factory", _)
                    if !matches!(field.default, Default::Required) =>
                {
                    let construct = "`field` with both `default` and `default_factory`";
                    self.reject(keyword, construct, false);
                }
                ("default", _) => field.default = Default::Value(&keyword.value),
                ("default_factory", _) => field.default = Default::Factory(&keyword.value),
                ("kw_only", Some(value)) => field.keyword_only = value,
                ("init", Some(value)) => field.init = value,
                ("repr", Some(value)) => field.repr = value,
                ("compare", Some(value)) => field.compare = value,
                ("hash", Some(value)) => hash = Some(value),
                ("hash", None) if keyword.value.is_none_literal_expr() => {}
                _ => self.reject(keyword, format!("`field` with `{name}`"), true),
            }
        }
        field.hash = hash.unwrap_or(field.compare);
        if field.init_only && (!field.init || matches!(field.default, Default::Factory(_))) {
            let construct = "`InitVar` with `init=False` or a `default_factory`";
            self.reject(field.target, construct, false);
        }
    }
}

// Report whether a field called `name` can hide a name that Python uses. A
// class has `mro` and special attributes without defining them, and `dataclass`
// takes them for the field's default. Python reads a name in other Unicode
// characters as its plain form, which can be a keyword. The others are variables of the
// `__init__` that Python 3.11 generates.
fn reserved(name: &str) -> bool {
    name.starts_with("__")
        || name.starts_with("_dflt_")
        || keyword::is_keyword(name)
        || matches!(name, "mro" | "_is_protocol" | "_HAS_DEFAULT_FACTORY")
}

/// Report whether `decorator` is `dataclass` or a call of it with options.
pub(crate) fn is_dataclass(model: &Model, decorator: &Decorator) -> bool {
    let function = dataclass_function(decorator);
    analysis::standard_function(model, function, MODULE, &["dataclass"])
}

fn dataclass_function(decorator: &Decorator) -> &Expr {
    match &decorator.expression {
        Expr::Call(call) => &call.func,
        function => function,
    }
}

/// Report whether `expr` names the function `dataclasses.field`.
pub(crate) fn is_field(model: &Model, expr: &Expr) -> bool {
    analysis::standard_function(model, expr, MODULE, &["field"])
}

/// The name of the built-in container class that `factory` names, whose call
/// without arguments makes an empty one.
pub(crate) fn container(model: &Model, factory: &Expr) -> Option<&'static str> {
    let class = match factory {
        Expr::Subscript(subscript) => &subscript.value,
        factory => factory,
    };
    ["list", "dict", "set"]
        .into_iter()
        .find(|name| analysis::builtin(model, class, name))
}

fn literal(value: &Expr) -> Option<bool> {
    Some(value.as_boolean_literal_expr()?.value)
}

// Report whether the decorator finds `ClassVar` in `annotation`, which ty says
// declares a class variable. It looks at the outermost name only.
fn names_class_var(model: &Model, annotation: &Expr) -> bool {
    let name = match annotation {
        Expr::Subscript(subscript) => &subscript.value,
        annotation => annotation,
    };
    qualifier(model, name, "typing.ClassVar") && names_from(model, name, "typing")
}

// Report whether the decorator finds `InitVar` in `name`.
fn names_init_var(model: &Model, name: &Expr) -> bool {
    let named = name
        .inferred_type(model)
        .is_some_and(|ty| analysis::standard_definition(model, ty, MODULE, &["InitVar"]));
    named && names_from(model, name, "dataclasses")
}

fn unsubscripted_final(model: &Model, annotation: &Expr) -> bool {
    qualifier(model, annotation, "typing.Final")
}

fn qualifier(model: &Model, expr: &Expr, name: &str) -> bool {
    matches!(
        expr.inferred_type(model),
        Some(Type::SpecialForm(form @ SpecialFormType::TypeQualifier(_))) if form.to_string() == name
    )
}

// Report whether `annotation` is a name, or an attribute of `module`. The
// decorator looks for no other form when it reads the annotation as a string.
fn names_from(model: &Model, annotation: &Expr, module: &str) -> bool {
    match annotation {
        Expr::Name(_) => true,
        Expr::Attribute(attr) => {
            attr.value.is_name_expr()
                && matches!(
                    attr.value.inferred_type(model),
                    Some(Type::ModuleLiteral(literal))
                        if library::standard_module(model.db(), literal.module(model.db()))
                            .is_some_and(|name| name == module)
                )
        }
        _ => false,
    }
}
