//! The arguments of builtin functions and methods, which a call evaluates
//! from expressions and a function value receives already evaluated.

use std::{collections::HashSet, rc::Rc};

use anyhow::{Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{
    Expr, ExprAttribute, ExprCall, ExprList, ExprName, ExprRef, ExprSlice, ExprSubscript,
    ExprTuple, Identifier, Keyword, Stmt, StmtFor, StmtFunctionDef, StmtWhile,
};
use ruff_text_size::{Ranged, TextRange, TextSize};

use super::arguments::KeywordArg;
use super::class_values::BuiltinClassAction;
use super::classes::ClassGuard;
use super::dispatch::{Callee, Selector};
use super::expr::{self, Admitted, Typed};
use super::functions::Implicit;
use super::iteration::{Iterated, Kind as IterKind};
use super::ordering;
use super::projection::Consumption;
use super::stmt::Source;
use super::stored::Passing;
use super::{Emitter, Unsupported, sequence::Sequence};
use crate::{
    analysis::{
        self,
        aliases::InferredType,
        asynchronous::{self, Kind as AsyncKind},
        classes::specializes,
        deletions,
        dunder::Dunder,
        exceptions::Attribute,
        flow,
        iterables::Form,
    },
    hir::{
        body::{BlockId, HirBody, StmtId},
        nodes::{CallNode, ExprNode, FunctionDefNode, NameNode, StmtNode, SubscriptNode},
        ops::HirCmpOp,
        resolve::{
            Model, builtins,
            classes::{self as resolve_classes, BuiltinClass},
            iteration as resolve_iteration,
            ordering::{self as resolve_ordering, OrderItems},
            projection::{self, ContainerKind},
            recovery as resolve_recovery, types as resolve_types,
        },
    },
    rust_type::{self, Receivers, RustType},
    syntax,
};

/// An argument of a builtin function or method.
#[derive(Clone)]
pub(super) enum Operand<'e> {
    Expr(&'e Expr),
    /// A value that is already evaluated, with where the code passes it.
    Value(Typed, TextSize),
    /// A value that is already evaluated from an expression.
    Read(Typed, &'e Expr),
    /// A value from an expression that a temporary holds, so that the code
    /// can read it several times.
    Held(Typed, &'e Expr),
}

pub(super) fn call_positional_args(call: CallNode<'_>) -> Vec<Operand<'_>> {
    positional_args(&call.as_ast().arguments.args)
}

pub(super) fn call_keyword_args(call: CallNode<'_>) -> Vec<KeywordArg<'_>> {
    keyword_args(&call.as_ast().arguments.keywords)
}

impl<'e> Operand<'e> {
    pub(super) fn from_node(node: ExprNode<'e>) -> Self {
        Self::Expr(node.as_ast())
    }

    pub(super) fn as_node(&self) -> Option<ExprNode<'e>> {
        match self {
            Operand::Expr(expr) => Some(ExprNode::from_ast(expr)),
            _ => None,
        }
    }

    pub(super) fn start(&self) -> TextSize {
        match self {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => expr.start(),
            Operand::Value(_, at) => *at,
        }
    }

    pub(super) fn range(&self) -> TextRange {
        match self {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => expr.range(),
            Operand::Value(_, at) => TextRange::empty(*at),
        }
    }

    pub(super) fn is_none_literal(&self) -> bool {
        matches!(self, Operand::Expr(Expr::NoneLiteral(_)))
    }

    pub(super) fn is_name(&self) -> bool {
        matches!(self, Operand::Expr(Expr::Name(_)))
    }

    pub(super) fn is_attribute(&self) -> bool {
        matches!(self, Operand::Expr(expr) if expr.is_attribute_expr())
    }

    pub(super) fn is_starred(&self) -> bool {
        matches!(self, Operand::Expr(expr) if expr.is_starred_expr())
    }

    pub(super) fn string_literal(&self) -> Option<&'e str> {
        let Operand::Expr(Expr::StringLiteral(literal)) = self else {
            return None;
        };
        Some(literal.value.to_str())
    }

    pub(super) fn starred_inner(&self) -> Option<Operand<'e>> {
        let Operand::Expr(Expr::Starred(starred)) = self else {
            return None;
        };
        Some(Operand::Expr(starred.value.as_ref()))
    }

    pub(super) fn signed_literal(&self) -> Option<i64> {
        let (Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr)) = self else {
            return None;
        };
        builtins::signed_literal(expr)
    }

    pub(super) fn is_constant(&self) -> bool {
        matches!(self, Operand::Expr(expr) if syntax::constant(expr))
    }

    pub(super) fn is_call(&self) -> bool {
        matches!(self, Operand::Expr(Expr::Call(_)))
    }

    pub(super) fn is_sequence_target(&self) -> bool {
        matches!(self, Operand::Expr(Expr::Tuple(_) | Expr::List(_)))
    }

    pub(super) fn source_range(&self) -> Option<TextRange> {
        match self {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => {
                Some(expr.range())
            }
            Operand::Value(..) => None,
        }
    }
}

pub(super) fn slice_bounds(slice: &ExprSlice) -> [Option<Operand<'_>>; 3] {
    [&slice.lower, &slice.upper, &slice.step].map(|bound| bound.as_deref().map(Operand::Expr))
}

pub(super) fn positional_args(args: &[Expr]) -> Vec<Operand<'_>> {
    args.iter().map(Operand::Expr).collect()
}

pub(super) fn positional_arg_nodes<'e>(args: &[ExprNode<'e>]) -> Vec<Operand<'e>> {
    args.iter().copied().map(Operand::from_node).collect()
}

pub(super) fn keyword_args(keywords: &[Keyword]) -> Vec<KeywordArg<'_>> {
    keywords
        .iter()
        .map(|keyword| KeywordArg {
            name: keyword.arg.as_deref(),
            start: keyword.start(),
            value: Operand::Expr(&keyword.value),
        })
        .collect()
}

impl Ranged for Operand<'_> {
    fn range(&self) -> TextRange {
        Operand::range(self)
    }
}

/// An opaque call-site handle passed through emitters that do not import `ruff_python_ast`.
#[derive(Clone, Copy)]
pub(super) struct CallSite<'e>(pub(super) &'e ExprCall);

impl<'e> CallSite<'e> {
    pub(super) fn positional_args(self) -> Vec<Operand<'e>> {
        positional_args(&self.0.arguments.args)
    }
}

impl Ranged for CallSite<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

/// An opaque subscript-site handle passed through emitters that do not import `ruff_python_ast`.
#[derive(Clone, Copy)]
pub(super) struct SubscriptSite<'e>(pub(super) &'e ExprSubscript);

impl<'e> SubscriptSite<'e> {
    pub(super) fn from_node(sub: SubscriptNode<'e>) -> Self {
        Self(sub.as_ast())
    }

    pub(super) fn target(self) -> Operand<'e> {
        Operand::Expr(&self.0.value)
    }

    pub(super) fn slice(self) -> Operand<'e> {
        Operand::Expr(&self.0.slice)
    }

    pub(super) fn slice_bounds(self) -> Option<[Option<Operand<'e>>; 3]> {
        self.0.slice.as_slice_expr().map(slice_bounds)
    }
}

impl Ranged for SubscriptSite<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

/// An opaque statement-site handle passed through emitters that do not import `ruff_python_ast`.
#[derive(Clone, Copy)]
pub(super) struct StmtSite<'e>(pub(super) &'e Stmt);

impl<'e> StmtSite<'e> {
    pub(super) fn from_node(stmt: StmtNode<'e>) -> Self {
        Self(stmt.as_ast())
    }
}

impl Ranged for StmtSite<'_> {
    fn range(&self) -> TextRange {
        self.0.range()
    }
}

#[derive(Clone, Copy)]
pub(super) struct StmtSlice<'e>(pub(super) &'e [Stmt]);

#[derive(Clone, Copy)]
pub(super) struct ForLoopSite<'e>(pub(super) &'e StmtFor);

impl<'e> ForLoopSite<'e> {
    pub(super) fn is_async(self) -> bool {
        self.0.is_async
    }

    pub(super) fn is_generator_iter(self) -> bool {
        self.0.iter.is_generator_expr()
    }

    pub(super) fn iterable(self) -> Operand<'e> {
        Operand::Expr(&self.0.iter)
    }

    pub(super) fn target(self) -> Operand<'e> {
        Operand::Expr(&self.0.target)
    }

    pub(super) fn body(self) -> StmtSlice<'e> {
        StmtSlice(&self.0.body)
    }

    pub(super) fn has_orelse(self) -> bool {
        !self.0.orelse.is_empty()
    }
}

#[derive(Clone, Copy)]
pub(super) struct WhileLoopSite<'e>(pub(super) &'e StmtWhile);

impl<'e> WhileLoopSite<'e> {
    pub(super) fn is_endless(self) -> bool {
        flow::is_true(&self.0.test)
    }

    pub(super) fn test(self) -> Operand<'e> {
        Operand::Expr(&self.0.test)
    }

    pub(super) fn body(self) -> StmtSlice<'e> {
        StmtSlice(&self.0.body)
    }

    pub(super) fn has_orelse(self) -> bool {
        !self.0.orelse.is_empty()
    }
}

pub(super) enum IterForm<'e> {
    Range,
    Generator,
    View(Operand<'e>, &'e str),
    Members(Operand<'e>),
    Value,
}

impl<'db> Emitter<'_, 'db> {
    pub(super) fn operand_type(&self, operand: &Operand) -> Result<RustType> {
        match operand {
            Operand::Expr(expr) => self.ty(*expr),
            Operand::Value((_, ty), _) | Operand::Read((_, ty), _) | Operand::Held((_, ty), _) => {
                Ok(*ty)
            }
        }
    }

    pub(super) fn borrowed_operand(&mut self, operand: &Operand) -> Result<Typed> {
        match operand {
            Operand::Expr(expr) => self.borrowed(expr),
            Operand::Value(value, _) | Operand::Read(value, _) | Operand::Held(value, _) => {
                Ok(value.clone())
            }
        }
    }

    pub(super) fn value_operand(&mut self, operand: &Operand) -> Result<Typed> {
        match operand {
            Operand::Expr(expr) => self.expr(expr),
            Operand::Value(value, _) | Operand::Read(value, _) => Ok(value.clone()),
            Operand::Held((code, ty), _) if ty.is_copy() => Ok((code.clone(), *ty)),
            Operand::Held((code, ty), _) => Ok((quote!(#code.clone()), *ty)),
        }
    }

    // The type of the items of a list or dict operand. A value that no
    // expression types has items of any kind.
    pub(super) fn item_operand_type(
        &self,
        operand: &Operand,
        container: RustType,
    ) -> Result<RustType> {
        match operand {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => {
                self.mutable_item_type(expr, container)
            }
            Operand::Value(..) => Ok(RustType::Value),
        }
    }

    pub(super) fn tagged_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        match operand {
            Operand::Expr(expr) => self.tagged(expr),
            Operand::Held((code, ty), _) if ty.is_tagged() => Ok(code.clone()),
            _ => self.boxed_operand(operand),
        }
    }

    pub(super) fn boxed_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        match operand {
            Operand::Expr(expr) => self.boxed(expr),
            _ => Ok(expr::boxed(self.value_operand(operand)?)),
        }
    }

    pub(super) fn expected_operand(
        &mut self,
        operand: &Operand,
        target: RustType,
    ) -> Result<TokenStream> {
        if let Operand::Expr(expr) = operand {
            self.expected(expr, target)
        } else {
            let value = self.value_operand(operand)?;
            self.converted(value, target, operand.start())
        }
    }

    pub(super) fn string_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let (value, ty) = self.borrowed_operand(operand)?;
        if ty != RustType::String {
            bail!("{}: expected a string", self.location(operand.start()));
        }
        Ok(value)
    }

    pub(super) fn numeric_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        self.expected_operand(operand, RustType::Number)
    }

    // An integer argument that a call converts after it evaluates the others,
    // so an object's `__index__` runs where the argument is the last one.
    pub(super) fn integer_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        if self.converts_index(self.operand_type(operand)?) {
            let object = self.value_operand(operand)?;
            return self.object_index(operand.range(), object);
        }
        self.expected_operand(operand, RustType::Int)
    }

    pub(super) fn index_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        if matches!(operand, Operand::Expr(_)) {
            self.index(operand)
        } else {
            let value = self.integer_operand(operand)?;
            Ok(quote!(&{ #value }))
        }
    }

    // Reject a builtin as a function value that receives a value of any type
    // when a class of the program defines `dunder`, since the runtime does not
    // call the method. The strict gate checks the argument of a direct call.
    pub(super) fn check_unknown_object(&self, operand: &Operand, dunder: Dunder) -> Result<()> {
        if matches!(operand, Operand::Value((_, ty), _) if ty.is_tagged()) && self.defines(dunder) {
            return Err(Unsupported::operation(
                &operand.range(),
                format!(
                    "a builtin as a function value that can receive an object with a `{dunder}`"
                ),
            ));
        }
        Ok(())
    }

    // Report whether a class of the program defines `dunder`.
    pub(super) fn defines(&self, dunder: Dunder) -> bool {
        (0..self.classes.entries.len())
            .any(|class| self.classes.method_owner(class, dunder).is_some())
    }

    // As `check_unknown_object`, for an argument that converts to a `float`.
    pub(super) fn check_unknown_float(&self, operand: &Operand) -> Result<()> {
        self.check_unknown_object(operand, Dunder::Float)?;
        self.check_unknown_object(operand, Dunder::Index)
    }

    pub(super) fn source_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        match operand {
            Operand::Expr(_) => self.direct_source(operand),
            Operand::Read(_, expr) | Operand::Held(_, expr) => {
                let value = self.value_operand(operand)?;
                self.source_of(value, expr.range(), Some(self.python_type(*expr)))
            }
            Operand::Value(value, at) => self.source_of(value.clone(), TextRange::empty(*at), None),
        }
    }

    pub(super) fn stored_operand(&self, operand: &Operand) -> Option<(TokenStream, RustType)> {
        let Operand::Expr(Expr::Name(name)) = operand else {
            return None;
        };
        self.stored(NameNode::from_ast(name))
    }

    pub(super) fn observed_operand(&mut self, operand: &Operand) -> Result<Typed> {
        match operand {
            Operand::Expr(expr) if expr.is_attribute_expr() => self.observed(expr),
            _ => self.borrowed_operand(operand),
        }
    }

    pub(super) fn hold_non_literal_operand(
        &mut self,
        setup: &mut Sequence,
        name: &str,
        operand: &mut Operand<'_>,
    ) -> Result<()> {
        if let Operand::Expr(expr) = *operand
            && !expr.is_literal_expr()
        {
            let (code, ty) = self.expr(expr)?;
            let held = setup.bind(name, code);
            *operand = Operand::Held((held, ty), expr);
        }
        Ok(())
    }

    pub(super) fn operand_python_type(&self, operand: &Operand) -> Option<String> {
        match operand {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => {
                Some(self.python_type(*expr))
            }
            Operand::Value(..) => None,
        }
    }

    pub(super) fn iterable_source_operand(
        &mut self,
        operand: &Operand,
        name: &Ident,
        stored: bool,
    ) -> Result<(TokenStream, TokenStream)> {
        if matches!(operand, Operand::Expr(_)) {
            return self.iterable_source(operand, name, stored);
        }
        let value = self.value_operand(operand)?;
        let python = self.operand_python_type(operand);
        let source = self.source_of((quote!(#name), value.1), operand.range(), python)?;
        Ok((value.0, source))
    }

    pub(super) fn object_receivers_operand(
        &mut self,
        operand: &Operand,
    ) -> Result<(TokenStream, Receivers)> {
        if let Operand::Expr(expr) = operand {
            return self.object_receivers(expr);
        }
        let (code, ty) = self.borrowed_operand(operand)?;
        let Some(receivers) = ty.receivers() else {
            bail!("{}: expected object", self.location(operand.start()));
        };
        Ok((code, receivers))
    }

    pub(super) fn operand_elements(&mut self, operands: &[Operand]) -> Result<TokenStream> {
        if !operands.iter().any(Operand::is_starred) {
            let values = operands
                .iter()
                .map(|operand| self.boxed_operand(operand))
                .collect::<Result<Vec<_>>>()?;
            return Ok(quote!(vec![#(#values),*]));
        }
        let mut steps = Vec::new();
        for operand in operands {
            if let Some(inner) = operand.starred_inner() {
                let iterable = self.starred(&inner)?;
                steps.push(quote!(values.extend(#iterable.starred()?);));
            } else {
                let value = self.boxed_operand(operand)?;
                steps.push(quote!(values.push(#value);));
            }
        }
        Ok(quote!({
            let mut values = Vec::new();
            #(#steps)*
            values
        }))
    }

    pub(super) fn read_int_name_operand(
        &mut self,
        operand: &Operand,
    ) -> Result<Option<TokenStream>> {
        let Operand::Expr(Expr::Name(name)) = operand else {
            return Ok(None);
        };
        let (value, ty) = self.read(NameNode::from_ast(name), false)?;
        Ok((ty == RustType::Int).then_some(value))
    }

    pub(super) fn form<'e>(&self, iterable: &'e Expr) -> Form<'e> {
        resolve_iteration::form(&self.resolve(), iterable)
    }

    pub(super) fn iter_form_operand<'e>(&self, operand: &Operand<'e>) -> IterForm<'e> {
        let Operand::Expr(expr) = operand else {
            return IterForm::Value;
        };
        match self.form(expr) {
            Form::Range(_) => IterForm::Range,
            Form::Generator(_) => IterForm::Generator,
            Form::View(dict, method) => IterForm::View(Operand::Expr(dict), method),
            Form::Members(class) => IterForm::Members(Operand::Expr(class)),
            Form::Value => IterForm::Value,
        }
    }

    pub(super) fn range_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let Operand::Expr(expr) = operand else {
            bail!("{}: expected range call", self.location(operand.start()));
        };
        let Form::Range(call) = self.form(expr) else {
            bail!("{}: expected range call", self.location(operand.start()));
        };
        self.range(CallSite(call))
    }

    pub(super) fn generator_items_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let Operand::Expr(expr) = operand else {
            bail!(
                "{}: expected generator expression",
                self.location(operand.start())
            );
        };
        let Form::Generator(generator) = self.form(expr) else {
            bail!(
                "{}: expected generator expression",
                self.location(operand.start())
            );
        };
        self.generator_items(crate::hir::nodes::GeneratorNode::from_ast(generator))
    }

    pub(super) fn iterable_operand(&mut self, operand: &Operand) -> Result<Typed> {
        if matches!(operand, Operand::Expr(_)) {
            self.iterable(operand)
        } else {
            self.value_operand(operand)
        }
    }

    pub(super) fn item_type_operand(&self, operand: &Operand) -> RustType {
        match operand {
            Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr) => {
                resolve_iteration::item_type(&self.resolve(), expr)
            }
            Operand::Value(..) => RustType::Value,
        }
    }

    pub(super) fn operand_form<'e>(&self, operand: &Operand<'e>) -> Form<'e> {
        match operand {
            Operand::Expr(expr) => self.form(expr),
            _ => Form::Value,
        }
    }

    pub(super) fn iterated_operand<'e>(&mut self, operand: &Operand<'e>) -> Result<Iterated<'e>> {
        if matches!(operand, Operand::Expr(_)) {
            return self.iterated(operand);
        }
        let (value, ty) = self.value_operand(operand)?;
        Ok(Iterated {
            value,
            kind: IterKind::Typed(ty, operand.range()),
        })
    }

    pub(super) fn read_stored_name_operand(
        &mut self,
        operand: &Operand,
    ) -> Result<Option<TokenStream>> {
        let Operand::Expr(Expr::Name(name)) = operand else {
            return Ok(None);
        };
        let (haystack, _) = self.read(NameNode::from_ast(name), false)?;
        if self
            .stored(NameNode::from_ast(name))
            .is_some_and(|(place, _)| self.ownership.same_place(&place, &haystack))
        {
            return Ok(Some(haystack));
        }
        Ok(None)
    }

    pub(super) fn member_objects_operand(&self, operand: &Operand) -> Option<Receivers> {
        let (Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr)) = operand
        else {
            return None;
        };
        resolve_types::member_objects(&self.resolve(), expr)
    }

    /// Return the attribute that `function` is if it reads a method of a value
    /// of a built-in type.
    pub(super) fn builtin_method_read<'e>(&self, function: &'e Expr) -> Option<&'e ExprAttribute> {
        let attr = function.as_attribute_expr()?;
        let receiver = self.ty(attr.value.as_ref()).ok()?;
        rust_type::builtin_method(&self.model, receiver, attr).then_some(attr)
    }

    pub(super) fn builtin_method_target<'e>(
        &self,
        operand: &Operand<'e>,
    ) -> Option<(TextRange, Operand<'e>, &'e str)> {
        let Operand::Expr(expr) = operand else {
            return None;
        };
        let attr = self.builtin_method_read(expr)?;
        Some((attr.range(), Operand::Expr(&attr.value), attr.attr.as_str()))
    }

    pub(super) fn may_hold_enum_operand(&self, operand: &Operand) -> bool {
        matches!(operand, Operand::Expr(expr) if resolve_classes::may_hold_enum(
            &self.resolve(),
            &self.shared.constructed,
            expr,
        ))
    }

    pub(super) fn enumeration_class_operand(&self, operand: &Operand) -> Option<usize> {
        let (Operand::Expr(expr) | Operand::Read(_, expr) | Operand::Held(_, expr)) = operand
        else {
            return None;
        };
        let ty = expr.inferred_type(&self.model)?;
        let (class, true) = self.classes.exact(&self.model, ty, self.class)? else {
            return None;
        };
        let enumeration = &self.classes.entries[class].enumeration;
        enumeration.is_some().then_some(class)
    }

    pub(super) fn held_class_operand(&self, operand: &Operand) -> bool {
        self.held_class(operand)
    }

    pub(super) fn class_guard_operand(
        &mut self,
        operand: &Operand,
        action: &str,
    ) -> Result<ClassGuard> {
        let Operand::Expr(expr) = operand else {
            return Ok(ClassGuard::Declared(None));
        };
        self.class_guard(expr, action)
    }

    pub(super) fn undeclared_class_operand(
        &mut self,
        operand: &Operand,
        ty: RustType,
    ) -> Result<()> {
        let Operand::Expr(expr) = operand else {
            return Ok(());
        };
        self.undeclared_class(expr, ty)?;
        Ok(())
    }

    pub(super) fn inspected_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        self.inspected(operand)
    }

    pub(super) fn builtin_function_operand(&self, operand: &Operand) -> bool {
        matches!(operand, Operand::Expr(expr) if self.builtin_function(ExprNode::from_ast(expr)))
    }

    pub(super) fn calls_as_class_operand(&self, operand: &Operand) -> bool {
        matches!(operand, Operand::Expr(expr) if self.calls_as_class(ExprNode::from_ast(expr)))
    }

    pub(super) fn library_guard_operand(
        &mut self,
        operand: &Operand,
    ) -> Result<Option<TokenStream>> {
        if let Operand::Expr(expr) = operand {
            self.library_guard(expr)
        } else {
            Ok(None)
        }
    }

    // Report a comparison of two lists or tuples that hold objects whose
    // methods may not accept each other.
    pub(super) fn check_ordered_pair(&self, op: HirCmpOp, left: &Expr, right: &Expr) -> Result<()> {
        resolve_ordering::check_ordered_pair(&self.resolve(), op, left, right)
            .map_err(ordering::reject)
    }

    // Report the field that `annotation` declares if it holds objects whose
    // methods may not accept each other.
    pub(super) fn check_ordered_field(&self, op: HirCmpOp, annotation: &Expr) -> Result<()> {
        resolve_ordering::check_ordered_field(&self.resolve(), op, annotation)
            .map_err(ordering::reject)
    }

    pub(super) fn ordering_function(&self, function: &Expr) -> Option<&'static str> {
        resolve_ordering::ordering_function(&self.resolve(), function)
    }

    pub(super) fn ordering_function_operand(&self, operand: &Operand) -> Option<&'static str> {
        let Operand::Expr(expr) = operand else {
            return None;
        };
        self.ordering_function(expr)
    }

    pub(super) fn ordering_value_operand(
        &self,
        operand: &Operand,
        name: &str,
        args: &[TokenStream],
        types: &OrderItems<'db>,
    ) -> Result<Typed> {
        self.ordering_value(operand, name, args, types)
    }

    pub(super) fn order_items_from_call_result(&self, call: CallSite<'_>) -> OrderItems<'db> {
        OrderItems::from_call_result(&self.resolve(), call.0)
    }

    pub(super) fn order_items_from_list_operand(&self, receiver: &Operand) -> OrderItems<'db> {
        let Operand::Expr(expr) = receiver else {
            return OrderItems::from_exprs(&self.resolve(), &[]);
        };
        OrderItems::from_list_expr(&self.resolve(), expr)
    }

    pub(super) fn order_items_from_iterable_operand(
        &self,
        call: CallSite<'_>,
        iterable: &Operand,
        name: &str,
        keyed: bool,
        kind: IterKind,
    ) -> OrderItems<'db> {
        let Operand::Expr(iterable) = iterable else {
            return OrderItems::from_exprs(&self.resolve(), &[]);
        };
        OrderItems::from_iterable(&self.resolve(), call.0, iterable, name, keyed, kind)
    }

    pub(super) fn check_ordered_items(
        &self,
        items: &OrderItems<'db>,
        call: CallSite<'_>,
        name: &str,
        subject: &Operand,
    ) -> Result<()> {
        let Operand::Expr(subject) = subject else {
            return Ok(());
        };
        items
            .check_ordered(&self.resolve(), call.0, name, subject)
            .map_err(ordering::reject)
    }

    pub(super) fn key_function_operand(
        &mut self,
        key: &Operand,
        item: RustType,
    ) -> Result<(TokenStream, TokenStream, RustType)> {
        let Operand::Expr(key) = key else {
            bail!("{}: expected key function", self.location(key.start()));
        };
        self.key_function(ExprNode::from_ast(key), item)
    }

    pub(super) fn is_builtin_key_operand(&self, key: &Operand) -> bool {
        matches!(
            key,
            Operand::Expr(expr) if self.builtin_function(ExprNode::from_ast(expr)) || self.builtin_method_read(expr).is_some()
        )
    }

    pub(super) fn orders_builtin_keys_operand(
        &self,
        items: &OrderItems<'db>,
        key: &Operand,
        returns: RustType,
    ) -> bool {
        let Operand::Expr(key) = key else {
            return true;
        };
        items.orders_builtin_keys(&self.resolve(), key, returns)
    }

    pub(super) fn builtin_key_name(&self, key: &Operand) -> Result<String> {
        let Operand::Expr(key) = key else {
            bail!("{}: expected a builtin", self.location(key.start()));
        };
        match key {
            Expr::Attribute(attr) => match attr.value.as_ref() {
                Expr::Name(class) => Ok(format!("{}.{}", class.id, attr.attr)),
                _ => Ok(attr.attr.to_string()),
            },
            Expr::Name(name) => Ok(name.id.to_string()),
            _ => bail!("{}: expected a builtin", self.location(key.start())),
        }
    }

    pub(super) fn check_key_return_operand(
        &self,
        call: CallSite<'_>,
        key: &Operand,
        name: &str,
    ) -> Result<()> {
        let Operand::Expr(key) = key else {
            return Ok(());
        };
        resolve_ordering::check_key_return(&self.resolve(), call.0, key, name)
            .map_err(ordering::reject)
    }

    pub(super) fn check_ordering_value_operand(
        &self,
        types: &OrderItems<'db>,
        function: &Operand,
        name: &str,
        single: bool,
    ) -> Result<()> {
        let Operand::Expr(function) = function else {
            return Ok(());
        };
        types
            .check_ordering_value(&self.resolve(), function, name, single)
            .map_err(ordering::reject)
    }

    pub(super) fn order_items_from_operands(&self, iterables: &[Operand]) -> OrderItems<'db> {
        let exprs: Vec<_> = iterables
            .iter()
            .filter_map(|operand| match operand {
                Operand::Expr(expr) => Some((*expr).clone()),
                _ => None,
            })
            .collect();
        OrderItems::from_iterables(&self.resolve(), &exprs)
    }

    pub(super) fn builtin_value_operand(
        &mut self,
        operand: &Operand,
        args: Vec<Typed>,
        returns: RustType,
    ) -> Result<Typed> {
        let Operand::Expr(expr) = operand else {
            bail!(
                "{}: expected builtin function",
                self.location(operand.start())
            );
        };
        self.builtin_value(ExprNode::from_ast(expr), args, returns)
    }

    pub(super) fn function_value_operand(&mut self, operand: &Operand) -> Result<Option<Typed>> {
        let Operand::Expr(expr) = operand else {
            return Ok(None);
        };
        self.function_value(ExprNode::from_ast(expr))
    }

    pub(super) fn stable_operand(&self, operand: &Operand) -> bool {
        !matches!(operand, Operand::Expr(expr) if !self.stable(expr))
    }

    pub(super) fn is_union_operand(&self, operand: &Operand) -> bool {
        matches!(operand, Operand::Expr(expr) if self.union_of(expr).is_some())
    }

    pub(super) fn setter_admitted(&self, setter: &StmtFunctionDef) -> Option<Admitted> {
        let annotation = setter
            .parameters
            .iter_non_variadic_params()
            .nth(1)?
            .annotation()?;
        self.admitted(annotation)
    }

    pub(super) fn def_default_operands<'d>(
        &self,
        def: FunctionDefNode<'d>,
    ) -> Vec<Option<Operand<'d>>> {
        def.as_ast()
            .parameters
            .iter_non_variadic_params()
            .skip(usize::from(self.implicit_parameter(def) == Implicit::Class))
            .map(|param| param.default.as_deref().map(Operand::Expr))
            .collect()
    }

    // Return the checks that a read of `function` runs first if the runtime
    // provides it: that the imports it goes through have bound their names.
    pub(super) fn library_guard(&mut self, function: &Expr) -> Result<Option<TokenStream>> {
        if self
            .program
            .library_function(self.module, function)
            .is_none()
        {
            return Ok(None);
        }
        match function {
            Expr::Name(name) if !analysis::builtin(&self.model, function, &name.id) => {
                self.guard(NameNode::from_ast(name))
            }
            Expr::Attribute(attr) => {
                let checks = self.attribute_checks(crate::hir::nodes::AttrNode::from_ast(attr))?;
                Ok((!checks.is_empty()).then_some(checks))
            }
            _ => Ok(None),
        }
    }

    // Reject a read of `attr` at a type that only a test or an assignment before
    // it gave, since other code can change the attribute.
    pub(super) fn check_attribute(&self, attr: &ExprAttribute) -> Result<()> {
        projection::check_attribute(&self.resolve(), attr)
            .map_err(|error| self.projection_error(error))
    }

    // Reject the same reads where the code takes a value of any type from `expr`,
    // but ty gives another expression a type that depends on it, as for `type(expr)`.
    pub(super) fn check_origin(&self, expr: &Expr) -> Result<()> {
        projection::check_origin(&self.resolve(), expr)
            .map_err(|error| self.projection_error(error))
    }

    pub(super) fn mutable_item_type(
        &self,
        receiver: &Expr,
        container: RustType,
    ) -> Result<RustType> {
        projection::mutable_item_type(&self.resolve(), receiver, container)
            .map_err(|error| self.projection_error(error))
    }

    // The type of the items that the members of `container` can give, or
    // `inferred` where ty does not tell.
    pub(super) fn union_item_type(
        &self,
        container: &Expr,
        item: Option<(&ExprSubscript, Consumption)>,
        inferred: RustType,
    ) -> Result<RustType> {
        let item = item.map(|(sub, consumption)| (sub, matches!(consumption, Consumption::Typed)));
        projection::union_item_type(&self.resolve(), container, item, inferred)
            .map_err(|error| self.projection_error(error))
    }

    // Reject a read of `item` at a type that only a test or an assignment before
    // it gave.
    pub(super) fn check_item(&self, item: &ExprSubscript) -> Result<()> {
        projection::check_item(&self.resolve(), item).map_err(|error| self.projection_error(error))
    }

    pub(super) fn dict_key_type(&self, receiver: &Expr) -> Result<RustType> {
        projection::dict_key_type(&self.resolve(), receiver)
            .map_err(|error| self.projection_error(error))
    }

    pub(super) fn type_argument(
        &self,
        receiver: &Expr,
        container: ContainerKind,
        position: usize,
    ) -> Result<RustType> {
        projection::type_argument(&self.resolve(), receiver, container, position)
            .map_err(|error| self.projection_error(error))
    }

    pub(super) fn reads_class_operand(&self, operand: &Operand) -> bool {
        matches!(operand, Operand::Expr(expr) if self.reads_class(ExprNode::from_ast(expr)))
    }

    pub(super) fn exception_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let Operand::Expr(expr) = operand else {
            bail!("{}: expected exception", self.location(operand.start()));
        };
        self.exception(ExprNode::from_ast(expr))
    }

    pub(super) fn names_group_operand(&self, operand: &Operand) -> bool {
        matches!(operand, Operand::Expr(expr) if self.names_group(ExprNode::from_ast(expr)))
    }

    pub(super) fn class_of_operand(&self, operand: &Operand) -> Result<Option<(usize, bool)>> {
        if let Operand::Expr(expr) = operand {
            self.class_of(expr)
        } else {
            Ok(None)
        }
    }

    pub(super) fn exception_attribute_operand(
        &mut self,
        operand: &Operand,
    ) -> Result<Option<(Typed, Attribute)>> {
        let Operand::Expr(Expr::Attribute(attr)) = operand else {
            return Ok(None);
        };
        self.exception_attribute(crate::hir::nodes::AttrNode::from_ast(attr))
    }

    pub(super) fn admitted_operand(&self, operand: &Operand) -> Option<Admitted> {
        let Operand::Expr(expr) = operand else {
            return None;
        };
        self.admitted(expr)
    }

    #[allow(clippy::type_complexity)]
    pub(super) fn async_operation_operand<'e>(
        &self,
        operand: &Operand<'e>,
    ) -> Option<(TextRange, bool, AsyncKind, Operand<'e>, Vec<Operand<'e>>)> {
        let Operand::Expr(Expr::Call(call)) = operand else {
            return None;
        };
        let environment = self.model.program_environment();
        let operation = asynchronous::operation(&self.model, &environment, call)?;
        let arguments = positional_args(operation.arguments);
        Some((
            call.range(),
            !call.arguments.keywords.is_empty(),
            operation.kind,
            Operand::Expr(operation.iterator),
            arguments,
        ))
    }

    pub(super) fn asyncio_awaited_operand(
        &mut self,
        operand: &Operand,
        result: RustType,
    ) -> Result<Option<TokenStream>> {
        let Operand::Expr(Expr::Call(call)) = operand else {
            return Ok(None);
        };
        let Some(operation) = self
            .program
            .library_function(self.module, &call.func)
            .and_then(|function| function.operation)
        else {
            return Ok(None);
        };
        let guard = self.library_guard(&call.func)?;
        let pos = positional_args(&call.arguments.args);
        let kw = keyword_args(&call.arguments.keywords);
        self.asyncio_awaited(call, operation, guard.as_ref(), &pos, &kw, result)
    }

    pub(super) fn emit_call_operand(
        &mut self,
        operand: &Operand,
        ty: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let Operand::Expr(Expr::Call(call)) = operand else {
            bail!("{}: expected call", self.location(operand.start()));
        };
        self.emit_call(CallNode::from_ast(call), ty, consumption)
    }

    pub(super) fn python_type<'e>(&self, expr: impl Into<ExprRef<'e>>) -> String {
        self.resolve().python_type(expr)
    }

    pub(super) fn dataclass_container_operand(&self, operand: &Operand) -> Option<&'static str> {
        let Operand::Expr(expr) = operand else {
            return None;
        };
        analysis::dataclasses::container(&self.model, expr)
    }

    pub(super) fn check_item_site(&self, sub: SubscriptSite<'_>) -> Result<()> {
        self.check_item(sub.0)
    }

    pub(super) fn union_item_type_site(
        &self,
        sub: SubscriptSite<'_>,
        consumption: Consumption,
        inferred: RustType,
    ) -> Result<RustType> {
        self.union_item_type(&sub.0.value, Some((sub.0, consumption)), inferred)
    }

    pub(super) fn mutable_item_type_site(
        &self,
        sub: SubscriptSite<'_>,
        container: RustType,
    ) -> Result<RustType> {
        self.mutable_item_type(&sub.0.value, container)
    }

    pub(super) fn truth_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let Operand::Expr(expr) = operand else {
            bail!(
                "{}: expected condition expression",
                self.location(operand.start())
            );
        };
        self.truth(expr)
    }

    pub(super) fn probe_bindings_operand(&self, operand: &Operand) -> Vec<(String, RustType)> {
        let Operand::Expr(expr) = operand else {
            return Vec::new();
        };
        resolve_recovery::probe_bindings(&self.resolve(), expr)
    }

    pub(super) fn has_partial_types_site(&self, stmt: StmtSite<'_>) -> bool {
        resolve_recovery::has_partial_types(
            &self.resolve(),
            &self.shared.gated,
            &self.shared.undeclared,
            stmt.0,
        )
    }

    pub(super) fn probe_candidates_site<'e>(
        &self,
        stmt: StmtSite<'e>,
    ) -> Vec<(Operand<'e>, bool, Vec<String>)> {
        resolve_recovery::probe_candidates(&self.resolve(), &self.shared.gated[self.module], stmt.0)
            .into_iter()
            .map(|candidate| {
                (
                    Operand::Expr(candidate.expr),
                    candidate.condition,
                    candidate.poisoned,
                )
            })
            .collect()
    }

    pub(super) fn loop_deletions<'e>(
        &self,
        body: StmtSlice<'e>,
    ) -> (HashSet<&'e str>, HashSet<&'e str>) {
        let model = &self.model;
        let deleted = deletions::in_loop(body.0, &|call| analysis::never(model, call));
        (deleted.repeated, deleted.broken)
    }

    pub(super) fn for_generator_site(
        &mut self,
        hir_body: &HirBody,
        stmt_id: StmtId,
        stmt: ForLoopSite<'_>,
        body_id: BlockId,
        orelse_id: BlockId,
    ) -> Result<()> {
        let Expr::Generator(generator) = stmt.0.iter.as_ref() else {
            bail!(
                "{}: expected generator expression",
                self.location(stmt.0.start())
            );
        };
        self.for_generator(
            hir_body,
            stmt_id,
            crate::hir::nodes::ForNode::from_ast(stmt.0),
            crate::hir::nodes::GeneratorNode::from_ast(generator),
            body_id,
            orelse_id,
        )
    }

    pub(super) fn stored_generator_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let Operand::Expr(Expr::Generator(generator)) = operand else {
            bail!(
                "{}: expected generator expression",
                self.location(operand.start())
            );
        };
        self.stored_generator(crate::hir::nodes::GeneratorNode::from_ast(generator))
    }

    pub(super) fn condition_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let Operand::Expr(expr) = operand else {
            bail!(
                "{}: expected condition expression",
                self.location(operand.start())
            );
        };
        self.condition(expr)
    }

    pub(super) fn bind_named_operand(
        &mut self,
        before: &HashSet<String>,
        operand: &Operand,
        branch: Option<bool>,
    ) {
        if let Operand::Expr(expr) = operand {
            self.bind_named(before, ExprNode::from_ast(expr), branch);
        }
    }

    pub(super) fn assign_target_operand(
        &mut self,
        target: &Operand,
        value: TokenStream,
        source: Source,
    ) -> Result<()> {
        let Operand::Expr(target) = target else {
            bail!(
                "{}: expected assignment target",
                self.location(target.start())
            );
        };
        self.assign_target(target, value, source)
    }

    pub(super) fn bind_item_operand(&mut self, target: &Operand) -> Result<()> {
        let Operand::Expr(target) = target else {
            bail!(
                "{}: expected assignment target",
                self.location(target.start())
            );
        };
        if let Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) = target {
            let nodes: Vec<_> = elts.iter().map(ExprNode::from_ast).collect();
            self.unpack(&nodes, &quote!(item))
        } else {
            self.assign_target(target, quote!(item), Source::Boxed)
        }
    }

    pub(super) fn class_reference_name(&mut self, name: &ExprName) -> Result<Option<Typed>> {
        self.class_reference(&Operand::Expr(&Expr::Name(name.clone())))
    }

    pub(super) fn names_class_parameter_operand(&self, operand: &Operand) -> bool {
        let Operand::Expr(Expr::Name(name)) = operand else {
            return false;
        };
        let parsed = &self.program.modules[self.module].parsed;
        self.class_parameter.as_ref().is_some_and(|parameter| {
            analysis::names_parameter(&self.model, parsed, name, parameter.range)
        })
    }

    pub(super) fn can_read_class_parameter_operand(&self, operand: &Operand) -> bool {
        let Operand::Expr(Expr::Name(name)) = operand else {
            return false;
        };
        let parsed = &self.program.modules[self.module].parsed;
        self.class_parameter.as_ref().is_some_and(|parameter| {
            analysis::can_read_parameter(
                &self.model,
                parsed,
                name,
                &Identifier::new(parameter.name.clone(), parameter.range),
            )
        })
    }

    pub(super) fn builtin_class_operand(
        &self,
        operand: &Operand,
    ) -> Option<(TokenStream, BuiltinClassAction)> {
        let Operand::Expr(expr) = operand else {
            return None;
        };
        let class = builtin_class_tokens(&self.model, expr)?;
        let action = builtin_class_action(&self.model, expr);
        Some((class, action))
    }

    pub(super) fn aliased_builtin_class_operand(
        &self,
        operand: &Operand,
    ) -> Option<(TokenStream, BuiltinClassAction)> {
        let Operand::Expr(expr) = operand else {
            return None;
        };
        let (module, builtin) = self.program.aliased_builtin(self.module, expr)?;
        let model = &self.program.modules[module].model;
        let class = builtin_class_tokens(model, builtin).expect("the alias names a built-in class");
        let action = builtin_class_action(model, builtin);
        Some((class, action))
    }

    pub(super) fn has_aliased_builtin_operand(&self, operand: &Operand) -> bool {
        matches!(
            operand,
            Operand::Expr(expr) if self.program.aliased_builtin(self.module, expr).is_some()
        )
    }

    pub(super) fn is_poisoned_name_operand(&self, operand: &Operand) -> bool {
        matches!(operand, Operand::Expr(Expr::Name(name)) if self.poisoned.contains(name.id.as_str()))
    }

    pub(super) fn program_names_class_statically(&self, operand: &Operand) -> bool {
        matches!(
            operand,
            Operand::Expr(expr) if self.program.names_class_statically(self.module, expr)
        )
    }

    pub(super) fn undeclared_class_value_operand(
        &mut self,
        operand: &Operand,
        ty: RustType,
    ) -> Result<Typed> {
        self.undeclared_class(operand, ty)
    }

    pub(super) fn alias_guard_operand(&mut self, operand: &Operand) -> Result<Option<TokenStream>> {
        let Operand::Expr(expr) = operand else {
            return Ok(None);
        };
        match expr {
            Expr::Name(name) => self.guard(NameNode::from_ast(name)),
            Expr::Attribute(attr) => self
                .attribute_checks(crate::hir::nodes::AttrNode::from_ast(attr))
                .map(Some),
            _ => Ok(None),
        }
    }

    pub(super) fn specializes_operand(&self, operand: &Operand) -> bool {
        matches!(operand, Operand::Expr(expr) if specializes(&self.model, expr))
    }

    pub(super) fn held_classes_operand(&self, operand: &Operand) -> Option<Vec<usize>> {
        let Operand::Expr(expr) = operand else {
            return None;
        };
        let ty = expr.inferred_type(&self.model)?;
        self.classes
            .held(&self.program.classes, &self.model, ty, self.class)
    }

    pub(super) fn only_inspects<'e>(&mut self, exprs: impl IntoIterator<Item = &'e Expr>) {
        for expr in exprs {
            Rc::make_mut(&mut self.uncalled).insert(expr.range());
            if let Expr::Tuple(_) | Expr::List(_) | Expr::Set(_) = expr {
                let items = match expr {
                    Expr::Tuple(tuple) => &tuple.elts,
                    Expr::List(list) => &list.elts,
                    Expr::Set(set) => &set.elts,
                    _ => unreachable!("a display"),
                };
                self.only_inspects(items);
            }
        }
    }

    pub(super) fn only_inspects_operand(&mut self, operand: &Operand) {
        if let Operand::Expr(expr) = operand {
            self.only_inspects([*expr]);
        }
    }

    pub(super) fn check_origin_operand(&self, operand: &Operand) -> Result<()> {
        if let Operand::Expr(expr) = operand {
            self.check_origin(expr)?;
        }
        Ok(())
    }

    pub(super) fn unbound_call_site(
        &mut self,
        call: CallSite<'_>,
        guard: Option<TokenStream>,
        class: usize,
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        self.unbound_call(call.0, guard, class, name, inferred)
    }

    pub(super) fn call_decorated_site(
        &mut self,
        call: CallSite<'_>,
        name: &str,
        receiver: &Operand,
        class: TokenStream,
        selector: Selector,
        inferred: RustType,
    ) -> Result<Typed> {
        let Operand::Expr(receiver) = receiver else {
            bail!(
                "{}: expected class receiver",
                self.location(receiver.start())
            );
        };
        self.call_decorated(call.0, name, (receiver, (class, selector)), inferred)
    }

    pub(super) fn invoke_dispatched_site(
        &mut self,
        call: CallSite<'_>,
        label: &str,
        receiver: &Operand,
        class: TokenStream,
        selector: Selector,
        targets: &[Callee],
    ) -> Result<Typed> {
        let Operand::Expr(receiver) = receiver else {
            bail!(
                "{}: expected class receiver",
                self.location(receiver.start())
            );
        };
        self.invoke_dispatched(
            CallNode::from_ast(call.0),
            label,
            (ExprNode::from_ast(receiver), (class, selector)),
            targets,
        )
    }

    pub(super) fn passing_site(&mut self, call: CallSite<'_>) -> Result<Passing> {
        self.passing(CallNode::from_ast(call.0))
    }

    pub(super) fn coroutine_method_target<'e>(
        &self,
        operand: &Operand<'e>,
    ) -> Option<(TextRange, Operand<'e>, &'e str)> {
        let Operand::Expr(Expr::Attribute(attr)) = operand else {
            return None;
        };
        if !matches!(self.ty(attr.value.as_ref()), Ok(RustType::Coroutine)) {
            return None;
        }
        Some((attr.range(), Operand::Expr(&attr.value), attr.attr.as_str()))
    }
}

fn builtin_class_tokens(model: &Model, expr: &Expr) -> Option<TokenStream> {
    match resolve_classes::builtin_class(model, expr)? {
        BuiltinClass::Builtin(class) => {
            let class = format_ident!("{class}");
            Some(quote!(rt::Class::#class))
        }
        BuiltinClass::Exception(kind) => {
            let kind = format_ident!("{kind}");
            Some(quote!(rt::Class::Program(rt::ExceptionKind::#kind.class())))
        }
    }
}

fn builtin_class_action(model: &Model, name: &Expr) -> BuiltinClassAction {
    if analysis::builtin(model, name, "type") {
        BuiltinClassAction::Type
    } else if analysis::builtin_class(model, name) == Some("Dict") {
        BuiltinClassAction::Dict
    } else {
        BuiltinClassAction::Other
    }
}
