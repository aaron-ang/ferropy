//! Frontend AST arena mapping opaque [`ferropy_hir::handles`] IDs back to
//! borrowed `&'a ruff_python_ast::*` references without exposing AST types or
//! lifetimes to code generation.

use std::{cell::RefCell, collections::HashMap, hash::Hash, ptr};

use ferropy_hir::handles::{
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
use ferropy_hir::span::{Offset, Span};
use ruff_python_ast::{
    Alias, Comprehension, Decorator, ExceptHandlerExceptHandler, Expr, ExprAttribute, ExprAwait,
    ExprBinOp, ExprBoolOp, ExprBytesLiteral, ExprCall, ExprCompare, ExprDict, ExprDictComp,
    ExprGenerator, ExprIf, ExprLambda, ExprList, ExprListComp, ExprName, ExprNamed, ExprSet,
    ExprSetComp, ExprStarred, ExprStringLiteral, ExprSubscript, ExprTuple, ExprUnaryOp, ExprYield,
    ExprYieldFrom, Keyword, Parameter, ParameterWithDefault, Pattern, PatternMatchClass,
    PatternMatchMapping, PatternMatchOr, PatternMatchSequence, Stmt, StmtAssert, StmtAssign,
    StmtAugAssign, StmtClassDef, StmtFor, StmtFunctionDef, StmtImport, StmtImportFrom, StmtRaise,
    StmtTry, StmtWhile, StmtWith, WithItem,
};
use ruff_text_size::Ranged;

use super::span::SpanExt;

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
        if let Some(&id) = self.index.get(&key) {
            return id;
        }
        let id = u32::try_from(self.items.len()).expect("AST arena exceeded u32::MAX entries");
        self.items.push(item);
        self.index.insert(key, id);
        id
    }

    fn get(&self, id: u32) -> T {
        self.items[id as usize]
    }
}

/// Pointer-deduplicating arena for borrowed `ruff_python_ast` nodes.
#[derive(Default)]
#[allow(dead_code)] // Slots are wired into the Frontend trait in the next PR.
pub(crate) struct NodeArena<'a> {
    exprs: RefCell<Slot<&'a Expr>>,
    names: RefCell<Slot<&'a ExprName>>,
    attrs: RefCell<Slot<&'a ExprAttribute>>,
    calls: RefCell<Slot<&'a ExprCall>>,
    starred: RefCell<Slot<&'a ExprStarred>>,
    lambdas: RefCell<Slot<&'a ExprLambda>>,
    function_defs: RefCell<Slot<&'a StmtFunctionDef>>,
    parameters: RefCell<Slot<&'a Parameter>>,
    params_with_default: RefCell<Slot<&'a ParameterWithDefault>>,
    keywords: RefCell<Slot<&'a Keyword>>,
    comprehensions: RefCell<Slot<&'a Comprehension>>,
    list_comps: RefCell<Slot<&'a ExprListComp>>,
    set_comps: RefCell<Slot<&'a ExprSetComp>>,
    dict_comps: RefCell<Slot<&'a ExprDictComp>>,
    generators: RefCell<Slot<&'a ExprGenerator>>,
    fors: RefCell<Slot<&'a StmtFor>>,
    whiles: RefCell<Slot<&'a StmtWhile>>,
    stmt_slices: RefCell<Slot<&'a [Stmt], (usize, usize)>>,
    patterns: RefCell<Slot<&'a Pattern>>,
    match_seqs: RefCell<Slot<&'a PatternMatchSequence>>,
    match_maps: RefCell<Slot<&'a PatternMatchMapping>>,
    match_classes: RefCell<Slot<&'a PatternMatchClass>>,
    match_ors: RefCell<Slot<&'a PatternMatchOr>>,
    import_froms: RefCell<Slot<&'a StmtImportFrom>>,
    aliases: RefCell<Slot<&'a Alias>>,
    raises: RefCell<Slot<&'a StmtRaise>>,
    asserts: RefCell<Slot<&'a StmtAssert>>,
    tries: RefCell<Slot<&'a StmtTry>>,
    withs: RefCell<Slot<&'a StmtWith>>,
    with_items: RefCell<Slot<&'a WithItem>>,
    decorators: RefCell<Slot<&'a Decorator>>,
    imports: RefCell<Slot<&'a StmtImport>>,
    except_handlers: RefCell<Slot<&'a ExceptHandlerExceptHandler>>,
    class_defs: RefCell<Slot<&'a StmtClassDef>>,
    named_exprs: RefCell<Slot<&'a ExprNamed>>,
    bool_ops: RefCell<Slot<&'a ExprBoolOp>>,
    subscripts: RefCell<Slot<&'a ExprSubscript>>,
    assigns: RefCell<Slot<&'a StmtAssign>>,
    aug_assigns: RefCell<Slot<&'a StmtAugAssign>>,
    stmts: RefCell<Slot<&'a Stmt>>,
    unary_ops: RefCell<Slot<&'a ExprUnaryOp>>,
    bin_ops: RefCell<Slot<&'a ExprBinOp>>,
    compares: RefCell<Slot<&'a ExprCompare>>,
    if_exps: RefCell<Slot<&'a ExprIf>>,
    lists: RefCell<Slot<&'a ExprList>>,
    tuples: RefCell<Slot<&'a ExprTuple>>,
    sets: RefCell<Slot<&'a ExprSet>>,
    dicts: RefCell<Slot<&'a ExprDict>>,
    awaits: RefCell<Slot<&'a ExprAwait>>,
    yields: RefCell<Slot<&'a ExprYield>>,
    yield_froms: RefCell<Slot<&'a ExprYieldFrom>>,
    strings: RefCell<Slot<&'a ExprStringLiteral>>,
    bytes: RefCell<Slot<&'a ExprBytesLiteral>>,
}

macro_rules! impl_arena_slot {
    ($field:ident, $intern:ident, $get:ident, $ast:ty, $handle:ty) => {
        #[allow(dead_code)]
        pub(crate) fn $intern(&self, node: &'a $ast) -> $handle {
            let key = ptr::from_ref(node).addr();
            let id = self.$field.borrow_mut().intern(key, node);
            <$handle>::from_raw(id, Span::from_text_range(node.range()))
        }

        #[allow(dead_code)]
        pub(crate) fn $get(&self, handle: $handle) -> &'a $ast {
            self.$field.borrow().get(handle.raw_id())
        }
    };
}

impl<'a> NodeArena<'a> {
    impl_arena_slot!(exprs, intern_expr, expr, Expr, ExprHandle);
    impl_arena_slot!(names, intern_name, name, ExprName, NameHandle);
    impl_arena_slot!(attrs, intern_attr, attr, ExprAttribute, AttrHandle);
    impl_arena_slot!(calls, intern_call, call, ExprCall, CallHandle);
    impl_arena_slot!(starred, intern_starred, starred, ExprStarred, StarredHandle);
    impl_arena_slot!(lambdas, intern_lambda, lambda, ExprLambda, LambdaHandle);
    impl_arena_slot!(
        function_defs,
        intern_function_def,
        function_def,
        StmtFunctionDef,
        FunctionDefHandle
    );
    impl_arena_slot!(
        parameters,
        intern_parameter,
        parameter,
        Parameter,
        ParameterHandle
    );
    impl_arena_slot!(
        params_with_default,
        intern_param_with_default,
        param_with_default,
        ParameterWithDefault,
        ParamWithDefaultHandle
    );
    impl_arena_slot!(keywords, intern_keyword, keyword, Keyword, KeywordHandle);
    impl_arena_slot!(
        comprehensions,
        intern_comprehension,
        comprehension,
        Comprehension,
        ComprehensionHandle
    );
    impl_arena_slot!(
        list_comps,
        intern_list_comp,
        list_comp,
        ExprListComp,
        ListCompHandle
    );
    impl_arena_slot!(
        set_comps,
        intern_set_comp,
        set_comp,
        ExprSetComp,
        SetCompHandle
    );
    impl_arena_slot!(
        dict_comps,
        intern_dict_comp,
        dict_comp,
        ExprDictComp,
        DictCompHandle
    );
    impl_arena_slot!(
        generators,
        intern_generator,
        generator,
        ExprGenerator,
        GeneratorHandle
    );
    impl_arena_slot!(fors, intern_for, r#for, StmtFor, ForHandle);
    impl_arena_slot!(whiles, intern_while, r#while, StmtWhile, WhileHandle);
    impl_arena_slot!(patterns, intern_pattern, pattern, Pattern, PatternHandle);
    impl_arena_slot!(
        match_seqs,
        intern_match_seq,
        match_seq,
        PatternMatchSequence,
        MatchSeqHandle
    );
    impl_arena_slot!(
        match_maps,
        intern_match_map,
        match_map,
        PatternMatchMapping,
        MatchMapHandle
    );
    impl_arena_slot!(
        match_classes,
        intern_match_class,
        match_class,
        PatternMatchClass,
        MatchClassHandle
    );
    impl_arena_slot!(
        match_ors,
        intern_match_or,
        match_or,
        PatternMatchOr,
        MatchOrHandle
    );
    impl_arena_slot!(
        import_froms,
        intern_import_from,
        import_from,
        StmtImportFrom,
        ImportFromHandle
    );
    impl_arena_slot!(aliases, intern_alias, alias, Alias, AliasHandle);
    impl_arena_slot!(raises, intern_raise, raise, StmtRaise, RaiseHandle);
    impl_arena_slot!(asserts, intern_assert, assert, StmtAssert, AssertHandle);
    impl_arena_slot!(tries, intern_try, r#try, StmtTry, TryHandle);
    impl_arena_slot!(withs, intern_with, with, StmtWith, WithHandle);
    impl_arena_slot!(
        with_items,
        intern_with_item,
        with_item,
        WithItem,
        WithItemHandle
    );
    impl_arena_slot!(
        decorators,
        intern_decorator,
        decorator,
        Decorator,
        DecoratorHandle
    );
    impl_arena_slot!(imports, intern_import, import, StmtImport, ImportHandle);
    impl_arena_slot!(
        except_handlers,
        intern_except_handler,
        except_handler,
        ExceptHandlerExceptHandler,
        ExceptHandlerHandle
    );
    impl_arena_slot!(
        class_defs,
        intern_class_def,
        class_def,
        StmtClassDef,
        ClassDefHandle
    );
    impl_arena_slot!(
        named_exprs,
        intern_named_expr,
        named_expr,
        ExprNamed,
        NamedExprHandle
    );
    impl_arena_slot!(bool_ops, intern_bool_op, bool_op, ExprBoolOp, BoolOpHandle);
    impl_arena_slot!(
        subscripts,
        intern_subscript,
        subscript,
        ExprSubscript,
        SubscriptHandle
    );
    impl_arena_slot!(assigns, intern_assign, assign, StmtAssign, AssignHandle);
    impl_arena_slot!(
        aug_assigns,
        intern_aug_assign,
        aug_assign,
        StmtAugAssign,
        AugAssignHandle
    );
    impl_arena_slot!(stmts, intern_stmt, stmt, Stmt, StmtHandle);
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
    impl_arena_slot!(awaits, intern_await, r#await, ExprAwait, AwaitHandle);
    impl_arena_slot!(yields, intern_yield, r#yield, ExprYield, YieldHandle);
    impl_arena_slot!(
        yield_froms,
        intern_yield_from,
        yield_from,
        ExprYieldFrom,
        YieldFromHandle
    );
    impl_arena_slot!(
        strings,
        intern_string,
        string,
        ExprStringLiteral,
        StringHandle
    );
    impl_arena_slot!(bytes, intern_bytes, bytes, ExprBytesLiteral, BytesHandle);

    #[allow(dead_code)]
    pub(crate) fn intern_stmt_slice(&self, stmts: &'a [Stmt]) -> StmtSliceHandle {
        let range = match (stmts.first(), stmts.last()) {
            (Some(first), Some(last)) => Span::new(
                Span::from_text_range(first.range()).start(),
                Span::from_text_range(last.range()).end(),
            ),
            _ => Span::new(Offset::new(0), Offset::new(0)),
        };
        let key = (stmts.as_ptr().addr(), stmts.len());
        let id = self.stmt_slices.borrow_mut().intern(key, stmts);
        StmtSliceHandle::from_raw(id, range)
    }

    #[allow(dead_code)]
    pub(crate) fn stmt_slice(&self, handle: StmtSliceHandle) -> &'a [Stmt] {
        self.stmt_slices.borrow().get(handle.raw_id())
    }
}

#[cfg(test)]
mod tests;
