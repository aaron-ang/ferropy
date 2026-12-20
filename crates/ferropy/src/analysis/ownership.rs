use std::{borrow::Borrow, collections::BTreeMap};

use ruff_python_ast::{Expr, Number, Stmt};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{HasType as _, SemanticModel};

use crate::rust_type::{self, RustType};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Operation {
    Fresh(String),
    Alias { target: String, source: String },
    Append(String),
    Read(Vec<String>),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Instruction {
    range: TextRange,
    operation: Operation,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Report {
    bindings: BTreeMap<String, TextRange>,
    moves: Vec<TextRange>,
    unknown: Vec<TextRange>,
}

fn typed(model: &SemanticModel<'_>, expr: &Expr, expected: RustType) -> bool {
    expr.inferred_type(model).is_some_and(|ty| {
        rust_type::to_rust_type(model.db(), &model.program_environment(), ty) == Ok(expected)
    })
}

fn instruction(model: &SemanticModel<'_>, stmt: &Stmt) -> Instruction {
    let operation = match stmt {
        Stmt::Assign(assign) if assign.targets.len() == 1 => {
            match (&assign.targets[0], assign.value.as_ref()) {
                (Expr::Name(target), Expr::List(list))
                    if typed(model, &assign.value, RustType::List)
                        && list
                            .elts
                            .iter()
                            .all(|item| matches!(item, Expr::NumberLiteral(n) if matches!(n.value, Number::Int(_)))) =>
                {
                    Operation::Fresh(target.id.to_string())
                }
                (Expr::Name(target), Expr::Name(source))
                    if typed(model, &assign.value, RustType::List) =>
                {
                    Operation::Alias {
                        target: target.id.to_string(),
                        source: source.id.to_string(),
                    }
                }
                _ => Operation::Unknown,
            }
        }
        Stmt::Expr(expr) => match expr.value.as_ref() {
            Expr::Name(name) if typed(model, &expr.value, RustType::List) => {
                Operation::Read(vec![name.id.to_string()])
            }
            Expr::Call(call) if call.arguments.keywords.is_empty() => match call.func.as_ref() {
                Expr::Attribute(attr) if attr.attr.as_str() == "append" => {
                    match attr.value.as_ref() {
                        Expr::Name(name)
                            if typed(model, &attr.value, RustType::List)
                                && matches!(call.arguments.args.as_ref(), [Expr::NumberLiteral(n)] if matches!(n.value, Number::Int(_))) =>
                        {
                            Operation::Append(name.id.to_string())
                        }
                        _ => Operation::Unknown,
                    }
                }
                _ => Operation::Unknown,
            },
            _ => Operation::Unknown,
        },
        _ => Operation::Unknown,
    };
    Instruction {
        range: stmt.range(),
        operation,
    }
}

fn lower(model: &SemanticModel<'_>, statements: &[Stmt]) -> Vec<Instruction> {
    statements
        .iter()
        .map(|stmt| instruction(model, stmt))
        .collect()
}

fn dead_before_rebinding<T: Borrow<Instruction>>(
    source: &str,
    later: impl Iterator<Item = T>,
) -> bool {
    for next in later {
        match &next.borrow().operation {
            Operation::Unknown => return false,
            Operation::Fresh(name) if name == source => return true,
            Operation::Alias {
                target,
                source: read,
            } => {
                if read == source {
                    return false;
                }
                if target == source {
                    return true;
                }
            }
            Operation::Append(name) if name == source => return false,
            Operation::Read(names) if names.iter().any(|name| name == source) => return false,
            _ => {}
        }
    }
    true
}

impl Report {
    fn apply(&mut self, instruction: &Instruction, movable: bool) {
        match &instruction.operation {
            Operation::Fresh(name) => {
                self.bindings.insert(name.clone(), instruction.range);
            }
            Operation::Alias { target, source } => {
                if let Some(object) = self.bindings.get(source).copied() {
                    self.bindings.insert(target.clone(), object);
                    if movable && target != source {
                        self.moves.push(instruction.range);
                    }
                } else {
                    self.bindings.remove(target);
                }
            }
            Operation::Append(name) if !self.bindings.contains_key(name) => {
                self.invalidate(instruction.range);
            }
            Operation::Read(names)
                if names.iter().any(|name| !self.bindings.contains_key(name)) =>
            {
                self.invalidate(instruction.range);
            }
            Operation::Unknown => {
                self.invalidate(instruction.range);
            }
            Operation::Append(_) | Operation::Read(_) => {}
        }
    }

    fn invalidate(&mut self, range: TextRange) {
        self.bindings.clear();
        self.moves.clear();
        self.unknown.push(range);
    }
}

fn direct(model: &SemanticModel<'_>, statements: &[Stmt]) -> Report {
    let mut report = Report::default();
    for (index, stmt) in statements.iter().enumerate() {
        let op = instruction(model, stmt);
        let movable = match &op.operation {
            Operation::Alias { source, .. } => dead_before_rebinding(
                source,
                statements[index + 1..]
                    .iter()
                    .map(|stmt| instruction(model, stmt)),
            ),
            _ => false,
        };
        report.apply(&op, movable);
    }
    report
}

fn interpret(instructions: &[Instruction]) -> Report {
    let mut report = Report::default();
    for (index, instruction) in instructions.iter().enumerate() {
        let movable = match &instruction.operation {
            Operation::Alias { source, .. } => {
                dead_before_rebinding(source, instructions[index + 1..].iter())
            }
            _ => false,
        };
        report.apply(instruction, movable);
    }
    report
}

#[cfg(test)]
mod tests;
