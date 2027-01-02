//! Frontend-independent, arena-backed Python syntax tables.
//!
//! `SyntaxArena` stores pure `'static` syntax data indexed by the same
//! [`crate::handles`] IDs as the frontend's `NodeArena`. Code generation reads
//! syntax through lightweight views (`ExprNode`, `CallNode`, `PatternNode`, …)
//! without importing `ruff_python_ast` or adding AST methods to the `Frontend`
//! trait.

use std::collections::HashMap;

use la_arena::Arena;

use crate::expr::{ExprId, HirConversion, HirExpr, HirExprNode, HirFStringPart};
pub use crate::expr::{HirNumber, HirSingleton};
use crate::handles::{
    AliasHandle, AssertHandle, AssignHandle, AttrHandle, AugAssignHandle, AwaitHandle, BinOpHandle,
    BoolOpHandle, BytesHandle, CallHandle, ClassDefHandle, CompareHandle, ComprehensionHandle,
    DecoratorHandle, DictCompHandle, DictHandle, ExceptHandlerHandle, ExprHandle, ForHandle,
    FunctionDefHandle, GeneratorHandle, IfExpHandle, ImportFromHandle, ImportHandle, KeywordHandle,
    LambdaHandle, ListCompHandle, ListHandle, MatchClassHandle, MatchMapHandle, MatchOrHandle,
    MatchSeqHandle, NameHandle, NamedExprHandle, ParamWithDefaultHandle, ParameterHandle,
    PatternHandle, RaiseHandle, SetCompHandle, SetHandle, StarredHandle, StmtHandle,
    StmtSliceHandle, StringHandle, SubscriptHandle, TryHandle, TupleHandle, UnaryOpHandle,
    WhileHandle, WithHandle, WithItemHandle, YieldFromHandle, YieldHandle,
};
use crate::ops::{HirBoolOp, HirCmpOp, HirOperator, HirUnaryOp};
use crate::query::TypedNode;
use crate::span::{Offset, Span, Spanned};

/// Owned, `'static` syntax arena populated in lockstep with the frontend's
/// `NodeArena` so every handle ID indexes both arenas identically.
#[derive(Clone, Debug, Default)]
pub struct SyntaxArena {
    pub exprs: Vec<ExprData>,
    pub names: Vec<NameData>,
    pub name_exprs: HashMap<u32, ExprHandle>,
    pub attrs: Vec<AttrData>,
    pub calls: Vec<CallData>,
    pub starred: Vec<StarredData>,
    pub lambdas: Vec<LambdaData>,
    pub function_defs: Vec<FunctionDefData>,
    pub parameters: Vec<ParameterData>,
    pub params_with_default: Vec<ParamWithDefaultData>,
    pub keywords: Vec<KeywordData>,
    pub comprehensions: Vec<ComprehensionData>,
    pub list_comps: Vec<CompData>,
    pub set_comps: Vec<CompData>,
    pub dict_comps: Vec<DictCompData>,
    pub generators: Vec<CompData>,
    pub fors: Vec<ForData>,
    pub whiles: Vec<WhileData>,
    pub stmt_slices: Vec<Vec<StmtHandle>>,
    pub patterns: Vec<PatternData>,
    pub match_seqs: Vec<MatchSeqData>,
    pub match_maps: Vec<MatchMapData>,
    pub match_classes: Vec<MatchClassData>,
    pub match_ors: Vec<MatchOrData>,
    pub import_froms: Vec<ImportFromData>,
    pub aliases: Vec<AliasData>,
    pub raises: Vec<RaiseData>,
    pub asserts: Vec<AssertData>,
    pub tries: Vec<TryData>,
    pub withs: Vec<WithData>,
    pub with_items: Vec<WithItemData>,
    pub decorators: Vec<DecoratorData>,
    pub imports: Vec<ImportData>,
    pub except_handlers: Vec<ExceptHandlerData>,
    pub class_defs: Vec<ClassDefData>,
    pub named_exprs: Vec<NamedExprData>,
    pub bool_ops: Vec<BoolOpData>,
    pub subscripts: Vec<SubscriptData>,
    pub assigns: Vec<AssignData>,
    pub aug_assigns: Vec<AugAssignData>,
    pub stmts: Vec<StmtData>,
    pub strings: Vec<String>,
    pub bytes: Vec<Vec<u8>>,
    pub yield_froms: Vec<ExprHandle>,
    pub yields: Vec<Option<ExprHandle>>,
    pub awaits: Vec<ExprHandle>,
}

/// Lowered syntax payload for an [`ExprHandle`].
#[derive(Clone, Debug)]
pub struct ExprData {
    pub kind: ExprKind,
    pub is_constant: bool,
}

impl Default for ExprData {
    fn default() -> Self {
        Self {
            kind: ExprKind::Other,
            is_constant: false,
        }
    }
}

/// F-string element stored in [`ExprKind::FString`].
#[derive(Clone, Debug)]
pub enum SyntaxFStringPart {
    Literal(String),
    Field {
        expr: ExprHandle,
        debug_text: Option<String>,
        conversion: HirConversion,
        format_spec: Option<Vec<SyntaxFStringPart>>,
    },
}

/// Pure, `'static` expression syntax kind.
#[derive(Clone, Debug)]
pub enum ExprKind {
    Name(NameHandle),
    Number(HirNumber),
    String {
        value: String,
        raw: StringHandle,
    },
    Bytes {
        raw: BytesHandle,
    },
    Bool(bool),
    None,
    Ellipsis,
    UnaryOp {
        op: HirUnaryOp,
        operand: ExprHandle,
        raw: UnaryOpHandle,
    },
    BinOp {
        left: ExprHandle,
        op: HirOperator,
        right: ExprHandle,
        raw: BinOpHandle,
    },
    BoolOp(BoolOpHandle),
    Compare {
        ops: Vec<HirCmpOp>,
        left: ExprHandle,
        comparators: Vec<ExprHandle>,
        raw: CompareHandle,
    },
    IfExp {
        test: ExprHandle,
        body: ExprHandle,
        orelse: ExprHandle,
        raw: IfExpHandle,
    },
    Named(NamedExprHandle),
    List {
        elts: Vec<ExprHandle>,
        raw: ListHandle,
    },
    Tuple {
        elts: Vec<ExprHandle>,
        raw: TupleHandle,
    },
    Set {
        elts: Vec<ExprHandle>,
        raw: SetHandle,
    },
    Dict {
        items: Vec<(Option<ExprHandle>, ExprHandle)>,
        raw: DictHandle,
    },
    Subscript(SubscriptHandle),
    Slice {
        lower: Option<ExprHandle>,
        upper: Option<ExprHandle>,
        step: Option<ExprHandle>,
    },
    Attribute(AttrHandle),
    Call(CallHandle),
    Lambda(LambdaHandle),
    Starred(StarredHandle),
    ListComp(ListCompHandle),
    SetComp(SetCompHandle),
    DictComp(DictCompHandle),
    Generator(GeneratorHandle),
    Await {
        value: ExprHandle,
        raw: AwaitHandle,
    },
    Yield {
        value: Option<ExprHandle>,
        raw: YieldHandle,
    },
    YieldFrom {
        value: ExprHandle,
        raw: YieldFromHandle,
    },
    FString(Vec<SyntaxFStringPart>),
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct NameData {
    pub id: String,
}

#[derive(Clone, Debug)]
pub struct AttrData {
    pub value: ExprHandle,
    pub attr: String,
    pub is_load: bool,
}

#[derive(Clone, Debug)]
pub struct CallData {
    pub func: ExprHandle,
    pub args: Vec<ExprHandle>,
    pub keywords: Vec<KeywordHandle>,
}

#[derive(Clone, Debug)]
pub struct StarredData {
    pub value: ExprHandle,
}

#[derive(Clone, Debug)]
pub struct LambdaData {
    pub posonly_count: usize,
    pub non_variadic_params: Vec<ParamWithDefaultHandle>,
    pub body: ExprHandle,
}

#[derive(Clone, Debug)]
pub struct FunctionDefData {
    pub name: String,
    pub name_range: Span,
    pub is_async: bool,
    pub decorators: Vec<DecoratorHandle>,
    pub returns: Option<ExprHandle>,
    pub parameters: Vec<ParameterHandle>,
    pub all_params: Vec<(ParameterHandle, bool)>,
    pub non_variadic_defaults: Vec<ExprHandle>,
    pub non_variadic_param_defaults: Vec<Option<ExprHandle>>,
    pub signature_annotations: Vec<ExprHandle>,
    pub setter_annotation: Option<ExprHandle>,
}

#[derive(Clone, Debug)]
pub struct ParameterData {
    pub name: String,
    pub name_range: Span,
    pub annotation: Option<ExprHandle>,
}

#[derive(Clone, Debug)]
pub struct ParamWithDefaultData {
    pub name: String,
    pub default: Option<ExprHandle>,
}

#[derive(Clone, Debug)]
pub struct KeywordData {
    pub arg: Option<String>,
    pub value: ExprHandle,
}

#[derive(Clone, Debug)]
pub struct ComprehensionData {
    pub target: ExprHandle,
    pub iterable: ExprHandle,
    pub is_async: bool,
    pub ifs: Vec<ExprHandle>,
}

#[derive(Clone, Debug)]
pub struct CompData {
    pub elt: ExprHandle,
    pub generators: Vec<ComprehensionHandle>,
}

#[derive(Clone, Debug)]
pub struct DictCompData {
    pub key: ExprHandle,
    pub value: ExprHandle,
    pub generators: Vec<ComprehensionHandle>,
}

#[derive(Clone, Debug)]
pub struct ForData {
    pub is_async: bool,
    pub target: ExprHandle,
    pub iterable: ExprHandle,
    pub body: StmtSliceHandle,
    pub has_orelse: bool,
}

#[derive(Clone, Debug)]
pub struct WhileData {
    pub is_endless: bool,
    pub test: ExprHandle,
    pub body: StmtSliceHandle,
    pub has_orelse: bool,
}

#[derive(Clone, Debug)]
pub enum PatternData {
    Value(ExprHandle),
    Singleton(HirSingleton),
    Sequence(MatchSeqHandle),
    Mapping(MatchMapHandle),
    As {
        pattern: Option<PatternHandle>,
        name: Option<(String, Span)>,
    },
    Or(MatchOrHandle),
    Class(MatchClassHandle),
    Star(Option<String>),
}

#[derive(Clone, Debug)]
pub struct MatchSeqData {
    pub patterns: Vec<PatternHandle>,
}

#[derive(Clone, Debug)]
pub struct MatchMapData {
    pub keys: Vec<ExprHandle>,
    pub patterns: Vec<PatternHandle>,
    pub rest: Option<(String, Span)>,
}

#[derive(Clone, Debug)]
pub struct MatchClassData {
    pub cls: ExprHandle,
    pub positionals: Vec<PatternHandle>,
    pub keyword_attrs: Vec<String>,
    pub keyword_patterns: Vec<PatternHandle>,
}

#[derive(Clone, Debug)]
pub struct MatchOrData {
    pub patterns: Vec<PatternHandle>,
}

#[derive(Clone, Debug)]
pub struct ImportFromData {
    pub module: Option<String>,
    pub level: u32,
    pub is_lazy: bool,
    pub names: Vec<AliasHandle>,
}

#[derive(Clone, Debug)]
pub struct AliasData {
    pub name: String,
    pub asname: Option<(String, Span)>,
    pub bound_name: String,
    pub bound_name_from: String,
}

#[derive(Clone, Debug)]
pub struct RaiseData {
    pub exc: Option<ExprHandle>,
    pub cause: Option<ExprHandle>,
}

#[derive(Clone, Debug)]
pub struct AssertData {
    pub test: ExprHandle,
    pub msg: Option<ExprHandle>,
}

#[derive(Clone, Debug)]
pub struct TryData {
    pub is_star: bool,
    pub body: StmtSliceHandle,
    pub has_handlers: bool,
    pub has_finalbody: bool,
    pub handler_names: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct WithData {
    pub is_async: bool,
    pub body: StmtSliceHandle,
    pub items: Vec<WithItemHandle>,
}

#[derive(Clone, Debug)]
pub struct WithItemData {
    pub context_expr: ExprHandle,
    pub optional_vars: Option<ExprHandle>,
}

#[derive(Clone, Debug)]
pub struct DecoratorData {
    pub expression: ExprHandle,
}

#[derive(Clone, Debug)]
pub struct ImportData {
    pub is_lazy: bool,
    pub names: Vec<AliasHandle>,
}

#[derive(Clone, Debug)]
pub struct ExceptHandlerData {
    pub type_: Option<ExprHandle>,
    pub name: Option<(String, Span)>,
    pub body: StmtSliceHandle,
}

#[derive(Clone, Debug)]
pub struct ClassDefData {
    pub name: String,
    pub name_range: Span,
    pub bases: Vec<ExprHandle>,
    pub decorators: Vec<DecoratorHandle>,
    pub body: Vec<StmtHandle>,
    pub keywords: Vec<KeywordHandle>,
}

#[derive(Clone, Debug)]
pub struct NamedExprData {
    pub target: ExprHandle,
    pub value: ExprHandle,
}

#[derive(Clone, Debug)]
pub struct BoolOpData {
    pub op: HirBoolOp,
    pub values: Vec<ExprHandle>,
}

#[derive(Clone, Debug)]
pub struct SubscriptData {
    pub value: ExprHandle,
    pub slice: ExprHandle,
    pub slice_bounds: Option<[Option<ExprHandle>; 3]>,
}

#[derive(Clone, Debug)]
pub struct AssignData {
    pub targets: Vec<ExprHandle>,
    pub value: ExprHandle,
}

#[derive(Clone, Debug)]
pub struct AugAssignData {
    pub target: ExprHandle,
    pub value: ExprHandle,
    pub op: HirOperator,
}

#[derive(Clone, Debug, Default)]
pub enum StmtData {
    Assign(AssignHandle),
    AnnAssign {
        target: ExprHandle,
        annotation: ExprHandle,
        value: Option<ExprHandle>,
    },
    FunctionDef(FunctionDefHandle),
    Import(ImportHandle),
    ImportFrom(ImportFromHandle),
    Pass,
    StringExpr,
    #[default]
    Other,
}

impl SyntaxArena {
    /// Lower `handle` one level deep into `arena` without touching `ruff_python_ast`.
    #[expect(
        clippy::too_many_lines,
        reason = "dispatches over every ExprKind variant"
    )]
    pub fn lower_shallow(&self, arena: &mut Arena<HirExprNode>, handle: ExprHandle) -> ExprId {
        let leaf = |arena: &mut Arena<HirExprNode>, child: ExprHandle| {
            arena.alloc(HirExprNode {
                range: child.span(),
                ty: None,
                kind: HirExpr::Unsupported,
                ast: child,
            })
        };
        let data = &self.exprs[handle.raw_id() as usize];
        let kind = match &data.kind {
            ExprKind::Name(raw) => HirExpr::Name {
                id: self.names[raw.raw_id() as usize].id.clone(),
                raw: *raw,
            },
            ExprKind::Number(n) => HirExpr::Number(n.clone()),
            ExprKind::String { raw, .. } => HirExpr::String(*raw),
            ExprKind::Bytes { raw } => HirExpr::Bytes(*raw),
            ExprKind::Bool(v) => HirExpr::Bool(*v),
            ExprKind::None => HirExpr::None,
            ExprKind::Ellipsis => HirExpr::Ellipsis,
            ExprKind::UnaryOp { op, operand, raw } => HirExpr::UnaryOp {
                op: *op,
                operand: leaf(arena, *operand),
                raw: *raw,
            },
            ExprKind::BinOp {
                left,
                op,
                right,
                raw,
            } => HirExpr::BinOp {
                left: leaf(arena, *left),
                op: *op,
                right: leaf(arena, *right),
                raw: *raw,
            },
            ExprKind::BoolOp(raw) => {
                let d = &self.bool_ops[raw.raw_id() as usize];
                HirExpr::BoolOp {
                    op: d.op,
                    values: d.values.iter().map(|&v| leaf(arena, v)).collect(),
                    raw: *raw,
                }
            }
            ExprKind::Compare {
                ops,
                left,
                comparators,
                raw,
            } => {
                let mut operands = Vec::with_capacity(1 + comparators.len());
                operands.push(leaf(arena, *left));
                operands.extend(comparators.iter().map(|&c| leaf(arena, c)));
                HirExpr::Compare {
                    ops: ops.clone(),
                    operands,
                    raw: *raw,
                }
            }
            ExprKind::IfExp {
                test,
                body,
                orelse,
                raw,
            } => HirExpr::IfExp {
                test: leaf(arena, *test),
                body: leaf(arena, *body),
                orelse: leaf(arena, *orelse),
                raw: *raw,
            },
            ExprKind::Named(raw) => {
                let d = &self.named_exprs[raw.raw_id() as usize];
                HirExpr::Named {
                    target: leaf(arena, d.target),
                    value: leaf(arena, d.value),
                    raw: *raw,
                }
            }
            ExprKind::List { elts, raw } => HirExpr::List {
                elts: elts.iter().map(|&e| leaf(arena, e)).collect(),
                raw: *raw,
            },
            ExprKind::Tuple { elts, raw } => HirExpr::Tuple {
                elts: elts.iter().map(|&e| leaf(arena, e)).collect(),
                raw: *raw,
            },
            ExprKind::Set { elts, raw } => HirExpr::Set {
                elts: elts.iter().map(|&e| leaf(arena, e)).collect(),
                raw: *raw,
            },
            ExprKind::Dict { items, raw } => HirExpr::Dict {
                items: items
                    .iter()
                    .map(|&(k, v)| (k.map(|k| leaf(arena, k)), leaf(arena, v)))
                    .collect(),
                raw: *raw,
            },
            ExprKind::Subscript(raw) => {
                let d = &self.subscripts[raw.raw_id() as usize];
                HirExpr::Subscript {
                    value: leaf(arena, d.value),
                    slice: leaf(arena, d.slice),
                    raw: *raw,
                }
            }
            ExprKind::Slice { lower, upper, step } => HirExpr::Slice {
                lower: lower.map(|e| leaf(arena, e)),
                upper: upper.map(|e| leaf(arena, e)),
                step: step.map(|e| leaf(arena, e)),
            },
            ExprKind::Attribute(raw) => {
                let d = &self.attrs[raw.raw_id() as usize];
                HirExpr::Attribute {
                    value: leaf(arena, d.value),
                    attr: d.attr.clone(),
                    raw: *raw,
                }
            }
            ExprKind::Call(raw) => {
                let d = &self.calls[raw.raw_id() as usize];
                HirExpr::Call {
                    func: leaf(arena, d.func),
                    args: d.args.iter().map(|&a| leaf(arena, a)).collect(),
                    keywords: d
                        .keywords
                        .iter()
                        .map(|&k| leaf(arena, self.keywords[k.raw_id() as usize].value))
                        .collect(),
                    raw: *raw,
                }
            }
            ExprKind::Lambda(raw) => {
                let d = &self.lambdas[raw.raw_id() as usize];
                HirExpr::Lambda {
                    body: leaf(arena, d.body),
                    raw: *raw,
                }
            }
            ExprKind::Starred(raw) => {
                let d = &self.starred[raw.raw_id() as usize];
                HirExpr::Starred {
                    value: leaf(arena, d.value),
                    raw: *raw,
                }
            }
            ExprKind::ListComp(raw) => {
                let d = &self.list_comps[raw.raw_id() as usize];
                HirExpr::ListComp {
                    elt: leaf(arena, d.elt),
                    raw: *raw,
                }
            }
            ExprKind::SetComp(raw) => {
                let d = &self.set_comps[raw.raw_id() as usize];
                HirExpr::SetComp {
                    elt: leaf(arena, d.elt),
                    raw: *raw,
                }
            }
            ExprKind::DictComp(raw) => {
                let d = &self.dict_comps[raw.raw_id() as usize];
                HirExpr::DictComp {
                    key: Some(leaf(arena, d.key)),
                    value: leaf(arena, d.value),
                    raw: *raw,
                }
            }
            ExprKind::Generator(raw) => {
                let d = &self.generators[raw.raw_id() as usize];
                HirExpr::GeneratorExp {
                    elt: leaf(arena, d.elt),
                    raw: *raw,
                }
            }
            ExprKind::Await { value, raw } => HirExpr::Await {
                value: leaf(arena, *value),
                raw: *raw,
            },
            ExprKind::Yield { value, raw } => HirExpr::Yield {
                value: value.map(|v| leaf(arena, v)),
                raw: *raw,
            },
            ExprKind::YieldFrom { value, raw } => HirExpr::YieldFrom {
                value: leaf(arena, *value),
                raw: *raw,
            },
            ExprKind::FString(parts) => HirExpr::FString {
                parts: lower_fstring_parts(arena, parts, &leaf),
            },
            ExprKind::Other => HirExpr::Unsupported,
        };
        arena.alloc(HirExprNode {
            range: handle.span(),
            ty: None,
            kind,
            ast: handle,
        })
    }

    /// Borrow a typed view of an expression.
    #[must_use]
    pub const fn expr(&self, handle: ExprHandle) -> ExprNode<'_> {
        ExprNode {
            arena: self,
            handle,
        }
    }

    /// Borrow a typed view of a name expression.
    #[must_use]
    pub const fn name(&self, handle: NameHandle) -> NameNode<'_> {
        NameNode {
            arena: self,
            handle,
        }
    }

    /// Borrow a typed view of an attribute expression.
    #[must_use]
    pub const fn attr(&self, handle: AttrHandle) -> AttrNode<'_> {
        AttrNode {
            arena: self,
            handle,
        }
    }

    /// Borrow a typed view of a call expression.
    #[must_use]
    pub const fn call(&self, handle: CallHandle) -> CallNode<'_> {
        CallNode {
            arena: self,
            handle,
        }
    }

    /// Borrow a typed view of a statement.
    #[must_use]
    pub const fn stmt(&self, handle: StmtHandle) -> StmtNode<'_> {
        StmtNode {
            arena: self,
            handle,
        }
    }

    /// Borrow a typed view of a function definition.
    #[must_use]
    pub const fn function_def(&self, handle: FunctionDefHandle) -> FunctionDefNode<'_> {
        FunctionDefNode {
            arena: self,
            handle,
        }
    }

    /// Borrow a typed view of a class definition.
    #[must_use]
    pub const fn class_def(&self, handle: ClassDefHandle) -> ClassDefNode<'_> {
        ClassDefNode {
            arena: self,
            handle,
        }
    }

    /// Borrow a typed view of a pattern.
    #[must_use]
    pub const fn pattern(&self, handle: PatternHandle) -> PatternNode<'_> {
        PatternNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn starred(&self, handle: StarredHandle) -> StarredNode<'_> {
        StarredNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn lambda(&self, handle: LambdaHandle) -> LambdaNode<'_> {
        LambdaNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub fn expr_for_name(&self, handle: NameHandle) -> Option<ExprNode<'_>> {
        self.name_exprs
            .get(&handle.raw_id())
            .map(|&expr| ExprNode::new(self, expr))
    }

    #[must_use]
    pub const fn list_comp(&self, handle: ListCompHandle) -> ListCompNode<'_> {
        ListCompNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn set_comp(&self, handle: SetCompHandle) -> SetCompNode<'_> {
        SetCompNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn dict_comp(&self, handle: DictCompHandle) -> DictCompNode<'_> {
        DictCompNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn generator(&self, handle: GeneratorHandle) -> GeneratorNode<'_> {
        GeneratorNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn r#for(&self, handle: ForHandle) -> ForNode<'_> {
        ForNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn r#while(&self, handle: WhileHandle) -> WhileNode<'_> {
        WhileNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn raise(&self, handle: RaiseHandle) -> RaiseNode<'_> {
        RaiseNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn assert(&self, handle: AssertHandle) -> AssertNode<'_> {
        AssertNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn r#try(&self, handle: TryHandle) -> TryNode<'_> {
        TryNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn with(&self, handle: WithHandle) -> WithNode<'_> {
        WithNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn except_handler(&self, handle: ExceptHandlerHandle) -> ExceptHandlerNode<'_> {
        ExceptHandlerNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn named_expr(&self, handle: NamedExprHandle) -> NamedExprNode<'_> {
        NamedExprNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn bool_op(&self, handle: BoolOpHandle) -> BoolOpNode<'_> {
        BoolOpNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn subscript(&self, handle: SubscriptHandle) -> SubscriptNode<'_> {
        SubscriptNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn assign(&self, handle: AssignHandle) -> AssignNode<'_> {
        AssignNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub const fn aug_assign(&self, handle: AugAssignHandle) -> AugAssignNode<'_> {
        AugAssignNode {
            arena: self,
            handle,
        }
    }

    #[must_use]
    pub fn string_value(&self, handle: StringHandle) -> &str {
        &self.strings[handle.raw_id() as usize]
    }

    #[must_use]
    pub fn bytes_value(&self, handle: BytesHandle) -> &[u8] {
        &self.bytes[handle.raw_id() as usize]
    }

    #[must_use]
    pub fn yield_from_value(&self, handle: YieldFromHandle) -> ExprNode<'_> {
        self.expr(self.yield_froms[handle.raw_id() as usize])
    }

    #[must_use]
    pub fn yield_value(&self, handle: YieldHandle) -> Option<ExprNode<'_>> {
        self.yields[handle.raw_id() as usize].map(|e| self.expr(e))
    }

    #[must_use]
    pub fn await_value(&self, handle: AwaitHandle) -> ExprNode<'_> {
        self.expr(self.awaits[handle.raw_id() as usize])
    }

    /// Return the signed integer literal value of `expr`, if it is one (including unary `+`/`-`).
    #[must_use]
    pub fn signed_literal(&self, handle: ExprHandle) -> Option<i64> {
        let (literal, negative) = match &self.exprs[handle.raw_id() as usize].kind {
            ExprKind::UnaryOp {
                op: op @ (HirUnaryOp::USub | HirUnaryOp::UAdd),
                operand,
                ..
            } => (*operand, *op == HirUnaryOp::USub),
            _ => (handle, false),
        };
        let ExprKind::Number(HirNumber::Int { value, text }) =
            &self.exprs[literal.raw_id() as usize].kind
        else {
            return None;
        };
        if negative && text.parse::<u64>().ok() == Some(i64::MIN.unsigned_abs()) {
            return Some(i64::MIN);
        }
        value.map(|v| if negative { -v } else { v })
    }
}

fn lower_fstring_parts(
    arena: &mut Arena<HirExprNode>,
    parts: &[SyntaxFStringPart],
    leaf: &impl Fn(&mut Arena<HirExprNode>, ExprHandle) -> ExprId,
) -> Vec<HirFStringPart> {
    parts
        .iter()
        .map(|part| match part {
            SyntaxFStringPart::Literal(s) => HirFStringPart::Literal(s.clone()),
            SyntaxFStringPart::Field {
                expr,
                debug_text,
                conversion,
                format_spec,
            } => HirFStringPart::Field {
                expr: leaf(arena, *expr),
                debug_text: debug_text.clone(),
                conversion: *conversion,
                format_spec: format_spec
                    .as_deref()
                    .map(|spec| lower_fstring_parts(arena, spec, leaf)),
            },
        })
        .collect()
}

macro_rules! define_node_view {
    ($name:ident, $handle:ty) => {
        #[derive(Clone, Copy)]
        pub struct $name<'a> {
            pub arena: &'a SyntaxArena,
            pub handle: $handle,
        }

        impl<'a> $name<'a> {
            #[must_use]
            pub const fn new(arena: &'a SyntaxArena, handle: $handle) -> Self {
                Self { arena, handle }
            }

            #[must_use]
            pub const fn handle(self) -> $handle {
                self.handle
            }
        }

        impl Spanned for $name<'_> {
            fn span(&self) -> Span {
                self.handle.span()
            }
        }
    };
}

define_node_view!(ExprNode, ExprHandle);
define_node_view!(NameNode, NameHandle);
define_node_view!(AttrNode, AttrHandle);
define_node_view!(CallNode, CallHandle);
define_node_view!(StarredNode, StarredHandle);
define_node_view!(LambdaNode, LambdaHandle);
define_node_view!(FunctionDefNode, FunctionDefHandle);
define_node_view!(ParameterNode, ParameterHandle);
define_node_view!(ParamWithDefaultNode, ParamWithDefaultHandle);
define_node_view!(KeywordNode, KeywordHandle);
define_node_view!(ComprehensionNode, ComprehensionHandle);
define_node_view!(ListCompNode, ListCompHandle);
define_node_view!(SetCompNode, SetCompHandle);
define_node_view!(DictCompNode, DictCompHandle);
define_node_view!(GeneratorNode, GeneratorHandle);
define_node_view!(ForNode, ForHandle);
define_node_view!(WhileNode, WhileHandle);
define_node_view!(StmtSliceNode, StmtSliceHandle);
define_node_view!(PatternNode, PatternHandle);
define_node_view!(MatchSeqNode, MatchSeqHandle);
define_node_view!(MatchMapNode, MatchMapHandle);
define_node_view!(MatchClassNode, MatchClassHandle);
define_node_view!(MatchOrNode, MatchOrHandle);
define_node_view!(ImportFromNode, ImportFromHandle);
define_node_view!(AliasNode, AliasHandle);
define_node_view!(RaiseNode, RaiseHandle);
define_node_view!(AssertNode, AssertHandle);
define_node_view!(TryNode, TryHandle);
define_node_view!(WithNode, WithHandle);
define_node_view!(WithItemNode, WithItemHandle);
define_node_view!(DecoratorNode, DecoratorHandle);
define_node_view!(ImportNode, ImportHandle);
define_node_view!(ExceptHandlerNode, ExceptHandlerHandle);
define_node_view!(ClassDefNode, ClassDefHandle);
define_node_view!(NamedExprNode, NamedExprHandle);
define_node_view!(BoolOpNode, BoolOpHandle);
define_node_view!(SubscriptNode, SubscriptHandle);
define_node_view!(AssignNode, AssignHandle);
define_node_view!(AugAssignNode, AugAssignHandle);
define_node_view!(StmtNode, StmtHandle);

impl<'a> From<&ExprNode<'a>> for ExprNode<'a> {
    fn from(node: &ExprNode<'a>) -> Self {
        *node
    }
}

impl From<ExprNode<'_>> for TypedNode {
    fn from(n: ExprNode<'_>) -> Self {
        Self::Expr(n.handle)
    }
}
impl From<&ExprNode<'_>> for TypedNode {
    fn from(n: &ExprNode<'_>) -> Self {
        Self::Expr(n.handle)
    }
}
impl From<NameNode<'_>> for TypedNode {
    fn from(n: NameNode<'_>) -> Self {
        Self::Name(n.handle)
    }
}
impl From<&NameNode<'_>> for TypedNode {
    fn from(n: &NameNode<'_>) -> Self {
        Self::Name(n.handle)
    }
}
impl From<AttrNode<'_>> for TypedNode {
    fn from(n: AttrNode<'_>) -> Self {
        Self::Attr(n.handle)
    }
}
impl From<&AttrNode<'_>> for TypedNode {
    fn from(n: &AttrNode<'_>) -> Self {
        Self::Attr(n.handle)
    }
}
impl From<CallNode<'_>> for TypedNode {
    fn from(n: CallNode<'_>) -> Self {
        Self::Call(n.handle)
    }
}
impl From<&CallNode<'_>> for TypedNode {
    fn from(n: &CallNode<'_>) -> Self {
        Self::Call(n.handle)
    }
}
impl From<LambdaNode<'_>> for TypedNode {
    fn from(n: LambdaNode<'_>) -> Self {
        Self::Lambda(n.handle)
    }
}
impl From<&LambdaNode<'_>> for TypedNode {
    fn from(n: &LambdaNode<'_>) -> Self {
        Self::Lambda(n.handle)
    }
}
impl From<FunctionDefNode<'_>> for TypedNode {
    fn from(n: FunctionDefNode<'_>) -> Self {
        Self::FunctionDef(n.handle)
    }
}
impl From<&FunctionDefNode<'_>> for TypedNode {
    fn from(n: &FunctionDefNode<'_>) -> Self {
        Self::FunctionDef(n.handle)
    }
}
impl From<ParamWithDefaultNode<'_>> for TypedNode {
    fn from(n: ParamWithDefaultNode<'_>) -> Self {
        Self::ParamWithDefault(n.handle)
    }
}
impl From<&ParamWithDefaultNode<'_>> for TypedNode {
    fn from(n: &ParamWithDefaultNode<'_>) -> Self {
        Self::ParamWithDefault(n.handle)
    }
}
impl From<AliasNode<'_>> for TypedNode {
    fn from(n: AliasNode<'_>) -> Self {
        Self::Alias(n.handle)
    }
}
impl From<&AliasNode<'_>> for TypedNode {
    fn from(n: &AliasNode<'_>) -> Self {
        Self::Alias(n.handle)
    }
}
impl From<ExceptHandlerNode<'_>> for TypedNode {
    fn from(n: ExceptHandlerNode<'_>) -> Self {
        Self::ExceptHandler(n.handle)
    }
}
impl From<&ExceptHandlerNode<'_>> for TypedNode {
    fn from(n: &ExceptHandlerNode<'_>) -> Self {
        Self::ExceptHandler(n.handle)
    }
}

/// Pattern view over [`SyntaxArena`].
pub enum HirPattern<'a> {
    Value(ExprNode<'a>),
    Singleton(HirSingleton),
    Sequence(MatchSeqNode<'a>),
    Mapping(MatchMapNode<'a>),
    As {
        pattern: Option<PatternNode<'a>>,
        name: Option<(&'a str, Span)>,
    },
    Or(MatchOrNode<'a>),
    Class(MatchClassNode<'a>),
    Star,
}

/// Import statement view over [`SyntaxArena`].
#[derive(Clone, Copy)]
pub enum ImportStmtNode<'a> {
    Import(ImportNode<'a>),
    ImportFrom(ImportFromNode<'a>),
    Other,
}

impl<'a> ExprNode<'a> {
    fn data(self) -> &'a ExprData {
        &self.arena.exprs[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn is_name(self) -> bool {
        matches!(self.data().kind, ExprKind::Name(_))
    }

    #[must_use]
    pub fn is_starred(self) -> bool {
        matches!(self.data().kind, ExprKind::Starred(_))
    }

    #[must_use]
    pub fn is_generator(self) -> bool {
        matches!(self.data().kind, ExprKind::Generator(_))
    }

    #[must_use]
    pub fn sequence_elts(self) -> Option<Vec<ExprNode<'a>>> {
        match &self.data().kind {
            ExprKind::Tuple { elts, .. } | ExprKind::List { elts, .. } => {
                Some(elts.iter().map(|&h| ExprNode::new(self.arena, h)).collect())
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn as_name(self) -> Option<NameNode<'a>> {
        match self.data().kind {
            ExprKind::Name(h) => Some(NameNode::new(self.arena, h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_attr(self) -> Option<AttrNode<'a>> {
        match self.data().kind {
            ExprKind::Attribute(h) => Some(AttrNode::new(self.arena, h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_starred(self) -> Option<StarredNode<'a>> {
        match self.data().kind {
            ExprKind::Starred(h) => Some(StarredNode::new(self.arena, h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_lambda(self) -> Option<LambdaNode<'a>> {
        match self.data().kind {
            ExprKind::Lambda(h) => Some(LambdaNode::new(self.arena, h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_call(self) -> Option<CallNode<'a>> {
        match self.data().kind {
            ExprKind::Call(h) => Some(CallNode::new(self.arena, h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn string_literal(self) -> Option<&'a str> {
        match &self.data().kind {
            ExprKind::String { value, .. } => Some(value.as_str()),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_string_literal(self) -> Option<&'a str> {
        self.string_literal()
    }

    #[must_use]
    pub fn subscript_parts(self) -> Option<(ExprNode<'a>, ExprNode<'a>)> {
        let sub = self.as_subscript()?;
        Some((sub.value(), sub.slice()))
    }

    #[must_use]
    pub fn binop_parts(self) -> Option<(ExprNode<'a>, ExprNode<'a>)> {
        match self.data().kind {
            ExprKind::BinOp { left, right, .. } => Some((
                ExprNode::new(self.arena, left),
                ExprNode::new(self.arena, right),
            )),
            _ => None,
        }
    }

    #[must_use]
    pub fn binop_with_op(self) -> Option<(ExprNode<'a>, HirOperator, ExprNode<'a>)> {
        match self.data().kind {
            ExprKind::BinOp {
                left, op, right, ..
            } => Some((
                ExprNode::new(self.arena, left),
                op,
                ExprNode::new(self.arena, right),
            )),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_boolop(self) -> Option<BoolOpNode<'a>> {
        match self.data().kind {
            ExprKind::BoolOp(h) => Some(BoolOpNode::new(self.arena, h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_unary_not(self) -> Option<ExprNode<'a>> {
        match self.data().kind {
            ExprKind::UnaryOp {
                op: HirUnaryOp::Not,
                operand,
                ..
            } => Some(ExprNode::new(self.arena, operand)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_await(self) -> Option<ExprNode<'a>> {
        match self.data().kind {
            ExprKind::Await { value, .. } => Some(ExprNode::new(self.arena, value)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_subscript(self) -> Option<SubscriptNode<'a>> {
        match self.data().kind {
            ExprKind::Subscript(h) => Some(SubscriptNode::new(self.arena, h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_boolean_literal(self) -> Option<bool> {
        match self.data().kind {
            ExprKind::Bool(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_none_literal(self) -> bool {
        matches!(self.data().kind, ExprKind::None)
    }

    #[must_use]
    pub fn is_number_literal(self) -> bool {
        matches!(self.data().kind, ExprKind::Number(_))
    }

    #[must_use]
    pub fn is_boolop(self) -> bool {
        matches!(self.data().kind, ExprKind::BoolOp(_))
    }

    #[must_use]
    pub fn is_string_literal(self) -> bool {
        matches!(self.data().kind, ExprKind::String { .. })
    }

    #[must_use]
    pub fn is_constant(self) -> bool {
        self.data().is_constant
    }

    #[must_use]
    pub fn signed_literal(self) -> Option<i64> {
        self.arena.signed_literal(self.handle)
    }

    #[must_use]
    pub fn is_call(self) -> bool {
        matches!(self.data().kind, ExprKind::Call(_))
    }

    #[must_use]
    pub fn is_sequence_target(self) -> bool {
        matches!(
            self.data().kind,
            ExprKind::Tuple { .. } | ExprKind::List { .. }
        )
    }

    #[must_use]
    pub fn as_generator(self) -> Option<GeneratorNode<'a>> {
        match self.data().kind {
            ExprKind::Generator(h) => Some(GeneratorNode::new(self.arena, h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn display_elts(self) -> Option<Vec<ExprNode<'a>>> {
        match &self.data().kind {
            ExprKind::Tuple { elts, .. }
            | ExprKind::List { elts, .. }
            | ExprKind::Set { elts, .. } => {
                Some(elts.iter().map(|&h| ExprNode::new(self.arena, h)).collect())
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn is_literal(self) -> bool {
        matches!(
            self.data().kind,
            ExprKind::Number(_)
                | ExprKind::String { .. }
                | ExprKind::Bytes { .. }
                | ExprKind::Bool(_)
                | ExprKind::None
        )
    }

    #[must_use]
    pub fn tuple_elts(self) -> Option<Vec<ExprNode<'a>>> {
        match &self.data().kind {
            ExprKind::Tuple { elts, .. } => {
                Some(elts.iter().map(|&h| ExprNode::new(self.arena, h)).collect())
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn collection_elts(self) -> Option<Vec<ExprNode<'a>>> {
        self.sequence_elts()
    }
}

impl<'a> NameNode<'a> {
    #[must_use]
    pub fn id(self) -> &'a str {
        &self.arena.names[self.handle.raw_id() as usize].id
    }
}

impl<'a> AttrNode<'a> {
    fn data(self) -> &'a AttrData {
        &self.arena.attrs[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn is_load(self) -> bool {
        self.data().is_load
    }

    #[must_use]
    pub fn value(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().value)
    }

    #[must_use]
    pub fn attr(self) -> &'a str {
        &self.data().attr
    }
}

impl<'a> CallNode<'a> {
    fn data(self) -> &'a CallData {
        &self.arena.calls[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn func(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().func)
    }

    #[must_use]
    pub fn arg_count(self) -> usize {
        self.data().args.len()
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.data().args.is_empty() && self.data().keywords.is_empty()
    }

    #[must_use]
    pub fn has_keywords(self) -> bool {
        !self.data().keywords.is_empty()
    }

    #[must_use]
    pub fn args_vec(self) -> Vec<ExprNode<'a>> {
        self.data()
            .args
            .iter()
            .map(|&h| ExprNode::new(self.arena, h))
            .collect()
    }

    pub fn args(self) -> impl Iterator<Item = ExprNode<'a>> + 'a {
        let arena = self.arena;
        self.data()
            .args
            .iter()
            .map(move |&h| ExprNode::new(arena, h))
    }

    pub fn args_from(self, start: usize) -> impl Iterator<Item = ExprNode<'a>> + 'a {
        let arena = self.arena;
        self.data().args[start..]
            .iter()
            .map(move |&h| ExprNode::new(arena, h))
    }

    #[must_use]
    pub fn single_starred_arg(self) -> Option<StarredNode<'a>> {
        let [arg] = self.data().args.as_slice() else {
            return None;
        };
        ExprNode::new(self.arena, *arg).as_starred()
    }

    pub fn keywords(self) -> impl Iterator<Item = KeywordNode<'a>> + 'a {
        let arena = self.arena;
        self.data()
            .keywords
            .iter()
            .map(move |&h| KeywordNode::new(arena, h))
    }
}

impl<'a> StarredNode<'a> {
    #[must_use]
    pub fn value(self) -> ExprNode<'a> {
        ExprNode::new(
            self.arena,
            self.arena.starred[self.handle.raw_id() as usize].value,
        )
    }
}

impl<'a> LambdaNode<'a> {
    fn data(self) -> &'a LambdaData {
        &self.arena.lambdas[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn posonly_count(self) -> usize {
        self.data().posonly_count
    }

    pub fn non_variadic_params(
        self,
    ) -> impl ExactSizeIterator<Item = ParamWithDefaultNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .non_variadic_params
            .iter()
            .map(move |&h| ParamWithDefaultNode::new(arena, h))
    }

    #[must_use]
    pub fn body(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().body)
    }
}

impl<'a> FunctionDefNode<'a> {
    fn data(self) -> &'a FunctionDefData {
        &self.arena.function_defs[self.handle.raw_id() as usize]
    }

    pub fn decorators(
        self,
    ) -> impl ExactSizeIterator<Item = DecoratorNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .decorators
            .iter()
            .map(move |&h| DecoratorNode::new(arena, h))
    }

    pub fn non_variadic_defaults(
        self,
    ) -> impl ExactSizeIterator<Item = ExprNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .non_variadic_defaults
            .iter()
            .map(move |&h| ExprNode::new(arena, h))
    }

    #[must_use]
    pub fn name(self) -> &'a str {
        &self.data().name
    }

    #[must_use]
    pub fn name_range(self) -> Span {
        self.data().name_range
    }

    #[must_use]
    pub fn is_async(self) -> bool {
        self.data().is_async
    }

    #[must_use]
    pub fn returns(self) -> Option<ExprNode<'a>> {
        self.data().returns.map(|h| ExprNode::new(self.arena, h))
    }

    pub fn parameters(
        self,
    ) -> impl ExactSizeIterator<Item = ParameterNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .parameters
            .iter()
            .map(move |&h| ParameterNode::new(arena, h))
    }

    pub fn all_params_with_variadic_flag(
        self,
    ) -> impl Iterator<Item = (ParameterNode<'a>, bool)> + 'a {
        let arena = self.arena;
        self.data()
            .all_params
            .iter()
            .map(move |&(h, variadic)| (ParameterNode::new(arena, h), variadic))
    }

    pub fn non_variadic_param_defaults(self) -> impl Iterator<Item = Option<ExprNode<'a>>> + 'a {
        let arena = self.arena;
        self.data()
            .non_variadic_param_defaults
            .iter()
            .map(move |d| d.map(|h| ExprNode::new(arena, h)))
    }

    pub fn signature_annotations(self) -> impl Iterator<Item = ExprNode<'a>> + 'a {
        let arena = self.arena;
        self.data()
            .signature_annotations
            .iter()
            .map(move |&h| ExprNode::new(arena, h))
    }

    #[must_use]
    pub fn setter_annotation(self) -> Option<ExprNode<'a>> {
        self.data()
            .setter_annotation
            .map(|h| ExprNode::new(self.arena, h))
    }
}

impl<'a> ParameterNode<'a> {
    fn data(self) -> &'a ParameterData {
        &self.arena.parameters[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn name(self) -> &'a str {
        &self.data().name
    }

    #[must_use]
    pub fn name_range(self) -> Span {
        self.data().name_range
    }

    #[must_use]
    pub fn annotation(self) -> Option<ExprNode<'a>> {
        self.data().annotation.map(|h| ExprNode::new(self.arena, h))
    }
}

impl<'a> ParamWithDefaultNode<'a> {
    fn data(self) -> &'a ParamWithDefaultData {
        &self.arena.params_with_default[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn name(self) -> &'a str {
        &self.data().name
    }

    #[must_use]
    pub fn default(self) -> Option<ExprNode<'a>> {
        self.data().default.map(|h| ExprNode::new(self.arena, h))
    }
}

impl<'a> KeywordNode<'a> {
    fn data(self) -> &'a KeywordData {
        &self.arena.keywords[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn arg(self) -> Option<&'a str> {
        self.data().arg.as_deref()
    }

    #[must_use]
    pub fn value(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().value)
    }
}

impl<'a> ComprehensionNode<'a> {
    fn data(self) -> &'a ComprehensionData {
        &self.arena.comprehensions[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn target(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().target)
    }

    #[must_use]
    pub fn iterable(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().iterable)
    }

    #[must_use]
    pub fn is_async(self) -> bool {
        self.data().is_async
    }

    pub fn ifs(self) -> impl Iterator<Item = ExprNode<'a>> + 'a {
        let arena = self.arena;
        self.data()
            .ifs
            .iter()
            .map(move |&h| ExprNode::new(arena, h))
    }
}

impl<'a> ListCompNode<'a> {
    fn data(self) -> &'a CompData {
        &self.arena.list_comps[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn elt(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().elt)
    }

    #[must_use]
    pub fn generators(self) -> Vec<ComprehensionNode<'a>> {
        self.data()
            .generators
            .iter()
            .map(|&h| ComprehensionNode::new(self.arena, h))
            .collect()
    }
}

impl<'a> SetCompNode<'a> {
    fn data(self) -> &'a CompData {
        &self.arena.set_comps[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn elt(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().elt)
    }

    #[must_use]
    pub fn generators(self) -> Vec<ComprehensionNode<'a>> {
        self.data()
            .generators
            .iter()
            .map(|&h| ComprehensionNode::new(self.arena, h))
            .collect()
    }
}

impl<'a> DictCompNode<'a> {
    fn data(self) -> &'a DictCompData {
        &self.arena.dict_comps[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn key(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().key)
    }

    #[must_use]
    pub fn value(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().value)
    }

    #[must_use]
    pub fn generators(self) -> Vec<ComprehensionNode<'a>> {
        self.data()
            .generators
            .iter()
            .map(|&h| ComprehensionNode::new(self.arena, h))
            .collect()
    }
}

impl<'a> GeneratorNode<'a> {
    fn data(self) -> &'a CompData {
        &self.arena.generators[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn elt(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().elt)
    }

    #[must_use]
    pub fn generators(self) -> Vec<ComprehensionNode<'a>> {
        self.data()
            .generators
            .iter()
            .map(|&h| ComprehensionNode::new(self.arena, h))
            .collect()
    }
}

impl<'a> ForNode<'a> {
    fn data(self) -> &'a ForData {
        &self.arena.fors[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn start(self) -> Offset {
        self.handle.span().start()
    }

    #[must_use]
    pub fn is_async(self) -> bool {
        self.data().is_async
    }

    #[must_use]
    pub fn is_generator_iter(self) -> bool {
        self.iterable().is_generator()
    }

    #[must_use]
    pub fn iterable(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().iterable)
    }

    #[must_use]
    pub fn target(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().target)
    }

    #[must_use]
    pub fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode::new(self.arena, self.data().body)
    }

    #[must_use]
    pub fn has_orelse(self) -> bool {
        self.data().has_orelse
    }
}

impl<'a> WhileNode<'a> {
    fn data(self) -> &'a WhileData {
        &self.arena.whiles[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn is_endless(self) -> bool {
        self.data().is_endless
    }

    #[must_use]
    pub fn test(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().test)
    }

    #[must_use]
    pub fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode::new(self.arena, self.data().body)
    }

    #[must_use]
    pub fn has_orelse(self) -> bool {
        self.data().has_orelse
    }
}

impl<'a> PatternNode<'a> {
    fn data(self) -> &'a PatternData {
        &self.arena.patterns[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn is_ignored_wildcard(self) -> bool {
        matches!(
            self.data(),
            PatternData::As {
                pattern: None,
                name: None,
            }
        )
    }

    #[must_use]
    pub fn is_match_star(self) -> bool {
        matches!(self.data(), PatternData::Star(_))
    }

    #[must_use]
    pub fn capture_name(self) -> Option<&'a str> {
        match self.data() {
            PatternData::As {
                name: Some((name, _)),
                ..
            }
            | PatternData::Star(Some(name)) => Some(name.as_str()),
            _ => None,
        }
    }

    #[must_use]
    pub fn kind(self) -> HirPattern<'a> {
        match self.data() {
            PatternData::Value(e) => HirPattern::Value(ExprNode::new(self.arena, *e)),
            PatternData::Singleton(s) => HirPattern::Singleton(*s),
            PatternData::Sequence(h) => HirPattern::Sequence(MatchSeqNode::new(self.arena, *h)),
            PatternData::Mapping(h) => HirPattern::Mapping(MatchMapNode::new(self.arena, *h)),
            PatternData::As { pattern, name } => HirPattern::As {
                pattern: pattern.map(|p| PatternNode::new(self.arena, p)),
                name: name.as_ref().map(|(s, r)| (s.as_str(), *r)),
            },
            PatternData::Or(h) => HirPattern::Or(MatchOrNode::new(self.arena, *h)),
            PatternData::Class(h) => HirPattern::Class(MatchClassNode::new(self.arena, *h)),
            PatternData::Star(_) => HirPattern::Star,
        }
    }
}

impl<'a> MatchSeqNode<'a> {
    #[must_use]
    pub fn patterns(self) -> Vec<PatternNode<'a>> {
        self.arena.match_seqs[self.handle.raw_id() as usize]
            .patterns
            .iter()
            .map(|&h| PatternNode::new(self.arena, h))
            .collect()
    }
}

impl<'a> MatchMapNode<'a> {
    fn data(self) -> &'a MatchMapData {
        &self.arena.match_maps[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn keys(self) -> Vec<ExprNode<'a>> {
        self.data()
            .keys
            .iter()
            .map(|&h| ExprNode::new(self.arena, h))
            .collect()
    }

    #[must_use]
    pub fn patterns(self) -> Vec<PatternNode<'a>> {
        self.data()
            .patterns
            .iter()
            .map(|&h| PatternNode::new(self.arena, h))
            .collect()
    }

    pub fn key_pattern_pairs(self) -> impl Iterator<Item = (ExprNode<'a>, PatternNode<'a>)> + 'a {
        let arena = self.arena;
        self.data()
            .keys
            .iter()
            .zip(&self.data().patterns)
            .map(move |(&k, &p)| (ExprNode::new(arena, k), PatternNode::new(arena, p)))
    }

    #[must_use]
    pub fn rest(self) -> Option<(&'a str, Span)> {
        self.data().rest.as_ref().map(|(s, r)| (s.as_str(), *r))
    }
}

impl<'a> MatchClassNode<'a> {
    fn data(self) -> &'a MatchClassData {
        &self.arena.match_classes[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn cls(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().cls)
    }

    pub fn positionals(
        self,
    ) -> impl ExactSizeIterator<Item = PatternNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .positionals
            .iter()
            .map(move |&h| PatternNode::new(arena, h))
    }

    pub fn all_argument_patterns(self) -> impl Iterator<Item = PatternNode<'a>> + 'a {
        let arena = self.arena;
        let data = self.data();
        data.positionals
            .iter()
            .chain(data.keyword_patterns.iter())
            .map(move |&h| PatternNode::new(arena, h))
    }

    pub fn keyword_entries(self) -> impl Iterator<Item = (&'a str, PatternNode<'a>)> + 'a {
        let arena = self.arena;
        let data = self.data();
        data.keyword_attrs
            .iter()
            .zip(data.keyword_patterns.iter())
            .map(move |(attr, &pat)| (attr.as_str(), PatternNode::new(arena, pat)))
    }
}

impl<'a> MatchOrNode<'a> {
    pub fn patterns(
        self,
    ) -> impl ExactSizeIterator<Item = PatternNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.arena.match_ors[self.handle.raw_id() as usize]
            .patterns
            .iter()
            .map(move |&h| PatternNode::new(arena, h))
    }
}

impl<'a> ImportFromNode<'a> {
    fn data(self) -> &'a ImportFromData {
        &self.arena.import_froms[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn module(self) -> Option<&'a str> {
        self.data().module.as_deref()
    }

    #[must_use]
    pub fn level(self) -> u32 {
        self.data().level
    }

    #[must_use]
    pub fn is_lazy(self) -> bool {
        self.data().is_lazy
    }

    pub fn names(self) -> impl ExactSizeIterator<Item = AliasNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .names
            .iter()
            .map(move |&h| AliasNode::new(arena, h))
    }
}

impl<'a> AliasNode<'a> {
    fn data(self) -> &'a AliasData {
        &self.arena.aliases[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn name(self) -> &'a str {
        &self.data().name
    }

    #[must_use]
    pub fn asname(self) -> Option<&'a str> {
        self.data().asname.as_ref().map(|(s, _)| s.as_str())
    }

    #[must_use]
    pub fn bound_ident(self) -> (&'a str, Span) {
        match &self.data().asname {
            Some((s, r)) => (s.as_str(), *r),
            None => (self.data().name.as_str(), self.handle.span()),
        }
    }

    #[must_use]
    pub fn bound_name(self, from: bool) -> &'a str {
        if from {
            &self.data().bound_name_from
        } else {
            &self.data().bound_name
        }
    }
}

impl<'a> RaiseNode<'a> {
    fn data(self) -> &'a RaiseData {
        &self.arena.raises[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn exc(self) -> Option<ExprNode<'a>> {
        self.data().exc.map(|h| ExprNode::new(self.arena, h))
    }

    #[must_use]
    pub fn cause(self) -> Option<ExprNode<'a>> {
        self.data().cause.map(|h| ExprNode::new(self.arena, h))
    }
}

impl<'a> AssertNode<'a> {
    fn data(self) -> &'a AssertData {
        &self.arena.asserts[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn test(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().test)
    }

    #[must_use]
    pub fn msg(self) -> Option<ExprNode<'a>> {
        self.data().msg.map(|h| ExprNode::new(self.arena, h))
    }
}

impl<'a> TryNode<'a> {
    fn data(self) -> &'a TryData {
        &self.arena.tries[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn is_star(self) -> bool {
        self.data().is_star
    }

    #[must_use]
    pub fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode::new(self.arena, self.data().body)
    }

    #[must_use]
    pub fn has_handlers(self) -> bool {
        self.data().has_handlers
    }

    #[must_use]
    pub fn has_finalbody(self) -> bool {
        self.data().has_finalbody
    }

    pub fn handler_names(self) -> impl Iterator<Item = &'a str> + 'a {
        self.data().handler_names.iter().map(String::as_str)
    }
}

impl<'a> WithNode<'a> {
    fn data(self) -> &'a WithData {
        &self.arena.withs[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn is_async(self) -> bool {
        self.data().is_async
    }

    #[must_use]
    pub fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode::new(self.arena, self.data().body)
    }

    #[must_use]
    pub fn items(self) -> Vec<WithItemNode<'a>> {
        self.data()
            .items
            .iter()
            .map(|&h| WithItemNode::new(self.arena, h))
            .collect()
    }
}

impl<'a> WithItemNode<'a> {
    fn data(self) -> &'a WithItemData {
        &self.arena.with_items[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn context_expr(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().context_expr)
    }

    #[must_use]
    pub fn optional_vars(self) -> Option<ExprNode<'a>> {
        self.data()
            .optional_vars
            .map(|h| ExprNode::new(self.arena, h))
    }
}

impl<'a> DecoratorNode<'a> {
    #[must_use]
    pub fn expression(self) -> ExprNode<'a> {
        ExprNode::new(
            self.arena,
            self.arena.decorators[self.handle.raw_id() as usize].expression,
        )
    }
}

impl<'a> ImportNode<'a> {
    fn data(self) -> &'a ImportData {
        &self.arena.imports[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn is_lazy(self) -> bool {
        self.data().is_lazy
    }

    pub fn names(self) -> impl ExactSizeIterator<Item = AliasNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .names
            .iter()
            .map(move |&h| AliasNode::new(arena, h))
    }
}

impl<'a> ExceptHandlerNode<'a> {
    fn data(self) -> &'a ExceptHandlerData {
        &self.arena.except_handlers[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn type_(self) -> Option<ExprNode<'a>> {
        self.data().type_.map(|h| ExprNode::new(self.arena, h))
    }

    #[must_use]
    pub fn name(self) -> Option<&'a str> {
        self.data().name.as_ref().map(|(s, _)| s.as_str())
    }

    #[must_use]
    pub fn name_ident(self) -> Option<(&'a str, Span)> {
        self.data().name.as_ref().map(|(s, r)| (s.as_str(), *r))
    }

    #[must_use]
    pub fn body(self) -> StmtSliceNode<'a> {
        StmtSliceNode::new(self.arena, self.data().body)
    }
}

impl<'a> ClassDefNode<'a> {
    fn data(self) -> &'a ClassDefData {
        &self.arena.class_defs[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn name(self) -> &'a str {
        &self.data().name
    }

    #[must_use]
    pub fn name_range(self) -> Span {
        self.data().name_range
    }

    pub fn bases(self) -> impl ExactSizeIterator<Item = ExprNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .bases
            .iter()
            .map(move |&h| ExprNode::new(arena, h))
    }

    pub fn decorators(
        self,
    ) -> impl ExactSizeIterator<Item = DecoratorNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .decorators
            .iter()
            .map(move |&h| DecoratorNode::new(arena, h))
    }

    pub fn body(self) -> impl ExactSizeIterator<Item = StmtNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .body
            .iter()
            .map(move |&h| StmtNode::new(arena, h))
    }

    pub fn keywords(self) -> impl Iterator<Item = KeywordNode<'a>> + 'a {
        let arena = self.arena;
        self.data()
            .keywords
            .iter()
            .map(move |&h| KeywordNode::new(arena, h))
    }

    /// Return the non-`metaclass` keywords passed to `__init_subclass__`.
    #[must_use]
    pub fn init_subclass_keywords(self) -> Vec<KeywordNode<'a>> {
        self.keywords()
            .filter(|kw| kw.arg() != Some("metaclass"))
            .collect()
    }
}

impl<'a> NamedExprNode<'a> {
    fn data(self) -> &'a NamedExprData {
        &self.arena.named_exprs[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn target(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().target)
    }

    #[must_use]
    pub fn value(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().value)
    }
}

impl<'a> BoolOpNode<'a> {
    fn data(self) -> &'a BoolOpData {
        &self.arena.bool_ops[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn op(self) -> HirBoolOp {
        self.data().op
    }

    #[must_use]
    pub fn values(self) -> Vec<ExprNode<'a>> {
        self.data()
            .values
            .iter()
            .map(|&h| ExprNode::new(self.arena, h))
            .collect()
    }
}

impl<'a> SubscriptNode<'a> {
    fn data(self) -> &'a SubscriptData {
        &self.arena.subscripts[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn value(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().value)
    }

    #[must_use]
    pub fn slice(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().slice)
    }

    #[must_use]
    pub fn slice_bounds(self) -> Option<[Option<ExprNode<'a>>; 3]> {
        self.data()
            .slice_bounds
            .map(|bounds| bounds.map(|b| b.map(|h| ExprNode::new(self.arena, h))))
    }
}

impl<'a> AssignNode<'a> {
    fn data(self) -> &'a AssignData {
        &self.arena.assigns[self.handle.raw_id() as usize]
    }

    pub fn targets(self) -> impl ExactSizeIterator<Item = ExprNode<'a>> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        self.data()
            .targets
            .iter()
            .map(move |&h| ExprNode::new(arena, h))
    }

    #[must_use]
    pub fn value(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().value)
    }
}

impl<'a> AugAssignNode<'a> {
    fn data(self) -> &'a AugAssignData {
        &self.arena.aug_assigns[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn target(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().target)
    }

    #[must_use]
    pub fn value(self) -> ExprNode<'a> {
        ExprNode::new(self.arena, self.data().value)
    }

    #[must_use]
    pub fn op(self) -> HirOperator {
        self.data().op
    }
}

impl<'a> StmtNode<'a> {
    fn data(self) -> &'a StmtData {
        &self.arena.stmts[self.handle.raw_id() as usize]
    }

    #[must_use]
    pub fn is_assignment(self) -> bool {
        matches!(
            self.data(),
            StmtData::Assign(_) | StmtData::AnnAssign { .. }
        )
    }

    #[must_use]
    pub fn as_ann_assign(self) -> Option<(ExprNode<'a>, ExprNode<'a>, Option<ExprNode<'a>>)> {
        match self.data() {
            StmtData::AnnAssign {
                target,
                annotation,
                value,
            } => Some((
                ExprNode::new(self.arena, *target),
                ExprNode::new(self.arena, *annotation),
                value.map(|h| ExprNode::new(self.arena, h)),
            )),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_assign(self) -> Option<AssignNode<'a>> {
        match self.data() {
            StmtData::Assign(h) => Some(AssignNode::new(self.arena, *h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_function_def(self) -> Option<FunctionDefNode<'a>> {
        match self.data() {
            StmtData::FunctionDef(h) => Some(FunctionDefNode::new(self.arena, *h)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_import(self) -> ImportStmtNode<'a> {
        match self.data() {
            StmtData::Import(h) => ImportStmtNode::Import(ImportNode::new(self.arena, *h)),
            StmtData::ImportFrom(h) => {
                ImportStmtNode::ImportFrom(ImportFromNode::new(self.arena, *h))
            }
            _ => ImportStmtNode::Other,
        }
    }

    #[must_use]
    pub fn is_pass(self) -> bool {
        matches!(self.data(), StmtData::Pass)
    }

    #[must_use]
    pub fn is_string_expr(self) -> bool {
        matches!(self.data(), StmtData::StringExpr)
    }

    #[must_use]
    pub fn assign_call_args(self) -> Option<(ExprNode<'a>, Vec<ExprNode<'a>>)> {
        let assign = self.as_assign()?;
        let call = assign.value().as_call()?;
        let args = call
            .args()
            .chain(call.keywords().map(KeywordNode::value))
            .collect();
        Some((call.func(), args))
    }
}
