//! Find where code can use a value whose type is `Any`.
//!
//! Such a value has a class only when the program runs. Code can store it in a
//! variable, test it and pass it to what takes any object. Elsewhere it needs a
//! declared type, which the emitter checks the value against.

use std::collections::HashMap;

use ruff_python_ast::{
    Arguments, CmpOp, Expr, ExprCall, ExprCompare, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{
    definition::{Definition, DefinitionKind},
    semantic_index,
};
use ty_python_semantic::{
    Db,
    types::{DynamicType, IntersectionType, KnownClass, Type, UnionType},
};

use crate::analysis::Model;
use crate::{
    analysis::{
        self,
        aliases::{self, InferredType},
        classes::{Classes, Lookup, Role},
        dataclasses::Field,
        decorators,
    },
    program::{Module, Program},
    rust_type::{self, RustType},
};

/// Report whether `ty` is `Any`, or a union of it with types that ty knows.
pub(crate) fn is_any<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let mut any = false;
    rust_type::elements(db, ty).into_iter().all(|part| {
        let found = matches!(part, Type::Dynamic(DynamicType::Any));
        any |= found;
        found || !rust_type::contains_dynamic(db, part)
    }) && any
}

/// Replace each part of `ty` that a test proved of a value of type `Any` by
/// what the test proved alone, such as `Any & int` by `int`.
pub(crate) fn proven<'db>(model: &Model<'db>, ty: Type<'db>) -> Type<'db> {
    let db = model.db();
    let known = |part: Type<'db>| match part {
        Type::Intersection(intersection) => tested(db, intersection),
        _ => None,
    };
    match ty {
        Type::Union(union) => {
            let parts = union.elements(db);
            if parts.iter().all(|&part| known(part).is_none()) {
                return ty;
            }
            let parts = parts.iter().map(|&part| known(part).unwrap_or(part));
            UnionType::from_elements(db, &model.program_environment(), parts)
        }
        _ => known(ty).unwrap_or(ty),
    }
}

// What `intersection` proves of a value of type `Any`, or `None` for other
// values and for several proven types.
fn tested<'db>(db: &'db dyn Db, intersection: IntersectionType<'db>) -> Option<Type<'db>> {
    let any = Type::Dynamic(DynamicType::Any);
    let mut parts = intersection.iter_positive(db);
    if !parts.any(|part| part == any) {
        return None;
    }
    let mut known = intersection.iter_positive(db).filter(|&part| part != any);
    match (known.next(), known.next()) {
        (None, _) => Some(any),
        (Some(part), None) => Some(aliases::expand(db, part)),
        _ => None,
    }
}

/// The type that a value of type `Any` must have where code uses it, or `None`
/// where it can have any.
pub(crate) type Uses<'db> = HashMap<TextRange, Option<Type<'db>>>;

/// Find the expressions of the module at `index` whose type can be `Any`.
pub(crate) fn uses<'a, 'db>(
    program: &'a Program<'db>,
    classes: &'a Classes<'a, 'db>,
    index: usize,
) -> Uses<'db> {
    let module = &program.modules[index];
    let mut finder = Finder {
        program,
        classes,
        module,
        index,
        class: None,
        class_body: false,
        returns: None,
        found: HashMap::new(),
    };
    finder.visit_body(module.parsed.suite());
    finder.found
}

struct Finder<'a, 'db> {
    program: &'a Program<'db>,
    classes: &'a Classes<'a, 'db>,
    module: &'a Module<'db>,
    index: usize,
    class: Option<usize>,
    class_body: bool,
    // The type that the function around the code returns.
    returns: Option<Type<'db>>,
    found: Uses<'db>,
}

impl<'a, 'db> Finder<'a, 'db> {
    fn is_any(&self, expr: &Expr) -> bool {
        let model = &self.module.model;
        let ty = expr.inferred_type(model);
        ty.is_some_and(|ty| is_any(model.db(), ty))
    }

    // Allow `value` where code takes a value of any type.
    fn allow(&mut self, value: &Expr) {
        let source = matches!(
            value,
            Expr::Name(_)
                | Expr::Call(_)
                | Expr::Subscript(_)
                | Expr::Attribute(_)
                | Expr::Named(_)
        );
        if source && self.is_any(value) {
            self.found.insert(value.range(), None);
        }
    }

    // Allow `value` where code takes a value of the type `target`, if a check
    // of its class proves the type.
    fn check(&mut self, value: &Expr, target: Option<Type<'db>>) {
        let model = &self.module.model;
        let db = model.db();
        let Some(target) = target else {
            return;
        };
        let object = KnownClass::Object.to_instance(db, &model.program_environment());
        if is_any(db, target) || target == object {
            self.allow(value);
        } else if self.is_any(value) && self.checkable(target) {
            self.allow(value);
            if let Some(found) = self.found.get_mut(&value.range()) {
                *found = Some(target);
            }
        }
    }

    // Report whether the class of a value proves that it has the type `ty`.
    // The items of a container are checked where code reads them. The runtime
    // checks no literal, and no length of a tuple.
    fn checkable(&self, ty: Type<'db>) -> bool {
        let model = &self.module.model;
        let (db, environment) = (model.db(), model.program_environment());
        rust_type::elements(db, ty).into_iter().all(|part| {
            if part.is_none(db) {
                return true;
            }
            if !matches!(part, Type::NominalInstance(_)) {
                return false;
            }
            let scope = self.program.classes.scope(self.class);
            match rust_type::to_rust_type(db, &environment, scope, part) {
                Ok(RustType::Tuple) => part
                    .known_specialization(db, &environment, KnownClass::Tuple)
                    .and_then(|tuple| tuple.types(db).first().copied())
                    .is_some_and(|item| part == Type::homogeneous_tuple(db, &environment, item)),
                Ok(
                    RustType::Bool
                    | RustType::Int
                    | RustType::F64
                    | RustType::Complex
                    | RustType::String
                    | RustType::Bytes
                    | RustType::List
                    | RustType::Dict
                    | RustType::Set
                    | RustType::FrozenSet
                    | RustType::Object(_)
                    | RustType::Exception,
                ) => true,
                _ => false,
            }
        })
    }

    // Allow the annotations of the parameters and the result of `def`.
    fn signature(&mut self, def: &StmtFunctionDef) {
        let parameters = def.parameters.iter_non_variadic_params();
        let parameters = parameters.filter_map(|parameter| parameter.annotation());
        for annotation in parameters.chain(def.returns.as_deref()) {
            self.annotation(annotation);
        }
    }

    fn annotation(&mut self, annotation: &Expr) {
        if self.is_any(annotation) {
            self.found.insert(annotation.range(), None);
        }
    }

    // The function of the program that a call of `callee` runs, with its module
    // and the number of parameters that the call does not pass.
    fn callee(&self, callee: &Expr) -> Option<(usize, &'a StmtFunctionDef, usize)> {
        let model = &self.module.model;
        let db = model.db();
        let ty = callee.inferred_type(model)?;
        let method = |class: usize, name: &str| {
            let Lookup::Function {
                owner,
                def: Some(def),
                role,
            } = self.classes.lookup(class, name)
            else {
                return None;
            };
            let bound = match role {
                Role::Method | Role::Class => 1,
                Role::Static => 0,
                _ => return None,
            };
            Some((self.classes.entries[owner].module, def, bound))
        };
        let class = self.classes.exact(model, ty, self.class);
        if let Some((class, false)) = class {
            return method(class, "__call__");
        }
        if let Expr::Attribute(attr) = callee
            && let Some((class, on_class)) = attr
                .value
                .inferred_type(model)
                .and_then(|ty| self.classes.exact(model, ty, self.class))
        {
            let name = self.classes.mangled(self.class, &attr.attr);
            let (module, def, bound) = method(class, &name)?;
            // A method that the class gives takes the object as an argument.
            let bound = if on_class && matches!(ty, Type::FunctionLiteral(_)) {
                0
            } else {
                bound
            };
            return Some((module, def, bound));
        }
        if let Some((class, true)) = class {
            return method(class, "__init__");
        }
        if !matches!(ty, Type::FunctionLiteral(_)) {
            return None;
        }
        let definition = ty.definition(db, &model.program_environment())?;
        let definition = definition.definition()?;
        let index = self.program.module_index(definition.file(db))?;
        let parsed = &self.program.modules[index].parsed;
        let DefinitionKind::Function(def) = definition.kind(db) else {
            return None;
        };
        let def = def.node(parsed);
        let calls_def = !decorators::decorated(self.program, index, def)
            && !decorators::overload(&self.program.modules[index].model, def);
        calls_def.then_some((index, def, 0))
    }

    // The class that a call of `callee` makes an object of, if the `__init__`
    // is one that `dataclass` adds.
    fn dataclass(&self, callee: &Expr) -> Option<usize> {
        let model = &self.module.model;
        let ty = callee.inferred_type(model)?;
        let (class, true) = self.classes.exact(model, ty, self.class)? else {
            return None;
        };
        match self.classes.lookup(class, "__init__") {
            Lookup::Function {
                owner, def: None, ..
            } => Some(owner),
            _ => None,
        }
    }

    // Check the arguments of a call that makes an object of the dataclass
    // `owner` against its fields.
    fn fields(&mut self, owner: usize, arguments: &Arguments) {
        let declared = |field: &Field| {
            let module = self.classes.entries[field.owner].module;
            let model = &self.program.modules[module].model;
            field.annotation.inferred_type(model)
        };
        let fields = self.classes.field_parameters(owner);
        let positional = fields.iter().filter(|field| !field.keyword_only);
        for (value, field) in arguments.args.iter().zip(positional) {
            self.check(value, declared(field));
        }
        for keyword in &arguments.keywords {
            let name = keyword.arg.as_deref();
            let mut fields = fields.iter();
            if let Some(field) = fields.find(|field| Some(field.name.as_str()) == name) {
                self.check(&keyword.value, declared(field));
            }
        }
    }

    // Check the arguments of a call against the parameters that take them.
    fn arguments(&mut self, call: &ExprCall) {
        let arguments = &call.arguments;
        let mut values = arguments
            .args
            .iter()
            .chain(arguments.keywords.iter().map(|keyword| &keyword.value));
        if arguments.args.iter().any(Expr::is_starred_expr)
            || arguments
                .keywords
                .iter()
                .any(|keyword| keyword.arg.is_none())
            || !values.any(|value| self.is_any(value))
        {
            return;
        }
        if let Some(owner) = self.dataclass(&call.func) {
            self.fields(owner, arguments);
            return;
        }
        let Some((index, def, bound)) = self.callee(&call.func) else {
            return;
        };
        let model = &self.program.modules[index].model;
        let parameters = &def.parameters;
        let positional: Vec<_> = parameters
            .posonlyargs
            .iter()
            .chain(&parameters.args)
            .collect();
        let declared = |parameter: &ruff_python_ast::ParameterWithDefault| {
            parameter.annotation()?.inferred_type(model)
        };
        for (position, value) in arguments.args.iter().enumerate() {
            if let Some(parameter) = positional.get(position + bound) {
                self.check(value, declared(parameter));
            }
        }
        for keyword in &arguments.keywords {
            let name = keyword.arg.as_deref();
            let mut named = parameters.args.iter().chain(&parameters.kwonlyargs);
            if let Some(parameter) = named.find(|parameter| Some(parameter.name().as_str()) == name)
            {
                self.check(&keyword.value, declared(parameter));
            }
        }
    }

    fn call(&mut self, call: &ExprCall) {
        let model = &self.module.model;
        let builtin = |names: &[&str]| {
            let mut names = names.iter();
            names.any(|name| analysis::builtin(model, &call.func, name))
        };
        let arguments = &call.arguments.args;
        if builtin(&["print", "str", "repr"]) {
            for value in arguments {
                self.allow(value);
            }
        } else if builtin(&["isinstance", "callable"]) {
            if let Some(value) = arguments.first() {
                self.allow(value);
            }
        } else if builtin(&["setattr", "getattr"]) {
            if let Some(value) = arguments.get(2) {
                self.allow(value);
            }
        } else {
            self.arguments(call);
        }
    }

    // Allow the operand of a test for `None`.
    fn comparison(&mut self, compare: &ExprCompare) {
        if let ([CmpOp::Is | CmpOp::IsNot], [left, right]) =
            (compare.ops.as_ref(), compare.operands.as_ref())
        {
            if right.is_none_literal_expr() {
                self.allow(left);
            } else if left.is_none_literal_expr() {
                self.allow(right);
            }
        }
    }

    // The type that an annotation gives the variable that `target` binds, or
    // else the type of `target`, which for an annotated variable is that of a
    // value that has no known type. `None` where another function can declare
    // the variable.
    fn declared(&self, target: &Expr) -> Option<Type<'db>> {
        let Expr::Name(name) = target else {
            return None;
        };
        let Module { model, parsed, .. } = self.module;
        let db: &dyn ty_python_core::Db = model.db();
        let index = semantic_index(db, model.program_file());
        let named = analysis::definitions_named(model, &name.id);
        let binds =
            |definition: &&Definition| definition.kind(db).target_range(parsed) == target.range();
        let scope = named.iter().find(binds)?.file_scope(db);
        let table = index.place_table(scope);
        let symbol = table.symbol(table.symbol_id(&name.id)?);
        let found = if symbol.is_global() {
            analysis::global_definitions(model, &name.id)
        } else if symbol.is_nonlocal() {
            named
        } else {
            let mut found = named;
            found.retain(|definition| definition.file_scope(db) == scope);
            found
        };
        let mut types = found.iter().filter_map(|definition| {
            let annotation = match definition.kind(db) {
                DefinitionKind::AnnotatedAssignment(assignment) => assignment.annotation(parsed),
                DefinitionKind::Parameter(parameter) => parameter.annotation(parsed)?,
                _ => return None,
            };
            Some(annotation.inferred_type(model))
        });
        let Some(first) = types.next() else {
            return target.inferred_type(model);
        };
        let agree = !symbol.is_nonlocal() && types.all(|ty| ty == first);
        first.filter(|_| agree)
    }

    // Allow the assignment of `value` to a variable, which can declare a type.
    fn bind(&mut self, target: &Expr, value: &Expr) {
        if !self.class_body && self.is_any(value) {
            self.check(value, self.declared(target));
            if self.found.contains_key(&value.range()) && self.is_any(target) {
                self.found.insert(target.range(), None);
            }
        }
    }
}

impl<'v> Visitor<'v> for Finder<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'v Stmt) {
        if analysis::unreachable(&self.module.model, stmt.range()) {
            return;
        }
        let outer = (self.class, self.class_body, self.returns);
        match stmt {
            Stmt::ClassDef(class) => {
                self.class = Some(self.classes.defined_by(&self.module.model, class));
                self.class_body = true;
            }
            Stmt::FunctionDef(def) => {
                let decorated = match self.class.filter(|_| self.class_body) {
                    Some(class) => self.classes.role_of(class, def).1 == Role::Decorated,
                    None => decorators::decorated(self.program, self.index, def),
                };
                if !decorated && !decorators::overload(&self.module.model, def) {
                    self.signature(def);
                }
                self.class_body = false;
                self.returns = def
                    .returns
                    .as_deref()
                    .filter(|_| !analysis::yields(def))
                    .and_then(|returns| returns.inferred_type(&self.module.model));
            }
            Stmt::Assign(assign) => {
                if let [target] = assign.targets.as_slice() {
                    self.bind(target, &assign.value);
                }
            }
            Stmt::AnnAssign(assign) => {
                if assign.target.is_name_expr() && !self.class_body {
                    self.annotation(&assign.annotation);
                }
                if let Some(value) = &assign.value {
                    self.bind(&assign.target, value);
                }
            }
            Stmt::Return(returned) => {
                if let Some(value) = &returned.value {
                    self.check(value, self.returns);
                }
            }
            Stmt::Expr(statement) => self.allow(&statement.value),
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        (self.class, self.class_body, self.returns) = outer;
    }

    fn visit_expr(&mut self, expr: &'v Expr) {
        match expr {
            Expr::Call(call) => self.call(call),
            Expr::Compare(compare) => self.comparison(compare),
            Expr::Named(named) => self.bind(&named.target, &named.value),
            Expr::Lambda(_) => return,
            _ => {}
        }
        visitor::walk_expr(self, expr);
    }
}
