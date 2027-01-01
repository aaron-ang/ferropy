//! Check that the types of expressions have a representation.

use ruff_python_ast::{
    CmpOp, Expr, Parameter, UnaryOp,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;

use ty_python_semantic::types::{KnownClass, Type};

use super::Validator;
use super::functions::ParameterKind;
use crate::{
    analysis::{self, CallableAnnotation, aliases::InferredType, classes::specializes, managers},
    rust_type::{self, RustType, UnsupportedType},
};

impl<'db> Validator<'_, 'db> {
    // Return the code and reason for a value whose type has no Rust mapping.
    pub(super) fn type_error(&self, expr: &Expr) -> Option<(&'static str, String)> {
        if specializes(self.model, expr) {
            return Some((
                "unsupported-type",
                "is an alias object of a class, which is not a value yet".to_owned(),
            ));
        }
        if self.dynamic.contains_key(&expr.range()) {
            return None;
        }
        self.type_error_of(expr.inferred_type(self.model))
    }

    pub(super) fn type_error_of(&self, ty: Option<Type<'db>>) -> Option<(&'static str, String)> {
        let db = self.model.db();
        Some(match ty {
            None => ("missing-type", "has no inferred type".to_owned()),
            Some(ty) => match self.rust_type(ty) {
                Ok(_) => return None,
                Err(UnsupportedType::Dynamic) => (
                    "dynamic-type",
                    format!("has type {}", ty.display(db, &self.environment)),
                ),
                Err(UnsupportedType::NotMapped(name)) => {
                    ("unsupported-type", format!("has type {name}"))
                }
            },
        })
    }

    // Report whether a parameter annotation has no representation. Each
    // part of a `Callable` annotation needs one.
    pub(super) fn annotation_error(&self, annotation: &Expr) -> bool {
        // A parameter with no type of its own is tainted: its reads are
        // checked by the `__exit__` rules, not by their types.
        if self.parameters == ParameterKind::Exit
            && managers::opaque_annotation(self.model, annotation)
        {
            return true;
        }
        match analysis::callable_annotation(self.model, annotation) {
            Some(CallableAnnotation {
                params: Some(params),
                returns,
            }) => params
                .iter()
                .chain([returns])
                .any(|part| self.type_error(part).is_some()),
            _ => self.type_error(annotation).is_some(),
        }
    }

    // Report a type error once, where it starts: not at an expression whose
    // operand has the same error, and not at a read of a reported name. A
    // function that a call passes as a value has no reported type.
    pub(super) fn check_type(&mut self, expr: &Expr) {
        self.check_type_from(expr, &operands(expr));
    }

    // Report whether `expr` reads a type alias, or an attribute of one. The
    // alias check reports that read alone.
    pub(super) fn reads_alias(&self, expr: &Expr) -> bool {
        let read = |expr: &Expr| self.program.reads_alias(self.module, expr);
        match expr {
            Expr::Attribute(attr) => read(expr) || read(&attr.value),
            _ => read(expr),
        }
    }

    // Check the type of `expr`, which can inherit an error from `operands`.
    pub(super) fn check_type_from(&mut self, expr: &Expr, operands: &[&Expr]) {
        if !self.typed || self.reads_alias(expr) {
            return;
        }
        let Some((code, reason)) = self.type_error(expr) else {
            return;
        };
        let inherited = || {
            self.ty_errors.contains(&expr.range())
                || self.tainted_read(expr)
                || operands.iter().any(|operand| {
                    !self.function_value(operand)
                        && !self.iterable_source(operand)
                        && self.named_class(operand).is_none()
                        && !matches!(
                            operand.inferred_type(self.model),
                            Some(Type::ModuleLiteral(_))
                        )
                        && self
                            .type_error(operand)
                            .is_some_and(|(found, _)| found == code)
                })
        };
        if code != "missing-type" && inherited() {
            return;
        }
        self.add(expr, code, &reason);
    }

    // A union value is stored as an `Option` or a tagged `Value`, which
    // arithmetic, ordering, indexing, methods and iteration do not accept.
    // ty narrows a union before most such uses, so this reports the rest. A
    // union of classes is checked member by member by each construct.
    pub(super) fn check_union(&mut self, expr: &Expr) {
        if !self.typed {
            return;
        }
        let db = self.model.db();
        let Some(ty) = expr.inferred_type(self.model) else {
            return;
        };
        let several = matches!(
            self.rust_type(ty),
            Ok(RustType::Optional(_) | RustType::Value)
        );
        if !several {
            return;
        }
        let kind = if rust_type::is_type_variable(db, ty) {
            "type variable"
        } else {
            "union"
        };
        let reason = format!(
            "has {kind} type {} where it needs one type",
            ty.display(db, &self.environment)
        );
        self.add(expr, "unsupported-union", &reason);
    }

    pub(super) fn check_operands(&mut self, expr: &Expr) {
        match expr {
            Expr::BinOp(binary) => {
                self.check_union(&binary.left);
                self.check_union(&binary.right);
                self.check_operator(binary);
            }
            Expr::UnaryOp(unary) if unary.op != UnaryOp::Not => {
                self.check_union(&unary.operand);
                self.check_unary(expr, unary);
            }
            Expr::Compare(compare) => {
                for (index, operand) in compare.operands.iter().enumerate() {
                    let left = index.checked_sub(1).map(|index| compare.ops[index]);
                    let right = compare.ops.get(index).copied();
                    let ordered = [left, right]
                        .into_iter()
                        .flatten()
                        .any(|op| matches!(op, CmpOp::Lt | CmpOp::LtE | CmpOp::Gt | CmpOp::GtE));
                    let searched = matches!(left, Some(CmpOp::In | CmpOp::NotIn));
                    if ordered || searched && self.searched_classes(operand).is_none() {
                        self.check_union(operand);
                    }
                }
                self.check_comparison(compare);
                self.check_membership(compare);
            }
            Expr::Subscript(subscript) => self.check_container(subscript),
            Expr::Attribute(attribute) => self.check_union(&attribute.value),
            Expr::Call(call)
                if [
                    "abs", "round", "complex", "divmod", "pow", "bin", "oct", "hex", "chr",
                ]
                .iter()
                .any(|name| analysis::builtin(self.model, &call.func, name)) =>
            {
                for arg in &call.arguments.args {
                    self.check_union(arg);
                }
                if analysis::builtin(self.model, &call.func, "abs") {
                    self.check_abs(expr, call);
                }
            }
            _ => {}
        }
    }

    // The type error of the tuple or dict that a variadic parameter collects.
    pub(super) fn collection_error(&self, parameter: &Parameter) -> Option<(&'static str, String)> {
        let ty = parameter.inferred_type(self.model);
        match ty {
            Some(ty) if self.dynamic_elements(ty) => {
                let ty = ty.display(self.model.db(), &self.environment);
                Some(("dynamic-type", format!("has type {ty}")))
            }
            _ => self.type_error_of(ty),
        }
    }

    // Report whether a tuple or dict that a variadic parameter collects has
    // elements of a dynamic type.
    fn dynamic_elements(&self, ty: Type<'_>) -> bool {
        let db = self.model.db();
        // `P.kwargs` has the bound `dict[str, Any]`, but its values are tagged.
        if rust_type::is_param_spec_attribute(db, ty) {
            return false;
        }
        [KnownClass::Tuple, KnownClass::Dict]
            .into_iter()
            .find_map(|class| ty.known_specialization(db, &self.environment, class))
            .is_some_and(|specialization| {
                specialization
                    .types(db)
                    .iter()
                    .any(|&ty| rust_type::contains_dynamic(db, ty))
            })
    }
}

// The operands whose types an expression's own type derives from. A call
// derives from its arguments and its receiver, not from its callee.
fn operands(expr: &Expr) -> Vec<&Expr> {
    struct Children<'e>(Vec<&'e Expr>);
    impl<'e> Visitor<'e> for Children<'e> {
        fn visit_expr(&mut self, expr: &'e Expr) {
            self.0.push(expr);
        }
    }
    let mut children = Children(Vec::new());
    match expr {
        Expr::Call(call) => {
            if let Expr::Attribute(attr) = call.func.as_ref() {
                children.0.push(&attr.value);
            }
            children.visit_arguments(&call.arguments);
        }
        _ => visitor::walk_expr(&mut children, expr),
    }
    children.0
}
