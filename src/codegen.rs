//! Emit a standalone Rust program from ty's typed syntax tree.

mod expr;
mod loops;

use crate::rust_type::{RustType, to_rust_type};
use anyhow::{Result, anyhow, bail};
use ruff_db::{parsed::parsed_module, source::source_text, system::SystemPath};
use ruff_python_ast::{Expr, ExprCall, Stmt, StmtFunctionDef};
use ruff_text_size::{Ranged, TextSize};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use ty_python_semantic::{Db as _, HasType, SemanticModel};

/// Generate a standalone Rust program for a typed Python file.
///
/// # Errors
///
/// Returns an error if the file cannot be loaded, ty reports a diagnostic,
/// or the program uses unsupported syntax or types.
pub fn emit_rust(path: &SystemPath) -> Result<String> {
    let (db, file) = crate::analysis::open(path)?;
    let model = SemanticModel::new(&db, db.program_file(file));
    let mut emitter = Emitter {
        model,
        path,
        functions: HashMap::new(),
        returns: None,
        locals: HashMap::new(),
        bound: HashSet::new(),
        helpers: Helpers::default(),
        output: String::new(),
        indent: 0,
        loop_depth: 0,
    };
    if let Some(error) = db.check_file(file).first() {
        let offset = error
            .primary_span()
            .and_then(|s| s.range())
            .unwrap_or_default()
            .start();
        bail!(
            "{}: {}: {}",
            emitter.location(offset),
            error.id(),
            error.headline_message()
        );
    }
    let parsed = parsed_module(&db, emitter.model.python_file()).load(&db);
    let suite = parsed.suite();
    for stmt in suite {
        if let Stmt::FunctionDef(def) = stmt {
            emitter.declare(def)?;
        }
    }
    for stmt in suite {
        if let Stmt::FunctionDef(def) = stmt {
            emitter.function(def)?;
        }
    }
    let start = emitter.output.len();
    emitter.indent += 1;
    for stmt in suite {
        if !matches!(stmt, Stmt::FunctionDef(_)) {
            emitter.stmt(stmt)?;
        }
    }
    emitter.indent -= 1;
    emitter.finish_scope(start, "fn main() {", 0);
    if emitter.helpers.float {
        emitter
            .output
            .push_str(include_str!("codegen/templates/print_float.rs"));
    }
    if emitter.helpers.division {
        emitter
            .output
            .push_str(include_str!("codegen/templates/int_div.rs"));
    }
    if emitter.helpers.compare {
        emitter
            .output
            .push_str(include_str!("codegen/templates/compare.rs"));
    }
    Ok(emitter.output)
}

#[derive(Clone)]
struct Signature {
    id: String,
    params: Vec<RustType>,
    returns: RustType,
}

#[derive(Default)]
struct Helpers {
    float: bool,
    division: bool,
    compare: bool,
}

struct Local {
    slot: usize,
    ty: RustType,
    mutable: bool,
}

impl Local {
    fn declaration(&self) -> String {
        let qualifier = if self.mutable { "mut " } else { "" };
        format!("{qualifier}v{}: {}", self.slot, self.ty.as_rust())
    }
}

struct Emitter<'db> {
    model: SemanticModel<'db>,
    path: &'db SystemPath,
    functions: HashMap<String, Signature>,
    returns: Option<RustType>,
    locals: HashMap<String, Local>,
    bound: HashSet<String>,
    helpers: Helpers,
    output: String,
    indent: usize,
    loop_depth: usize,
}

impl Emitter<'_> {
    fn location(&self, offset: TextSize) -> String {
        let source = source_text(self.model.db(), self.model.file());
        let pos = self.model.line_index().line_column(offset, source.as_str());
        format!("{}:{}:{}", self.path, pos.line, pos.column)
    }

    fn line(&mut self, text: &str) {
        self.output.push_str(&"    ".repeat(self.indent));
        self.output.push_str(text);
        self.output.push('\n');
    }

    fn builtin(&self, call: &ExprCall, expected: &str) -> bool {
        let Expr::Name(name) = call.func.as_ref() else {
            return false;
        };
        name.id == expected
            && self.model.reaching_definitions(name).is_some_and(|defs| {
                defs.definitions().is_empty() && !defs.identifies_all_bindings()
            })
    }

    fn ty(&self, expr: &Expr) -> Result<RustType> {
        let ty = expr
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(expr.start())))?;
        to_rust_type(self.model.db(), &self.model.program_environment(), ty).map_err(|reason| {
            anyhow!(
                "{}: unsupported type {reason:?}",
                self.location(expr.start())
            )
        })
    }

    fn declare(&mut self, def: &StmtFunctionDef) -> Result<()> {
        let args = &def.parameters;
        if def.is_async
            || !def.decorator_list.is_empty()
            || def.type_params.is_some()
            || args.vararg.is_some()
            || args.kwarg.is_some()
            || !args.kwonlyargs.is_empty()
        {
            bail!(
                "{}: unsupported function signature",
                self.location(def.start())
            );
        }
        let mut params = Vec::new();
        for param in args.iter_non_variadic_params() {
            if param.default.is_some() {
                bail!(
                    "{}: default arguments are unsupported",
                    self.location(param.start())
                );
            }
            let annotation = param.parameter.annotation.as_deref().ok_or_else(|| {
                anyhow!("{}: unannotated parameter", self.location(param.start()))
            })?;
            params.push(self.ty(annotation)?);
        }
        let annotation = def
            .returns
            .as_deref()
            .ok_or_else(|| anyhow!("{}: unannotated return", self.location(def.start())))?;
        let signature = Signature {
            id: format!("f{}", self.functions.len()),
            params,
            returns: self.ty(annotation)?,
        };
        if self
            .functions
            .insert(def.name.to_string(), signature)
            .is_some()
        {
            bail!("{}: duplicate function", self.location(def.start()));
        }
        Ok(())
    }

    fn function(&mut self, def: &StmtFunctionDef) -> Result<()> {
        let sig = self.functions[def.name.as_str()].clone();
        for (param, &ty) in def.parameters.iter_non_variadic_params().zip(&sig.params) {
            let slot = self.locals.len();
            self.locals.insert(
                param.name().to_string(),
                Local {
                    slot,
                    ty,
                    mutable: false,
                },
            );
            self.bound.insert(param.name().to_string());
        }
        self.returns = Some(sig.returns);
        let start = self.output.len();
        self.block(&def.body)?;
        // ty can prove more paths unreachable than rustc can.
        if !always_returns(&def.body) {
            self.line("    unreachable!(\"ty ruled out implicit return\")");
        }
        let args = def
            .parameters
            .iter_non_variadic_params()
            .map(|p| self.locals[p.name().as_str()].declaration())
            .collect::<Vec<_>>()
            .join(", ");
        let header = format!("fn {}({args}) -> {} {{", sig.id, sig.returns.as_rust());
        self.finish_scope(start, &header, sig.params.len());
        self.returns = None;
        Ok(())
    }

    // Python locals belong to the whole function, even when first assigned in a branch.
    fn finish_scope(&mut self, start: usize, header: &str, parameters: usize) {
        let body = self.output.split_off(start);
        self.line(header);
        let mut locals = self.locals.values().collect::<Vec<_>>();
        locals.sort_by_key(|local| local.slot);
        for local in locals.into_iter().skip(parameters) {
            writeln!(self.output, "    let {};", local.declaration())
                .expect("writing to a String cannot fail");
        }
        self.output.push_str(&body);
        self.line("}");
        self.locals.clear();
        self.bound.clear();
    }

    fn block(&mut self, body: &[Stmt]) -> Result<()> {
        self.indent += 1;
        for stmt in body {
            self.stmt(stmt)?;
        }
        self.indent -= 1;
        Ok(())
    }

    fn assign(
        &mut self,
        name: &ruff_python_ast::ExprName,
        value: &str,
        ty: RustType,
    ) -> Result<()> {
        let key = name.id.as_str();
        let slot = self.locals.len();
        let reassigned = self.locals.contains_key(key);
        let local = self.locals.entry(key.to_string()).or_insert(Local {
            slot,
            ty,
            mutable: false,
        });
        if local.ty != ty {
            bail!(
                "{}: changing type of {key} is unsupported",
                self.location(name.start())
            );
        }
        local.mutable |= self.loop_depth > 0 || reassigned;
        let slot = local.slot;
        self.bound.insert(key.to_string());
        self.line(&format!("v{slot} = {value};"));
        Ok(())
    }

    fn condition(&mut self, expr: &Expr) -> Result<String> {
        let test = self.expected(expr, RustType::Bool)?;
        Ok(ungroup(&test).to_owned())
    }

    fn conditional(&mut self, branch: &ruff_python_ast::StmtIf) -> Result<()> {
        let before = self.bound.clone();
        let test = self.condition(&branch.test)?;
        if let Expr::BooleanLiteral(literal) = branch.test.as_ref()
            && literal.value
            && branch.elif_else_clauses.is_empty()
        {
            self.line("{");
            self.block(&branch.body)?;
            self.line("}");
            return Ok(());
        }
        self.line(&format!("if {test} {{"));
        self.block(&branch.body)?;
        let mut after = (!always_returns(&branch.body)).then(|| self.bound.clone());
        let mut exhaustive = false;
        for clause in &branch.elif_else_clauses {
            self.bound.clone_from(&before);
            if let Some(test) = &clause.test {
                let test = self.condition(test)?;
                self.line(&format!("}} else if {test} {{"));
            } else {
                exhaustive = true;
                self.line("} else {");
            }
            self.block(&clause.body)?;
            if !always_returns(&clause.body) {
                after
                    .get_or_insert_with(|| self.bound.clone())
                    .retain(|name| self.bound.contains(name));
            }
        }
        self.line("}");
        self.bound = if exhaustive {
            after.unwrap_or(before)
        } else {
            before
        };
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<()> {
        match stmt {
            Stmt::Assign(assign) => {
                let [Expr::Name(name)] = assign.targets.as_slice() else {
                    bail!("{}: expected one name", self.location(stmt.start()))
                };
                let (value, ty) = self.expr(&assign.value)?;
                self.assign(name, &value, ty)?;
            }
            Stmt::AugAssign(assign) => {
                let Expr::Name(name) = assign.target.as_ref() else {
                    bail!("{}: expected local name", self.location(stmt.start()))
                };
                let left = self.expr(&assign.target)?;
                let right = self.expr(&assign.value)?;
                let (value, ty) = self.binary(&assign.target, left, assign.op, right)?;
                self.assign(name, &value, ty)?;
            }
            Stmt::For(stmt) => self.for_range(stmt)?,
            Stmt::While(stmt) => {
                if !stmt.orelse.is_empty() {
                    bail!("{}: loop else is unsupported", self.location(stmt.start()));
                }
                let test = self.condition(&stmt.test)?;
                self.line(&format!("while {test} {{"));
                self.loop_body(&stmt.body, None)?;
            }
            Stmt::If(branch) => self.conditional(branch)?,
            Stmt::AnnAssign(assign) => {
                let (Expr::Name(name), Some(value)) =
                    (assign.target.as_ref(), assign.value.as_deref())
                else {
                    bail!(
                        "{}: expected initialized local",
                        self.location(stmt.start())
                    )
                };
                self.ty(&assign.annotation)?;
                let (value, ty) = self.expr(value)?;
                self.assign(name, &value, ty)?;
            }
            Stmt::Return(ret) => {
                let (Some(expr), Some(ty)) = (&ret.value, self.returns) else {
                    bail!(
                        "{}: expected a function return value",
                        self.location(stmt.start())
                    )
                };
                let value = self.expected(expr, ty)?;
                self.line(&format!("return {value};"));
            }
            Stmt::Expr(s) if let Expr::Call(call) = s.value.as_ref() => {
                if !call.arguments.keywords.is_empty() {
                    bail!("{}: keyword arguments", self.location(stmt.start()))
                }
                if self.builtin(call, "print") {
                    let [arg] = call.arguments.args.as_ref() else {
                        bail!(
                            "{}: expected one print argument",
                            self.location(stmt.start())
                        )
                    };
                    let (value, ty) = self.expr(arg)?;
                    match ty {
                        RustType::Bool => self.line(&format!(
                            r#"println!("{{}}", if {} {{ "True" }} else {{ "False" }});"#,
                            ungroup(&value)
                        )),
                        RustType::F64 => {
                            self.helpers.float = true;
                            self.line(&format!("print_float({});", ungroup(&value)));
                        }
                        _ => self.line(&format!(r#"println!("{{}}", {value});"#)),
                    }
                } else {
                    let (value, _) = self.expr(&s.value)?;
                    self.line(&format!("{value};"));
                }
            }
            _ => bail!("{}: unsupported statement", self.location(stmt.start())),
        }
        Ok(())
    }
}

fn always_returns(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Return(_) => true,
        Stmt::If(branch) => {
            if branch.elif_else_clauses.is_empty()
                && matches!(branch.test.as_ref(), Expr::BooleanLiteral(b) if b.value)
            {
                return always_returns(&branch.body);
            }
            always_returns(&branch.body)
                && branch
                    .elif_else_clauses
                    .last()
                    .is_some_and(|clause| clause.test.is_none())
                && branch
                    .elif_else_clauses
                    .iter()
                    .all(|clause| always_returns(&clause.body))
        }
        _ => false,
    })
}

// Generated binary, comparison and unary expressions have an outer grouping pair.
fn ungroup(value: &str) -> &str {
    value
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(value)
}
