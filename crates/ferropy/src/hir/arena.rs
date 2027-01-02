//! Frontend AST arena mapping opaque [`ferropy_hir::handles`] IDs back to
//! borrowed `&'a ruff_python_ast::*` references while populating a lockstep
//! frontend-independent [`ferropy_hir::syntax::SyntaxArena`].

use std::{collections::HashMap, hash::Hash, ptr};

use ferropy_hir::expr::{HirConversion, HirSingleton};
use ferropy_hir::handles::{
    AliasHandle, AnnAssignHandle, AssertHandle, AssignHandle, AttrHandle, AugAssignHandle,
    AwaitHandle, BinOpHandle, BoolOpHandle, BytesHandle, CallHandle, ClassDefHandle, CompareHandle,
    ComprehensionHandle, DecoratorHandle, DictCompHandle, DictHandle, ExceptHandlerHandle,
    ExprHandle, ForHandle, FunctionDefHandle, GeneratorHandle, IfExpHandle, IfHandle,
    ImportFromHandle, ImportHandle, KeywordHandle, LambdaHandle, ListCompHandle, ListHandle,
    MatchClassHandle, MatchHandle, MatchMapHandle, MatchOrHandle, MatchSeqHandle, NameHandle,
    NamedExprHandle, ParamWithDefaultHandle, ParameterHandle, PatternHandle, RaiseHandle,
    SetCompHandle, SetHandle, StarredHandle, StmtHandle, StmtSliceHandle, StringHandle,
    SubscriptHandle, TryHandle, TupleHandle, UnaryOpHandle, WhileHandle, WithHandle,
    WithItemHandle, YieldFromHandle, YieldHandle,
};
use ferropy_hir::ops::{HirBoolOp, HirOperator};
use ferropy_hir::span::{Offset, Span};
use ferropy_hir::syntax::{
    AliasData, AssertData, AssignData, AttrData, AugAssignData, BoolOpData, CallData, ClassDefData,
    CompData, ComprehensionData, DecoratorData, DictCompData, ExceptHandlerData, ExprData,
    ExprKind, ForData, FunctionDefData, ImportData, ImportFromData, KeywordData, LambdaData,
    MatchClassData, MatchMapData, MatchOrData, MatchSeqData, NameData, NamedExprData,
    ParamWithDefaultData, ParameterData, PatternData, RaiseData, StarredData, StmtData,
    SubscriptData, SyntaxArena, SyntaxFStringPart, TryData, WhileData, WithData, WithItemData,
};
use ruff_python_ast::{
    Alias, Comprehension, ConversionFlag, Decorator, ExceptHandler, ExceptHandlerExceptHandler,
    Expr, ExprAttribute, ExprAwait, ExprBinOp, ExprBoolOp, ExprBytesLiteral, ExprCall, ExprCompare,
    ExprContext, ExprDict, ExprDictComp, ExprGenerator, ExprIf, ExprLambda, ExprList, ExprListComp,
    ExprName, ExprNamed, ExprSet, ExprSetComp, ExprStarred, ExprStringLiteral, ExprSubscript,
    ExprTuple, ExprUnaryOp, ExprYield, ExprYieldFrom, InterpolatedStringElement,
    InterpolatedStringElements, Keyword, Parameter, ParameterWithDefault, Pattern,
    PatternMatchClass, PatternMatchMapping, PatternMatchOr, PatternMatchSequence, PatternOrKeyword,
    Singleton, Stmt, StmtAnnAssign, StmtAssert, StmtAssign, StmtAugAssign, StmtClassDef, StmtFor,
    StmtFunctionDef, StmtIf, StmtImport, StmtImportFrom, StmtMatch, StmtRaise, StmtTry, StmtWhile,
    StmtWith, WithItem,
};
use ruff_text_size::Ranged;

use super::nodes;
use super::ops;
use super::span::SpanExt;
use crate::{analysis::flow, program, syntax};

struct Slot<T, K = usize> {
    items: Vec<T>,
    index: HashMap<K, u32>,
}

impl<T, K> Default for Slot<T, K> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            index: HashMap::new(),
        }
    }
}

impl<T: Copy, K: Eq + Hash> Slot<T, K> {
    fn intern(&mut self, key: K, item: T) -> u32 {
        self.reserve(key, item).0
    }

    fn reserve(&mut self, key: K, item: T) -> (u32, bool) {
        if let Some(&id) = self.index.get(&key) {
            return (id, false);
        }
        let id = u32::try_from(self.items.len()).expect("AST arena exceeded u32::MAX entries");
        self.items.push(item);
        self.index.insert(key, id);
        (id, true)
    }

    fn get(&self, id: u32) -> T {
        self.items[id as usize]
    }

    fn find(&self, key: &K) -> Option<u32> {
        self.index.get(key).copied()
    }
}

/// Pointer-deduplicating arena for borrowed `ruff_python_ast` nodes, populated
/// in lockstep with a `'static` [`SyntaxArena`].
#[derive(Default)]
pub(crate) struct NodeArena<'a> {
    syntax: SyntaxArena,
    exprs: Slot<&'a Expr>,
    names: Slot<&'a ExprName>,
    attrs: Slot<&'a ExprAttribute>,
    calls: Slot<&'a ExprCall>,
    starred: Slot<&'a ExprStarred>,
    lambdas: Slot<&'a ExprLambda>,
    function_defs: Slot<&'a StmtFunctionDef>,
    parameters: Slot<&'a Parameter>,
    params_with_default: Slot<&'a ParameterWithDefault>,
    keywords: Slot<&'a Keyword>,
    comprehensions: Slot<&'a Comprehension>,
    list_comps: Slot<&'a ExprListComp>,
    set_comps: Slot<&'a ExprSetComp>,
    dict_comps: Slot<&'a ExprDictComp>,
    generators: Slot<&'a ExprGenerator>,
    fors: Slot<&'a StmtFor>,
    whiles: Slot<&'a StmtWhile>,
    stmt_slices: Slot<&'a [Stmt], (usize, usize)>,
    patterns: Slot<&'a Pattern>,
    match_seqs: Slot<&'a PatternMatchSequence>,
    match_maps: Slot<&'a PatternMatchMapping>,
    match_classes: Slot<&'a PatternMatchClass>,
    match_ors: Slot<&'a PatternMatchOr>,
    import_froms: Slot<&'a StmtImportFrom>,
    aliases: Slot<&'a Alias>,
    raises: Slot<&'a StmtRaise>,
    asserts: Slot<&'a StmtAssert>,
    tries: Slot<&'a StmtTry>,
    withs: Slot<&'a StmtWith>,
    with_items: Slot<&'a WithItem>,
    decorators: Slot<&'a Decorator>,
    imports: Slot<&'a StmtImport>,
    except_handlers: Slot<&'a ExceptHandlerExceptHandler>,
    class_defs: Slot<&'a StmtClassDef>,
    named_exprs: Slot<&'a ExprNamed>,
    bool_ops: Slot<&'a ExprBoolOp>,
    subscripts: Slot<&'a ExprSubscript>,
    assigns: Slot<&'a StmtAssign>,
    aug_assigns: Slot<&'a StmtAugAssign>,
    ann_assigns: Slot<&'a StmtAnnAssign>,
    ifs: Slot<&'a StmtIf>,
    matches: Slot<&'a StmtMatch>,
    stmts: Slot<&'a Stmt>,
    unary_ops: Slot<&'a ExprUnaryOp>,
    bin_ops: Slot<&'a ExprBinOp>,
    compares: Slot<&'a ExprCompare>,
    if_exps: Slot<&'a ExprIf>,
    lists: Slot<&'a ExprList>,
    tuples: Slot<&'a ExprTuple>,
    sets: Slot<&'a ExprSet>,
    dicts: Slot<&'a ExprDict>,
    awaits: Slot<&'a ExprAwait>,
    yields: Slot<&'a ExprYield>,
    yield_froms: Slot<&'a ExprYieldFrom>,
    strings: Slot<&'a ExprStringLiteral>,
    bytes: Slot<&'a ExprBytesLiteral>,
}

macro_rules! impl_arena_slot {
    ($field:ident, $intern:ident, $get:ident, $ast:ty, $handle:ty) => {
        #[allow(
            dead_code,
            reason = "macro generates symmetric intern/get accessors for every AST slot"
        )]
        pub(crate) fn $intern(&mut self, node: &'a $ast) -> $handle {
            let key = ptr::from_ref(node).addr();
            let id = self.$field.intern(key, node);
            <$handle>::from_raw(id, Span::from_text_range(node.range()))
        }

        #[allow(
            dead_code,
            reason = "macro generates symmetric intern/get accessors for every AST slot"
        )]
        pub(crate) fn $get(&self, handle: $handle) -> &'a $ast {
            self.$field.get(handle.raw_id())
        }
    };
}

macro_rules! impl_syntax_slot {
    ($field:ident, $intern:ident, $get:ident, $find:ident, $ast:ty, $handle:ty, $placeholder:expr, $lower:ident) => {
        #[allow(
            dead_code,
            reason = "macro generates symmetric intern/get/find accessors for every syntax slot"
        )]
        pub(crate) fn $intern(&mut self, node: &'a $ast) -> $handle {
            let key = ptr::from_ref(node).addr();
            let (id, is_new) = self.$field.reserve(key, node);
            if is_new {
                self.syntax.$field.push($placeholder);
                let data = self.$lower(node);
                self.syntax.$field[id as usize] = data;
            }
            <$handle>::from_raw(id, Span::from_text_range(node.range()))
        }

        #[allow(
            dead_code,
            reason = "macro generates symmetric intern/get/find accessors for every syntax slot"
        )]
        pub(crate) fn $get(&self, handle: $handle) -> &'a $ast {
            self.$field.get(handle.raw_id())
        }

        #[allow(
            dead_code,
            reason = "macro generates symmetric intern/get/find accessors for every syntax slot"
        )]
        pub(crate) fn $find(&self, node: &$ast) -> Option<$handle> {
            let key = ptr::from_ref(node).addr();
            self.$field
                .find(&key)
                .map(|id| <$handle>::from_raw(id, Span::from_text_range(node.range())))
        }
    };
}

impl<'a> NodeArena<'a> {
    pub(crate) fn syntax(&self) -> &SyntaxArena {
        &self.syntax
    }

    pub(crate) fn finalize_syntax(&mut self) {
        if self.syntax.name_exprs.is_empty() {
            for (idx, data) in self.syntax.exprs.iter().enumerate() {
                if let ExprKind::Name(name) = data.kind {
                    let raw = u32::try_from(idx).expect("arena index fits in u32");
                    let span = Span::from_text_range(self.exprs.get(raw).range());
                    self.syntax
                        .name_exprs
                        .insert(name.raw_id(), ExprHandle::from_raw(raw, span));
                }
            }
        }
    }

    impl_syntax_slot!(
        exprs,
        intern_expr,
        expr,
        find_expr,
        Expr,
        ExprHandle,
        ExprData::default(),
        lower_expr
    );
    impl_syntax_slot!(
        names,
        intern_name,
        name,
        find_name,
        ExprName,
        NameHandle,
        NameData::default(),
        lower_name
    );
    impl_syntax_slot!(
        attrs,
        intern_attr,
        attr,
        find_attr,
        ExprAttribute,
        AttrHandle,
        AttrData {
            value: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            attr: String::new(),
            is_load: false,
        },
        lower_attr
    );
    impl_syntax_slot!(
        calls,
        intern_call,
        call,
        find_call,
        ExprCall,
        CallHandle,
        CallData {
            func: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            args: Vec::new(),
            keywords: Vec::new(),
        },
        lower_call
    );
    impl_syntax_slot!(
        starred,
        intern_starred,
        starred,
        find_starred,
        ExprStarred,
        StarredHandle,
        StarredData {
            value: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        },
        lower_starred
    );
    impl_syntax_slot!(
        lambdas,
        intern_lambda,
        lambda,
        find_lambda,
        ExprLambda,
        LambdaHandle,
        LambdaData {
            posonly_count: 0,
            non_variadic_params: Vec::new(),
            body: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        },
        lower_lambda
    );
    impl_syntax_slot!(
        function_defs,
        intern_function_def,
        function_def,
        find_function_def,
        StmtFunctionDef,
        FunctionDefHandle,
        FunctionDefData {
            name: String::new(),
            name_range: Span::new(Offset::new(0), Offset::new(0)),
            is_async: false,
            decorators: Vec::new(),
            returns: None,
            parameters: Vec::new(),
            all_params: Vec::new(),
            non_variadic_defaults: Vec::new(),
            non_variadic_param_defaults: Vec::new(),
            signature_annotations: Vec::new(),
            setter_annotation: None,
        },
        lower_function_def
    );
    impl_syntax_slot!(
        parameters,
        intern_parameter,
        parameter,
        find_parameter,
        Parameter,
        ParameterHandle,
        ParameterData {
            name: String::new(),
            name_range: Span::new(Offset::new(0), Offset::new(0)),
            annotation: None,
        },
        lower_parameter
    );
    impl_syntax_slot!(
        params_with_default,
        intern_param_with_default,
        param_with_default,
        find_param_with_default,
        ParameterWithDefault,
        ParamWithDefaultHandle,
        ParamWithDefaultData {
            name: String::new(),
            default: None,
        },
        lower_param_with_default
    );
    impl_syntax_slot!(
        keywords,
        intern_keyword,
        keyword,
        find_keyword,
        Keyword,
        KeywordHandle,
        KeywordData {
            arg: None,
            value: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        },
        lower_keyword
    );
    impl_syntax_slot!(
        comprehensions,
        intern_comprehension,
        comprehension,
        find_comprehension,
        Comprehension,
        ComprehensionHandle,
        ComprehensionData {
            target: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            iterable: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            is_async: false,
            ifs: Vec::new(),
        },
        lower_comprehension
    );
    impl_syntax_slot!(
        list_comps,
        intern_list_comp,
        list_comp,
        find_list_comp,
        ExprListComp,
        ListCompHandle,
        CompData {
            elt: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            generators: Vec::new(),
        },
        lower_list_comp
    );
    impl_syntax_slot!(
        set_comps,
        intern_set_comp,
        set_comp,
        find_set_comp,
        ExprSetComp,
        SetCompHandle,
        CompData {
            elt: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            generators: Vec::new(),
        },
        lower_set_comp
    );
    impl_syntax_slot!(
        dict_comps,
        intern_dict_comp,
        dict_comp,
        find_dict_comp,
        ExprDictComp,
        DictCompHandle,
        DictCompData {
            key: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            value: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            generators: Vec::new(),
        },
        lower_dict_comp
    );
    impl_syntax_slot!(
        generators,
        intern_generator,
        generator,
        find_generator,
        ExprGenerator,
        GeneratorHandle,
        CompData {
            elt: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            generators: Vec::new(),
        },
        lower_generator
    );
    impl_syntax_slot!(
        fors,
        intern_for,
        r#for,
        find_for,
        StmtFor,
        ForHandle,
        ForData {
            is_async: false,
            target: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            iterable: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            body: StmtSliceHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            has_orelse: false,
        },
        lower_for
    );
    impl_syntax_slot!(
        whiles,
        intern_while,
        r#while,
        find_while,
        StmtWhile,
        WhileHandle,
        WhileData {
            is_endless: false,
            test: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            body: StmtSliceHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            has_orelse: false,
        },
        lower_while
    );
    impl_syntax_slot!(
        patterns,
        intern_pattern,
        pattern,
        find_pattern,
        Pattern,
        PatternHandle,
        PatternData::Star(None),
        lower_pattern
    );
    impl_syntax_slot!(
        match_seqs,
        intern_match_seq,
        match_seq,
        find_match_seq,
        PatternMatchSequence,
        MatchSeqHandle,
        MatchSeqData {
            patterns: Vec::new(),
        },
        lower_match_seq
    );
    impl_syntax_slot!(
        match_maps,
        intern_match_map,
        match_map,
        find_match_map,
        PatternMatchMapping,
        MatchMapHandle,
        MatchMapData {
            keys: Vec::new(),
            patterns: Vec::new(),
            rest: None,
        },
        lower_match_map
    );
    impl_syntax_slot!(
        match_classes,
        intern_match_class,
        match_class,
        find_match_class,
        PatternMatchClass,
        MatchClassHandle,
        MatchClassData {
            cls: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            positionals: Vec::new(),
            keyword_attrs: Vec::new(),
            keyword_patterns: Vec::new(),
        },
        lower_match_class
    );
    impl_syntax_slot!(
        match_ors,
        intern_match_or,
        match_or,
        find_match_or,
        PatternMatchOr,
        MatchOrHandle,
        MatchOrData {
            patterns: Vec::new(),
        },
        lower_match_or
    );
    impl_syntax_slot!(
        import_froms,
        intern_import_from,
        import_from,
        find_import_from,
        StmtImportFrom,
        ImportFromHandle,
        ImportFromData {
            module: None,
            level: 0,
            is_lazy: false,
            names: Vec::new(),
        },
        lower_import_from
    );
    impl_syntax_slot!(
        aliases,
        intern_alias,
        alias,
        find_alias,
        Alias,
        AliasHandle,
        AliasData {
            name: String::new(),
            asname: None,
            bound_name: String::new(),
            bound_name_from: String::new(),
        },
        lower_alias
    );
    impl_syntax_slot!(
        raises,
        intern_raise,
        raise,
        find_raise,
        StmtRaise,
        RaiseHandle,
        RaiseData {
            exc: None,
            cause: None,
        },
        lower_raise
    );
    impl_syntax_slot!(
        asserts,
        intern_assert,
        assert,
        find_assert,
        StmtAssert,
        AssertHandle,
        AssertData {
            test: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            msg: None,
        },
        lower_assert
    );
    impl_syntax_slot!(
        tries,
        intern_try,
        r#try,
        find_try,
        StmtTry,
        TryHandle,
        TryData {
            is_star: false,
            body: StmtSliceHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            has_handlers: false,
            has_finalbody: false,
            handler_names: Vec::new(),
        },
        lower_try
    );
    impl_syntax_slot!(
        withs,
        intern_with,
        with,
        find_with,
        StmtWith,
        WithHandle,
        WithData {
            is_async: false,
            body: StmtSliceHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            items: Vec::new(),
        },
        lower_with
    );
    impl_syntax_slot!(
        with_items,
        intern_with_item,
        with_item,
        find_with_item,
        WithItem,
        WithItemHandle,
        WithItemData {
            context_expr: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            optional_vars: None,
        },
        lower_with_item
    );
    impl_syntax_slot!(
        decorators,
        intern_decorator,
        decorator,
        find_decorator,
        Decorator,
        DecoratorHandle,
        DecoratorData {
            expression: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        },
        lower_decorator
    );
    impl_syntax_slot!(
        imports,
        intern_import,
        import,
        find_import,
        StmtImport,
        ImportHandle,
        ImportData {
            is_lazy: false,
            names: Vec::new(),
        },
        lower_import
    );
    impl_syntax_slot!(
        except_handlers,
        intern_except_handler,
        except_handler,
        find_except_handler,
        ExceptHandlerExceptHandler,
        ExceptHandlerHandle,
        ExceptHandlerData {
            type_: None,
            name: None,
            body: StmtSliceHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        },
        lower_except_handler
    );
    impl_syntax_slot!(
        class_defs,
        intern_class_def,
        class_def,
        find_class_def,
        StmtClassDef,
        ClassDefHandle,
        ClassDefData {
            name: String::new(),
            name_range: Span::new(Offset::new(0), Offset::new(0)),
            bases: Vec::new(),
            decorators: Vec::new(),
            body: Vec::new(),
            keywords: Vec::new(),
        },
        lower_class_def
    );
    impl_syntax_slot!(
        named_exprs,
        intern_named_expr,
        named_expr,
        find_named_expr,
        ExprNamed,
        NamedExprHandle,
        NamedExprData {
            target: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            value: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        },
        lower_named_expr
    );
    impl_syntax_slot!(
        bool_ops,
        intern_bool_op,
        bool_op,
        find_bool_op,
        ExprBoolOp,
        BoolOpHandle,
        BoolOpData {
            op: HirBoolOp::And,
            values: Vec::new(),
        },
        lower_bool_op
    );
    impl_syntax_slot!(
        subscripts,
        intern_subscript,
        subscript,
        find_subscript,
        ExprSubscript,
        SubscriptHandle,
        SubscriptData {
            value: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            slice: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            slice_bounds: None,
        },
        lower_subscript
    );
    impl_syntax_slot!(
        assigns,
        intern_assign,
        assign,
        find_assign,
        StmtAssign,
        AssignHandle,
        AssignData {
            targets: Vec::new(),
            value: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        },
        lower_assign
    );
    impl_syntax_slot!(
        aug_assigns,
        intern_aug_assign,
        aug_assign,
        find_aug_assign,
        StmtAugAssign,
        AugAssignHandle,
        AugAssignData {
            target: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            value: ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
            op: HirOperator::Add,
        },
        lower_aug_assign
    );
    impl_arena_slot!(
        ann_assigns,
        intern_ann_assign,
        ann_assign,
        StmtAnnAssign,
        AnnAssignHandle
    );
    impl_arena_slot!(ifs, intern_if, r#if, StmtIf, IfHandle);
    impl_arena_slot!(matches, intern_match, r#match, StmtMatch, MatchHandle);
    impl_syntax_slot!(
        stmts,
        intern_stmt,
        stmt,
        find_stmt,
        Stmt,
        StmtHandle,
        StmtData::default(),
        lower_stmt
    );
    impl_arena_slot!(
        unary_ops,
        intern_unary_op,
        unary_op,
        ExprUnaryOp,
        UnaryOpHandle
    );
    impl_arena_slot!(bin_ops, intern_bin_op, bin_op, ExprBinOp, BinOpHandle);
    impl_arena_slot!(
        compares,
        intern_compare,
        compare,
        ExprCompare,
        CompareHandle
    );
    impl_arena_slot!(if_exps, intern_if_exp, if_exp, ExprIf, IfExpHandle);
    impl_arena_slot!(lists, intern_list, list, ExprList, ListHandle);
    impl_arena_slot!(tuples, intern_tuple, tuple, ExprTuple, TupleHandle);
    impl_arena_slot!(sets, intern_set, set, ExprSet, SetHandle);
    impl_arena_slot!(dicts, intern_dict, dict, ExprDict, DictHandle);
    impl_syntax_slot!(
        awaits,
        intern_await,
        r#await,
        find_await,
        ExprAwait,
        AwaitHandle,
        ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        lower_await
    );
    impl_syntax_slot!(
        yields,
        intern_yield,
        r#yield,
        find_yield,
        ExprYield,
        YieldHandle,
        None,
        lower_yield
    );
    impl_syntax_slot!(
        yield_froms,
        intern_yield_from,
        yield_from,
        find_yield_from,
        ExprYieldFrom,
        YieldFromHandle,
        ExprHandle::from_raw(0, Span::new(Offset::new(0), Offset::new(0))),
        lower_yield_from
    );
    impl_syntax_slot!(
        strings,
        intern_string,
        string,
        find_string,
        ExprStringLiteral,
        StringHandle,
        String::new(),
        lower_string
    );
    impl_syntax_slot!(
        bytes,
        intern_bytes,
        bytes,
        find_bytes,
        ExprBytesLiteral,
        BytesHandle,
        Vec::new(),
        lower_bytes
    );

    pub(crate) fn intern_stmt_slice(&mut self, stmts: &'a [Stmt]) -> StmtSliceHandle {
        let range = match (stmts.first(), stmts.last()) {
            (Some(first), Some(last)) => Span::new(
                Span::from_text_range(first.range()).start(),
                Span::from_text_range(last.range()).end(),
            ),
            _ => Span::new(Offset::new(0), Offset::new(0)),
        };
        let key = (stmts.as_ptr().addr(), stmts.len());
        let (id, is_new) = self.stmt_slices.reserve(key, stmts);
        if is_new {
            self.syntax.stmt_slices.push(Vec::new());
            let handles = stmts.iter().map(|s| self.intern_stmt(s)).collect();
            self.syntax.stmt_slices[id as usize] = handles;
        }
        StmtSliceHandle::from_raw(id, range)
    }

    pub(crate) fn stmt_slice(&self, handle: StmtSliceHandle) -> &'a [Stmt] {
        self.stmt_slices.get(handle.raw_id())
    }

    #[expect(clippy::too_many_lines, reason = "dispatches over every Expr variant")]
    fn lower_expr(&mut self, expr: &'a Expr) -> ExprData {
        let is_constant = syntax::constant(expr);
        let kind = match expr {
            Expr::Name(name) => ExprKind::Name(self.intern_name(name)),
            Expr::NumberLiteral(lit) => ExprKind::Number(nodes::number_from_ast(&lit.value)),
            Expr::StringLiteral(lit) => ExprKind::String {
                value: lit.value.to_str().to_owned(),
                raw: self.intern_string(lit),
            },
            Expr::BytesLiteral(lit) => ExprKind::Bytes {
                raw: self.intern_bytes(lit),
            },
            Expr::BooleanLiteral(lit) => ExprKind::Bool(lit.value),
            Expr::NoneLiteral(_) => ExprKind::None,
            Expr::EllipsisLiteral(_) => ExprKind::Ellipsis,
            Expr::UnaryOp(unary) => ExprKind::UnaryOp {
                op: ops::from_unary_op(unary.op),
                operand: self.intern_expr(&unary.operand),
                raw: self.intern_unary_op(unary),
            },
            Expr::BinOp(bin) => ExprKind::BinOp {
                left: self.intern_expr(&bin.left),
                op: ops::from_operator(bin.op),
                right: self.intern_expr(&bin.right),
                raw: self.intern_bin_op(bin),
            },
            Expr::BoolOp(boolop) => ExprKind::BoolOp(self.intern_bool_op(boolop)),
            Expr::Compare(cmp) => ExprKind::Compare {
                ops: cmp.ops.iter().map(|&op| ops::from_cmp_op(op)).collect(),
                left: self.intern_expr(&cmp.operands[0]),
                comparators: cmp
                    .comparators()
                    .iter()
                    .map(|e| self.intern_expr(e))
                    .collect(),
                raw: self.intern_compare(cmp),
            },
            Expr::If(if_exp) => ExprKind::IfExp {
                test: self.intern_expr(&if_exp.test),
                body: self.intern_expr(&if_exp.body),
                orelse: self.intern_expr(&if_exp.orelse),
                raw: self.intern_if_exp(if_exp),
            },
            Expr::Named(named) => ExprKind::Named(self.intern_named_expr(named)),
            Expr::List(list) => ExprKind::List {
                elts: list.elts.iter().map(|e| self.intern_expr(e)).collect(),
                raw: self.intern_list(list),
            },
            Expr::Tuple(tuple) => ExprKind::Tuple {
                elts: tuple.elts.iter().map(|e| self.intern_expr(e)).collect(),
                raw: self.intern_tuple(tuple),
            },
            Expr::Set(set) => ExprKind::Set {
                elts: set.elts.iter().map(|e| self.intern_expr(e)).collect(),
                raw: self.intern_set(set),
            },
            Expr::Dict(dict) => ExprKind::Dict {
                items: dict
                    .items
                    .iter()
                    .map(|item| {
                        (
                            item.key.as_ref().map(|k| self.intern_expr(k)),
                            self.intern_expr(&item.value),
                        )
                    })
                    .collect(),
                raw: self.intern_dict(dict),
            },
            Expr::Subscript(sub) => ExprKind::Subscript(self.intern_subscript(sub)),
            Expr::Slice(slice) => ExprKind::Slice {
                lower: slice.lower.as_deref().map(|e| self.intern_expr(e)),
                upper: slice.upper.as_deref().map(|e| self.intern_expr(e)),
                step: slice.step.as_deref().map(|e| self.intern_expr(e)),
            },
            Expr::Attribute(attr) => ExprKind::Attribute(self.intern_attr(attr)),
            Expr::Call(call) => ExprKind::Call(self.intern_call(call)),
            Expr::Lambda(lambda) => ExprKind::Lambda(self.intern_lambda(lambda)),
            Expr::Starred(starred) => ExprKind::Starred(self.intern_starred(starred)),
            Expr::ListComp(comp) => ExprKind::ListComp(self.intern_list_comp(comp)),
            Expr::SetComp(comp) => ExprKind::SetComp(self.intern_set_comp(comp)),
            Expr::DictComp(comp) => ExprKind::DictComp(self.intern_dict_comp(comp)),
            Expr::Generator(generator) => ExprKind::Generator(self.intern_generator(generator)),
            Expr::Await(awaited) => ExprKind::Await {
                value: self.intern_expr(&awaited.value),
                raw: self.intern_await(awaited),
            },
            Expr::Yield(yielded) => ExprKind::Yield {
                value: yielded.value.as_deref().map(|e| self.intern_expr(e)),
                raw: self.intern_yield(yielded),
            },
            Expr::YieldFrom(yf) => ExprKind::YieldFrom {
                value: self.intern_expr(&yf.value),
                raw: self.intern_yield_from(yf),
            },
            Expr::FString(fstring) => {
                let mut parts = Vec::new();
                for part in &fstring.value {
                    match part {
                        ruff_python_ast::FStringPartRef::Literal(lit) => {
                            parts.push(SyntaxFStringPart::Literal(lit.value.to_string()));
                        }
                        ruff_python_ast::FStringPartRef::FString(fs) => {
                            parts.extend(self.lower_fstring_elements(&fs.elements));
                        }
                    }
                }
                ExprKind::FString(parts)
            }
            _ => ExprKind::Other,
        };
        ExprData { kind, is_constant }
    }

    fn lower_fstring_elements(
        &mut self,
        elements: &'a InterpolatedStringElements,
    ) -> Vec<SyntaxFStringPart> {
        elements
            .iter()
            .map(|element| match element {
                InterpolatedStringElement::Literal(lit) => {
                    SyntaxFStringPart::Literal(lit.value.to_string())
                }
                InterpolatedStringElement::Interpolation(field) => SyntaxFStringPart::Field {
                    expr: self.intern_expr(&field.expression),
                    debug_text: field.debug_text.as_ref().map(|d| d.as_str().to_owned()),
                    conversion: match field.conversion {
                        ConversionFlag::None => HirConversion::None,
                        ConversionFlag::Str => HirConversion::Str,
                        ConversionFlag::Repr => HirConversion::Repr,
                        ConversionFlag::Ascii => HirConversion::Ascii,
                    },
                    format_spec: field
                        .format_spec
                        .as_deref()
                        .map(|spec| self.lower_fstring_elements(&spec.elements)),
                },
            })
            .collect()
    }

    #[expect(clippy::unused_self, reason = "called via impl_syntax_slot! macro")]
    fn lower_name(&mut self, name: &'a ExprName) -> NameData {
        NameData {
            id: name.id.to_string(),
        }
    }

    fn lower_attr(&mut self, attr: &'a ExprAttribute) -> AttrData {
        AttrData {
            value: self.intern_expr(&attr.value),
            attr: attr.attr.to_string(),
            is_load: matches!(attr.ctx, ExprContext::Load),
        }
    }

    fn lower_call(&mut self, call: &'a ExprCall) -> CallData {
        CallData {
            func: self.intern_expr(&call.func),
            args: call
                .arguments
                .args
                .iter()
                .map(|a| self.intern_expr(a))
                .collect(),
            keywords: call
                .arguments
                .keywords
                .iter()
                .map(|k| self.intern_keyword(k))
                .collect(),
        }
    }

    fn lower_starred(&mut self, starred: &'a ExprStarred) -> StarredData {
        StarredData {
            value: self.intern_expr(&starred.value),
        }
    }

    fn lower_lambda(&mut self, lambda: &'a ExprLambda) -> LambdaData {
        let (posonly_count, non_variadic_params) = match lambda.parameters.as_deref() {
            Some(params) => (
                params.posonlyargs.len(),
                params
                    .iter_non_variadic_params()
                    .map(|p| self.intern_param_with_default(p))
                    .collect(),
            ),
            None => (0, Vec::new()),
        };
        LambdaData {
            posonly_count,
            non_variadic_params,
            body: self.intern_expr(&lambda.body),
        }
    }

    fn lower_function_def(&mut self, def: &'a StmtFunctionDef) -> FunctionDefData {
        let decorators = def
            .decorator_list
            .iter()
            .map(|d| self.intern_decorator(d))
            .collect();
        let returns = def.returns.as_deref().map(|r| self.intern_expr(r));
        let mut parameters: Vec<_> = def
            .parameters
            .iter_non_variadic_params()
            .map(|p| self.intern_parameter(&p.parameter))
            .collect();
        if let Some(vararg) = def.parameters.vararg.as_deref() {
            parameters.push(self.intern_parameter(vararg));
        }
        if let Some(kwarg) = def.parameters.kwarg.as_deref() {
            parameters.push(self.intern_parameter(kwarg));
        }
        let all_params = def
            .parameters
            .iter()
            .map(|p| (self.intern_parameter(p.as_parameter()), p.is_variadic()))
            .collect();
        let non_variadic_defaults = def
            .parameters
            .iter_non_variadic_params()
            .filter_map(|p| p.default.as_deref().map(|d| self.intern_expr(d)))
            .collect();
        let non_variadic_param_defaults = def
            .parameters
            .iter_non_variadic_params()
            .map(|p| p.default.as_deref().map(|d| self.intern_expr(d)))
            .collect();
        let p = &def.parameters;
        let signature_annotations = [&p.args, &p.posonlyargs]
            .into_iter()
            .flatten()
            .map(|param| &param.parameter)
            .chain(p.vararg.as_deref())
            .chain(p.kwonlyargs.iter().map(|param| &param.parameter))
            .chain(p.kwarg.as_deref())
            .filter_map(|param| param.annotation())
            .chain(def.returns.as_deref())
            .map(|e| self.intern_expr(e))
            .collect();
        let setter_annotation = def
            .parameters
            .iter_non_variadic_params()
            .nth(1)
            .and_then(|param| param.parameter.annotation.as_deref())
            .map(|e| self.intern_expr(e));
        FunctionDefData {
            name: def.name.to_string(),
            name_range: Span::from_text_range(def.name.range()),
            is_async: def.is_async,
            decorators,
            returns,
            parameters,
            all_params,
            non_variadic_defaults,
            non_variadic_param_defaults,
            signature_annotations,
            setter_annotation,
        }
    }

    fn lower_parameter(&mut self, param: &'a Parameter) -> ParameterData {
        ParameterData {
            name: param.name.to_string(),
            name_range: Span::from_text_range(param.name.range()),
            annotation: param.annotation.as_deref().map(|e| self.intern_expr(e)),
        }
    }

    fn lower_param_with_default(
        &mut self,
        param: &'a ParameterWithDefault,
    ) -> ParamWithDefaultData {
        ParamWithDefaultData {
            name: param.name().to_string(),
            default: param.default.as_deref().map(|e| self.intern_expr(e)),
        }
    }

    fn lower_keyword(&mut self, kw: &'a Keyword) -> KeywordData {
        KeywordData {
            arg: kw.arg.as_ref().map(ToString::to_string),
            value: self.intern_expr(&kw.value),
        }
    }

    fn lower_comprehension(&mut self, comp: &'a Comprehension) -> ComprehensionData {
        ComprehensionData {
            target: self.intern_expr(&comp.target),
            iterable: self.intern_expr(&comp.iter),
            is_async: comp.is_async,
            ifs: comp.ifs.iter().map(|e| self.intern_expr(e)).collect(),
        }
    }

    fn lower_list_comp(&mut self, comp: &'a ExprListComp) -> CompData {
        CompData {
            elt: self.intern_expr(&comp.elt),
            generators: comp
                .generators
                .iter()
                .map(|g| self.intern_comprehension(g))
                .collect(),
        }
    }

    fn lower_set_comp(&mut self, comp: &'a ExprSetComp) -> CompData {
        CompData {
            elt: self.intern_expr(&comp.elt),
            generators: comp
                .generators
                .iter()
                .map(|g| self.intern_comprehension(g))
                .collect(),
        }
    }

    fn lower_dict_comp(&mut self, comp: &'a ExprDictComp) -> DictCompData {
        let key = match comp.key.as_deref() {
            Some(k) => self.intern_expr(k),
            None => self.intern_expr(&comp.value),
        };
        DictCompData {
            key,
            value: self.intern_expr(&comp.value),
            generators: comp
                .generators
                .iter()
                .map(|g| self.intern_comprehension(g))
                .collect(),
        }
    }

    fn lower_generator(&mut self, generator: &'a ExprGenerator) -> CompData {
        CompData {
            elt: self.intern_expr(&generator.elt),
            generators: generator
                .generators
                .iter()
                .map(|g| self.intern_comprehension(g))
                .collect(),
        }
    }

    fn lower_for(&mut self, stmt: &'a StmtFor) -> ForData {
        ForData {
            is_async: stmt.is_async,
            target: self.intern_expr(&stmt.target),
            iterable: self.intern_expr(&stmt.iter),
            body: self.intern_stmt_slice(&stmt.body),
            has_orelse: !stmt.orelse.is_empty(),
        }
    }

    fn lower_while(&mut self, stmt: &'a StmtWhile) -> WhileData {
        WhileData {
            is_endless: flow::is_true(&stmt.test),
            test: self.intern_expr(&stmt.test),
            body: self.intern_stmt_slice(&stmt.body),
            has_orelse: !stmt.orelse.is_empty(),
        }
    }

    fn lower_pattern(&mut self, pattern: &'a Pattern) -> PatternData {
        match pattern {
            Pattern::MatchValue(v) => PatternData::Value(self.intern_expr(&v.value)),
            Pattern::MatchSingleton(s) => PatternData::Singleton(match s.value {
                Singleton::None => HirSingleton::None,
                Singleton::True => HirSingleton::True,
                Singleton::False => HirSingleton::False,
            }),
            Pattern::MatchSequence(s) => PatternData::Sequence(self.intern_match_seq(s)),
            Pattern::MatchMapping(m) => PatternData::Mapping(self.intern_match_map(m)),
            Pattern::MatchAs(a) => PatternData::As {
                pattern: a.pattern.as_deref().map(|p| self.intern_pattern(p)),
                name: a
                    .name
                    .as_ref()
                    .map(|n| (n.to_string(), Span::from_text_range(n.range()))),
            },
            Pattern::MatchOr(o) => PatternData::Or(self.intern_match_or(o)),
            Pattern::MatchClass(c) => PatternData::Class(self.intern_match_class(c)),
            Pattern::MatchStar(s) => PatternData::Star(s.name.as_ref().map(ToString::to_string)),
        }
    }

    fn lower_match_seq(&mut self, seq: &'a PatternMatchSequence) -> MatchSeqData {
        MatchSeqData {
            patterns: seq
                .patterns
                .iter()
                .map(|p| self.intern_pattern(p))
                .collect(),
        }
    }

    fn lower_match_map(&mut self, map: &'a PatternMatchMapping) -> MatchMapData {
        let mut keys = Vec::new();
        let mut patterns = Vec::new();
        for (k, p) in map.key_pattern_pairs() {
            keys.push(self.intern_expr(k));
            patterns.push(self.intern_pattern(p));
        }
        MatchMapData {
            keys,
            patterns,
            rest: map
                .rest()
                .map(|r| (r.id.to_string(), Span::from_text_range(r.range()))),
        }
    }

    fn lower_match_class(&mut self, cls: &'a PatternMatchClass) -> MatchClassData {
        let mut keyword_attrs = Vec::new();
        let mut keyword_patterns = Vec::new();
        for item in &cls.arguments.items {
            if let PatternOrKeyword::Keyword(kw) = item {
                keyword_attrs.push(kw.attr.to_string());
                keyword_patterns.push(self.intern_pattern(&kw.pattern));
            }
        }
        MatchClassData {
            cls: self.intern_expr(&cls.cls),
            positionals: cls
                .arguments
                .iter_positionals()
                .map(|p| self.intern_pattern(p))
                .collect(),
            keyword_attrs,
            keyword_patterns,
        }
    }

    fn lower_match_or(&mut self, or: &'a PatternMatchOr) -> MatchOrData {
        MatchOrData {
            patterns: or.patterns.iter().map(|p| self.intern_pattern(p)).collect(),
        }
    }

    fn lower_import_from(&mut self, import: &'a StmtImportFrom) -> ImportFromData {
        ImportFromData {
            module: import.module.as_ref().map(ToString::to_string),
            level: import.level,
            is_lazy: import.is_lazy,
            names: import.names.iter().map(|a| self.intern_alias(a)).collect(),
        }
    }

    #[expect(clippy::unused_self, reason = "called via impl_syntax_slot! macro")]
    fn lower_alias(&mut self, alias: &'a Alias) -> AliasData {
        AliasData {
            name: alias.name.to_string(),
            asname: alias
                .asname
                .as_ref()
                .map(|n| (n.to_string(), Span::from_text_range(n.range()))),
            bound_name: program::bound_name(alias, false).to_owned(),
            bound_name_from: program::bound_name(alias, true).to_owned(),
        }
    }

    fn lower_raise(&mut self, raise: &'a StmtRaise) -> RaiseData {
        RaiseData {
            exc: raise.exc.as_deref().map(|e| self.intern_expr(e)),
            cause: raise.cause.as_deref().map(|e| self.intern_expr(e)),
        }
    }

    fn lower_assert(&mut self, assert: &'a StmtAssert) -> AssertData {
        AssertData {
            test: self.intern_expr(&assert.test),
            msg: assert.msg.as_deref().map(|e| self.intern_expr(e)),
        }
    }

    fn lower_try(&mut self, stmt: &'a StmtTry) -> TryData {
        let handler_names = stmt
            .handlers
            .iter()
            .filter_map(|h| {
                let ExceptHandler::ExceptHandler(h) = h;
                h.name.as_ref().map(ToString::to_string)
            })
            .collect();
        TryData {
            is_star: stmt.is_star,
            body: self.intern_stmt_slice(&stmt.body),
            has_handlers: !stmt.handlers.is_empty(),
            has_finalbody: !stmt.finalbody.is_empty(),
            handler_names,
        }
    }

    fn lower_with(&mut self, stmt: &'a StmtWith) -> WithData {
        WithData {
            is_async: stmt.is_async,
            body: self.intern_stmt_slice(&stmt.body),
            items: stmt
                .items
                .iter()
                .map(|i| self.intern_with_item(i))
                .collect(),
        }
    }

    fn lower_with_item(&mut self, item: &'a WithItem) -> WithItemData {
        WithItemData {
            context_expr: self.intern_expr(&item.context_expr),
            optional_vars: item.optional_vars.as_deref().map(|e| self.intern_expr(e)),
        }
    }

    fn lower_decorator(&mut self, dec: &'a Decorator) -> DecoratorData {
        DecoratorData {
            expression: self.intern_expr(&dec.expression),
        }
    }

    fn lower_import(&mut self, import: &'a StmtImport) -> ImportData {
        ImportData {
            is_lazy: import.is_lazy,
            names: import.names.iter().map(|a| self.intern_alias(a)).collect(),
        }
    }

    fn lower_except_handler(
        &mut self,
        handler: &'a ExceptHandlerExceptHandler,
    ) -> ExceptHandlerData {
        ExceptHandlerData {
            type_: handler.type_.as_deref().map(|e| self.intern_expr(e)),
            name: handler
                .name
                .as_ref()
                .map(|n| (n.to_string(), Span::from_text_range(n.range()))),
            body: self.intern_stmt_slice(&handler.body),
        }
    }

    fn lower_class_def(&mut self, class: &'a StmtClassDef) -> ClassDefData {
        ClassDefData {
            name: class.name.to_string(),
            name_range: Span::from_text_range(class.name.range()),
            bases: class.bases().iter().map(|b| self.intern_expr(b)).collect(),
            decorators: class
                .decorator_list
                .iter()
                .map(|d| self.intern_decorator(d))
                .collect(),
            body: class.body.iter().map(|s| self.intern_stmt(s)).collect(),
            keywords: class
                .arguments
                .as_deref()
                .into_iter()
                .flat_map(|args| args.keywords.iter())
                .map(|kw| self.intern_keyword(kw))
                .collect(),
        }
    }

    fn lower_named_expr(&mut self, named: &'a ExprNamed) -> NamedExprData {
        NamedExprData {
            target: self.intern_expr(&named.target),
            value: self.intern_expr(&named.value),
        }
    }

    fn lower_bool_op(&mut self, boolop: &'a ExprBoolOp) -> BoolOpData {
        BoolOpData {
            op: ops::from_bool_op(boolop.op),
            values: boolop.values.iter().map(|e| self.intern_expr(e)).collect(),
        }
    }

    fn lower_subscript(&mut self, sub: &'a ExprSubscript) -> SubscriptData {
        let slice_bounds = sub.slice.as_slice_expr().map(|slice| {
            [
                slice.lower.as_deref().map(|e| self.intern_expr(e)),
                slice.upper.as_deref().map(|e| self.intern_expr(e)),
                slice.step.as_deref().map(|e| self.intern_expr(e)),
            ]
        });
        SubscriptData {
            value: self.intern_expr(&sub.value),
            slice: self.intern_expr(&sub.slice),
            slice_bounds,
        }
    }

    fn lower_assign(&mut self, assign: &'a StmtAssign) -> AssignData {
        AssignData {
            targets: assign.targets.iter().map(|e| self.intern_expr(e)).collect(),
            value: self.intern_expr(&assign.value),
        }
    }

    fn lower_aug_assign(&mut self, assign: &'a StmtAugAssign) -> AugAssignData {
        AugAssignData {
            target: self.intern_expr(&assign.target),
            value: self.intern_expr(&assign.value),
            op: ops::from_operator(assign.op),
        }
    }

    fn lower_stmt(&mut self, stmt: &'a Stmt) -> StmtData {
        match stmt {
            Stmt::Assign(a) => StmtData::Assign(self.intern_assign(a)),
            Stmt::AnnAssign(ann) => StmtData::AnnAssign {
                target: self.intern_expr(&ann.target),
                annotation: self.intern_expr(&ann.annotation),
                value: ann.value.as_deref().map(|v| self.intern_expr(v)),
            },
            Stmt::FunctionDef(f) => StmtData::FunctionDef(self.intern_function_def(f)),
            Stmt::Import(i) => StmtData::Import(self.intern_import(i)),
            Stmt::ImportFrom(i) => StmtData::ImportFrom(self.intern_import_from(i)),
            Stmt::Pass(_) => StmtData::Pass,
            Stmt::Expr(e) if e.value.is_string_literal_expr() => StmtData::StringExpr,
            _ => StmtData::Other,
        }
    }

    fn lower_await(&mut self, awaited: &'a ExprAwait) -> ExprHandle {
        self.intern_expr(&awaited.value)
    }

    fn lower_yield(&mut self, yielded: &'a ExprYield) -> Option<ExprHandle> {
        yielded.value.as_deref().map(|e| self.intern_expr(e))
    }

    fn lower_yield_from(&mut self, yf: &'a ExprYieldFrom) -> ExprHandle {
        self.intern_expr(&yf.value)
    }

    #[expect(clippy::unused_self, reason = "called via impl_syntax_slot! macro")]
    fn lower_string(&mut self, lit: &'a ExprStringLiteral) -> String {
        lit.value.to_str().to_owned()
    }

    #[expect(clippy::unused_self, reason = "called via impl_syntax_slot! macro")]
    fn lower_bytes(&mut self, lit: &'a ExprBytesLiteral) -> Vec<u8> {
        lit.value.bytes().collect()
    }
}

#[cfg(test)]
mod tests;
