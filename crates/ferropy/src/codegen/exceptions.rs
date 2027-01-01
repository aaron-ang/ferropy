use std::{collections::HashSet, mem};

use anyhow::{Context, Result, bail};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Emitter, Unsupported,
    classes::{self, ClassGuard},
    expr::{self, Typed},
    imports,
    operands::Operand,
    stmt, unwind,
};
use crate::hir::dunder::Dunder;
use crate::hir::span::Spanned;
use crate::hir::{
    body::{BlockId, HirBody, HirExceptHandler},
    nodes::{
        AssertNode, AttrNode, CallNode, ExceptHandlerNode, ExprNode, OwnedCallNode, RaiseNode,
        TryNode, WithItemNode, WithNode,
    },
    resolve::{ExceptionAttribute as Attribute, Lookup, exceptions as resolve_exceptions},
};
use crate::rust_type::{Class, RustType};

// The names bound and poisoned around the clauses that handle an exception.
struct Handling {
    // Where a clause starts.
    entry: HashSet<String>,
    poisoned: HashSet<String>,
    // Where the statement ends, or `None` while no path ends it.
    after: Option<HashSet<String>>,
    poisoned_after: HashSet<String>,
    // Whether a clause reaches its end.
    handled: bool,
}

impl Emitter<'_, '_> {
    // Python evaluates the exception and then its cause, and only then makes
    // an instance of either that is a class.
    pub(super) fn raise(&mut self, raise: RaiseNode<'_>) -> Result<()> {
        let Some(raised) = raise.exc() else {
            let Some((id, raised)) = self.caught.last_mut() else {
                bail!("{}: no exception to raise", self.location(raise.start()));
            };
            *raised = true;
            let error = quote!(#id.clone());
            let code = self.raise_expr(&error);
            self.push(quote!(#code;));
            return Ok(());
        };
        let Some(cause) = raise.cause() else {
            let exception = self.exception(raised)?;
            let code = self.raise_expr(&exception);
            self.push(quote!(#code;));
            return Ok(());
        };
        let read = self.is_class(raised)? && self.reads_class(cause);
        if read || self.reads_class(raised) {
            return self.raise_class(raised, cause);
        }
        let late = self.is_class(raised)? && !self.is_class(cause)?;
        let first = if late { Some(self.cause(cause)?) } else { None };
        let (exception, anew) = self.made(raised)?;
        let code = if let Some(cause) = first {
            let raised = self.raise_expr(&quote!(#exception.caused_by(cause)));
            quote!({
                let cause = #cause;
                #raised;
            })
        } else {
            let cause = self.cause(cause)?;
            // Making the cause can fail, and then the exception is not raised.
            let mark = anew.then(|| quote!(.raised_anew()));
            let raised = self.raise_expr(&quote!(#exception.caused_by(#cause)#mark));
            quote!(#raised;)
        };
        self.push(code);
        Ok(())
    }

    // Report whether `expr` reads a value that is a class, or that can be one.
    pub(super) fn reads_class(&self, expr: ExprNode<'_>) -> bool {
        let mixed = RustType::Optional(&RustType::Class);
        self.held_class(&Operand::Expr(expr))
            || matches!(self.ty(&expr), Ok(ty) if ty == RustType::Value || ty == mixed)
    }

    // Raise `raised` from `cause`, where either reads a value that can be a class.
    // Both values are read before either class is called.
    fn raise_class(&mut self, raised: ExprNode<'_>, cause: ExprNode<'_>) -> Result<()> {
        let mut reads = TokenStream::new();
        let exception = if self.reads_class(raised) {
            let value = self.boxed(raised.as_ast())?;
            reads.extend(quote!(let raised = #value;));
            quote!(raised.instance()?)
        } else {
            self.exception(raised)?
        };
        let cause = if self.reads_class(cause) {
            let value = self.boxed(cause.as_ast())?;
            reads.extend(quote!(let cause = #value;));
            quote!(cause.optional(Value::instance)?)
        } else {
            let made = self.cause(cause)?;
            if self.is_class(cause)? {
                made
            } else {
                reads.extend(quote!(let cause = #made;));
                quote!(cause)
            }
        };
        self.push(quote!({
            #reads
            let exception = #exception;
            let cause = #cause;
            return Err(exception.raised_anew().caused_by(cause));
        }));
        Ok(())
    }

    fn is_class(&self, expr: ExprNode<'_>) -> Result<bool> {
        Ok(
            resolve_exceptions::builtin_exception_kind(&self.resolve(), expr.as_ast()).is_some()
                || self.held_class(&Operand::Expr(expr))
                || matches!(self.class_of(expr.as_ast())?, Some((_, true))),
        )
    }

    fn cause(&mut self, expr: ExprNode<'_>) -> Result<TokenStream> {
        if self.constructs(expr)? {
            let cause = self.exception(expr)?;
            return Ok(quote!(Some(#cause)));
        }
        if self.reads_class(expr) {
            let value = self.boxed(expr.as_ast())?;
            return Ok(quote!(#value.optional(Value::instance)?));
        }
        self.expected(expr.as_ast(), RustType::Exception.optional())
    }

    // Report whether `expr` names a class of exceptions or calls a built-in
    // one.
    fn constructs(&self, expr: ExprNode<'_>) -> Result<bool> {
        let class = expr.as_call().map_or(expr, CallNode::func);
        Ok(
            resolve_exceptions::builtin_exception_kind(&self.resolve(), class.as_ast()).is_some()
                || self.is_class(expr)?,
        )
    }

    // Python evaluates the message only when the test fails.
    pub(super) fn assert(&mut self, assert: AssertNode<'_>) -> Result<()> {
        let before = self.bound.clone();
        let test = self.condition(assert.test().as_ast())?;
        self.bind_named(&before, assert.test(), Some(false));
        let fails = self.capture(|scope| {
            let message = match assert.msg() {
                Some(_) if scope.resolve().assert_passes(assert) => {
                    let mismatch = expr::mismatch();
                    scope.push(quote!(#mismatch;));
                    return Ok(());
                }
                Some(message) => {
                    let message = scope.boxed(message.as_ast())?;
                    quote!([#message])
                }
                None => quote!([]),
            };
            scope.push(quote! {
                return Err(rt::Exception::raised(rt::ExceptionKind::AssertionError, #message));
            });
            Ok(())
        })?;
        self.bind_named(&before, assert.test(), Some(true));
        self.push(if self.resolve().expr_is_false(assert.test()) {
            fails
        } else {
            quote!(if !(#test) { #fails })
        });
        Ok(())
    }

    // The exception that `raise` makes of `expr`, which can be a class.
    pub(super) fn exception(&mut self, expr: ExprNode<'_>) -> Result<TokenStream> {
        let (made, anew) = self.made(expr)?;
        Ok(if anew {
            quote!(#made.raised_anew())
        } else {
            made
        })
    }

    // As `exception`, without the new mark that a group which a value names
    // needs, and whether it needs one.
    fn made(&mut self, expr: ExprNode<'_>) -> Result<(TokenStream, bool)> {
        if let Some(call) = expr.as_call()
            && let Some(made) =
                self.builtin_exception(call.func(), &call.args().collect::<Vec<_>>())?
        {
            return Ok((made, false));
        }
        if let Some(made) = self.builtin_exception(expr, &[])? {
            return Ok((made, false));
        }
        if self.reads_class(expr) {
            let value = self.boxed(expr.as_ast())?;
            return Ok((quote!(#value.instance()?), true));
        }
        let Some((class, true)) = self.class_of(expr.as_ast())? else {
            let made = self.expected(expr.as_ast(), RustType::Exception)?;
            // A group that a value names needs a new mark, which
            // `raised_anew` gives it. A non-group class of the program is
            // never a group, and an unknown type may be one.
            let anew =
                resolve_exceptions::raised_anew(&self.resolve(), expr.as_ast(), self.ty(&expr)?);
            return Ok((made, anew));
        };
        let ClassGuard::Declared(guard) = self.class_guard(expr.as_ast(), "calling")? else {
            return Ok((quote!(unreachable!()), false));
        };
        let call = OwnedCallNode::empty(expr);
        let object = self.construct(call.as_node(), class, self.program.classes.exact(class))?;
        let object = imports::guarded(guard, object);
        let made = self.converted(object, RustType::Exception, expr.start())?;
        Ok((made, false))
    }

    // Report whether `expr` names a built-in class of exception groups.
    pub(super) fn names_group(&self, expr: ExprNode<'_>) -> bool {
        resolve_exceptions::builtin_exception_kind(&self.resolve(), expr.as_ast())
            .is_some_and(|(_, is_group)| is_group)
    }

    // The exception that calling the built-in class `class` with `args`
    // makes, or `None` when `class` is not one.
    pub(super) fn builtin_exception(
        &mut self,
        class: ExprNode<'_>,
        args: &[ExprNode<'_>],
    ) -> Result<Option<TokenStream>> {
        let Some((kind_name, is_group)) =
            resolve_exceptions::builtin_exception_kind(&self.resolve(), class.as_ast())
        else {
            return Ok(None);
        };
        let kind = format_ident!("{kind_name}");
        let arguments = if args.iter().any(|arg| arg.is_starred()) {
            let args: Vec<_> = args.iter().copied().map(Operand::Expr).collect();
            self.elements(&args)?
        } else {
            let values = args.iter().map(|arg| self.boxed(arg.as_ast()));
            let values = values.collect::<Result<Vec<_>>>()?;
            quote!([#(#values),*])
        };
        // Creating a group checks its arguments, which can raise.
        Ok(Some(if is_group {
            quote!(rt::Exception::group(rt::ExceptionKind::#kind, #arguments)?)
        } else {
            quote!(rt::Exception::raised(rt::ExceptionKind::#kind, #arguments))
        }))
    }

    // An object of `class`, a class of the program that takes the arguments of
    // the built-in class `builtin`.
    pub(super) fn instantiate(
        &mut self,
        class: usize,
        builtin: &str,
        args: &[ExprNode<'_>],
    ) -> Result<Typed> {
        let (new, ty) = (classes::new(class), self.program.classes.exact(class));
        let object = (quote!(object), ty);
        let args: Vec<_> = args.iter().copied().map(Operand::Expr).collect();
        let arguments = self.elements(&args)?;
        let state = state(&object);
        let init = if self.classes.is_group(class) {
            let is_exception_group = self.classes.is_exception_group(class);
            let group = group_state(&object);
            quote!(#group.initialize(&#state, #is_exception_group, arguments)?;)
        } else {
            let kind = format_ident!("{builtin}");
            quote!(#state.initialize(rt::ExceptionKind::#kind, arguments);)
        };
        let code = quote!(({
            let arguments = #arguments;
            let object = #new;
            #init
            object
        }));
        Ok((code, ty))
    }

    // Run the `__init__` of the built-in class `builtin` on `object`.
    pub(super) fn initialize(
        &mut self,
        object: &Typed,
        builtin: &str,
        args: &[ExprNode<'_>],
    ) -> Result<Typed> {
        let state = state(object);
        let args: Vec<_> = args.iter().copied().map(Operand::Expr).collect();
        let arguments = self.elements(&args)?;
        let kind = format_ident!("{builtin}");
        let code = quote!({
            let arguments = #arguments;
            #state.initialize(rt::ExceptionKind::#kind, arguments);
        });
        Ok((code, RustType::None))
    }

    // Run the `__init__` of the built-in class `builtin` on the first argument
    // of `call`.
    pub(super) fn initialize_first(&mut self, call: CallNode<'_>, builtin: &str) -> Result<Typed> {
        let all_args: Vec<_> = call.args().collect();
        let [object, args @ ..] = all_args.as_slice() else {
            bail!(
                "{}: `__init__` without an object",
                self.location(call.start())
            );
        };
        let (value, class) = self.object(object.as_ast())?;
        let ty = RustType::Object(class);
        if self.stable(object.as_ast()) {
            return self.initialize(&(value, ty), builtin, args);
        }
        let (code, returns) = self.initialize(&(quote!(object), ty), builtin, args)?;
        Ok((quote!({ let object = #value; #code }), returns))
    }

    // Emit `Exception.__init__(object, ...)`, or return `None` for any other
    // call.
    pub(super) fn initialize_exception(&mut self, call: CallNode<'_>) -> Result<Option<Typed>> {
        let Some(attr) = call.func().as_attr() else {
            return Ok(None);
        };
        match resolve_exceptions::builtin_exception_kind(&self.resolve(), attr.value().as_ast()) {
            Some((kind_name, _)) if attr.attr() == Dunder::Init.as_str() => {
                self.initialize_first(call, kind_name).map(Some)
            }
            _ => Ok(None),
        }
    }

    // Report whether a new object of `class` keeps the arguments of the call
    // that makes it. `OSError` leaves them to an `__init__` that the program
    // defines.
    pub(super) fn keeps_arguments(&self, class: usize) -> bool {
        let builtins = self.classes.exceptions(class);
        !builtins.is_empty() && !builtins.contains(&"OSError")
    }

    // The code that gives a new object of `class` the `args` that its class
    // makes it with, from the positional arguments of a call.
    pub(super) fn created_with(
        &self,
        class: usize,
        given: &[TokenStream],
        unpacked: bool,
    ) -> TokenStream {
        if self.classes.is_group(class) {
            let is_exception_group = self.classes.is_exception_group(class);
            let given = if unpacked {
                quote!([&[#(#given),*], rest.positional()].concat())
            } else {
                quote!(vec![#(#given),*])
            };
            return quote! {
                object.group.initialize(&object.raisable, #is_exception_group, #given)?;
            };
        }
        if !self.keeps_arguments(class) {
            return TokenStream::new();
        }
        let given = if unpacked {
            quote!([&[#(#given),*], rest.positional()].concat())
        } else if given.is_empty() {
            return TokenStream::new();
        } else {
            quote!(vec![#(#given),*])
        };
        quote!(object.raisable.set_args(PyTuple::new(#given));)
    }

    // The exception that `attr` reads an attribute of, with the attribute,
    // when a built-in class defines the attribute.
    pub(super) fn exception_attribute(
        &mut self,
        attr: AttrNode<'_>,
    ) -> Result<Option<(Typed, Attribute)>> {
        let Some(attribute) = Attribute::named(attr.attr()) else {
            return Ok(None);
        };
        if matches!(self.class_of(attr.value().as_ast())?, Some((_, true))) {
            return Ok(None);
        }
        let defines = |class: &Class| {
            class.exception
                && matches!(
                    self.classes.lookup(class.index, attr.attr()),
                    Lookup::Exception(_)
                )
        };
        Ok(match self.ty(&attr.value()) {
            Ok(RustType::Exception) => Some((self.borrowed(attr.value().as_ast())?, attribute)),
            Ok(RustType::Object(class)) if defines(class) => {
                let (object, class) = self.object(attr.value().as_ast())?;
                Some(((object, RustType::Object(class)), attribute))
            }
            Ok(RustType::Union(union)) if union.members.iter().all(|&class| defines(class)) => {
                let (object, _) = self.object_receivers(attr.value().as_ast())?;
                Some((
                    expr::unbox(quote!(#object.clone()), RustType::Exception)?,
                    attribute,
                ))
            }
            _ => None,
        })
    }

    // Set an attribute that a built-in class defines.
    pub(super) fn write_exception(
        &mut self,
        attr: AttrNode<'_>,
        exception: &Typed,
        attribute: Attribute,
        value: Typed,
    ) -> Result<()> {
        let (setter, ty) = match attribute {
            Attribute::Args => (quote!(set_args), RustType::Tuple),
            Attribute::Cause => (quote!(set_cause), RustType::Exception.optional()),
            Attribute::Code | Attribute::Value => (quote!(set_kept), RustType::Value),
            // The gate rejects assignments to these.
            Attribute::Message | Attribute::Exceptions => {
                bail!(
                    "{}: assignment to a read-only attribute",
                    self.location(attr.start())
                )
            }
        };
        let state = state(exception);
        let value = self.converted(value, ty, attr.start())?;
        self.push(quote!(#state.#setter(#value);));
        Ok(())
    }

    // Test whether an `except` clause for `classes` catches `exception`.
    pub(super) fn catches(
        &mut self,
        exception: &Ident,
        classes: ExprNode<'_>,
    ) -> Result<TokenStream> {
        let matched = quote!(rt::Class::matched);
        let (guards, test) = self.exception_test(exception, classes, &matched)?;
        Ok(if guards.is_empty() {
            test
        } else {
            quote!(({ #guards #test }))
        })
    }

    // The statements that the test for `classes` needs, and the test itself,
    // which reads `exception`. `matched` checks classes that values hold.
    fn exception_test(
        &mut self,
        exception: &Ident,
        classes: ExprNode<'_>,
        matched: &TokenStream,
    ) -> Result<(TokenStream, TokenStream)> {
        let names = self.resolve().named_exceptions(classes);
        if !names
            .iter()
            .all(|&name| self.names_class_statically(&Operand::Expr(name)))
        {
            self.check_origin(classes)?;
            self.only_inspects([classes]);
            let classes = self.tagged(classes.as_ast())?;
            return Ok((
                quote!(let classes = #matched(&#classes)?;),
                quote!(classes.iter().any(|class| #exception.inherits(class))),
            ));
        }
        let mut guards = TokenStream::new();
        let mut tests = Vec::new();
        for name in names {
            if let Some((kind_name, needs_guard)) =
                resolve_exceptions::resolve_builtin_exception_alias(&self.resolve(), name.as_ast())
            {
                if needs_guard {
                    guards.extend(self.alias_guard(&Operand::Expr(name))?);
                }
                let kind = format_ident!("{kind_name}");
                tests.push(quote!(#exception.is(rt::ExceptionKind::#kind)));
                continue;
            }
            let Some((class, true)) = self.class_of(name.as_ast())? else {
                bail!("{}: not a class of exceptions", self.location(name.start()));
            };
            if let ClassGuard::Declared(guard) = self.class_guard(name.as_ast(), "reading")? {
                guards.extend(guard);
            }
            let class = classes::description(class);
            tests.push(quote!(#exception.inherits(&#class)));
        }
        let test = match tests.as_slice() {
            [] => quote!(false),
            tests => quote!((#(#tests)||*)),
        };
        Ok((guards, test))
    }

    // Emit `split`, `subgroup` or `derive` on the exception group `attr`
    // reads a method of. Python evaluates the receiver before the argument.
    pub(super) fn group_method(
        &mut self,
        attr: AttrNode<'_>,
        args: &[ExprNode<'_>],
        inferred: RustType,
    ) -> Result<Typed> {
        let (receiver, ty) = self.borrowed(attr.value().as_ast())?;
        let receiver = match ty {
            RustType::Exception => quote!(&#receiver),
            RustType::Object(_) => quote!(&rt::Exception::from(#receiver.clone())),
            _ => {
                let (converted, _) = expr::unbox(quote!(#receiver.clone()), RustType::Exception)?;
                quote!(&#converted)
            }
        };
        self.run_group_method(attr, &receiver, args, false, inferred)
    }

    // Emit `super().split`, `super().subgroup` or `super().derive` against the
    // built-in `BaseExceptionGroup` implementation.
    pub(super) fn super_group_method(
        &mut self,
        attr: AttrNode<'_>,
        object: &TokenStream,
        args: &[ExprNode<'_>],
        inferred: RustType,
    ) -> Result<Typed> {
        let receiver = quote!(&rt::Exception::from(#object));
        self.run_group_method(attr, &receiver, args, true, inferred)
    }

    fn run_group_method(
        &mut self,
        attr: AttrNode<'_>,
        receiver: &TokenStream,
        args: &[ExprNode<'_>],
        default_derive: bool,
        inferred: RustType,
    ) -> Result<Typed> {
        let [arg] = args else {
            bail!(
                "{}: `{}` with other than one argument",
                self.location(attr.start()),
                attr.attr()
            );
        };
        if attr.attr() == "derive" {
            let sequence = self.boxed(arg.as_ast())?;
            let method = if default_derive {
                quote!(derive_default)
            } else {
                quote!(derive)
            };
            let code = quote!({
                let group = #receiver;
                group.#method(#sequence)?
            });
            let result = (code, RustType::Exception);
            return if matches!(inferred, RustType::Object(_) | RustType::Union(_)) {
                let code = self.converted(result, inferred, attr.start())?;
                Ok((code, inferred))
            } else {
                Ok(result)
            };
        }
        let error = format_ident!("error");
        let (guards, test) = self.exception_test(&error, *arg, &quote!(rt::Class::matched))?;
        let (method, ty) = if attr.attr() == "split" {
            (quote!(split), RustType::Tuple)
        } else {
            (quote!(subgroup), RustType::Exception.optional())
        };
        let code = quote!({
            let group = #receiver;
            #guards
            group.#method(|#error| #test)?
        });
        Ok((code, ty))
    }

    pub(super) fn try_statement(
        &mut self,
        hir_body: &HirBody,
        clauses: TryNode<'_>,
        body_id: BlockId,
        handlers: &[HirExceptHandler],
        orelse_id: BlockId,
        final_id: BlockId,
    ) -> Result<()> {
        let try_hir = TryBlocks {
            hir_body,
            clauses,
            body_id,
            handlers,
            orelse_id,
            final_id,
        };
        if clauses.has_finalbody() {
            self.finished(&try_hir)?;
        } else {
            self.handled(&try_hir)?;
        }
        if self.resolve().clauses_diverge(clauses) || hir_body.block(final_id).diverges {
            self.push(quote!(unreachable!();));
        }
        Ok(())
    }

    // Emit the clauses before `finally`. `unwind::route` turns an exception
    // in the `try` clause into the value of its block.
    fn handled(&mut self, try_hir: &TryBlocks) -> Result<()> {
        let clauses = try_hir.clauses;
        let hir_body = try_hir.hir_body;
        let number = self.tries;
        self.tries += 1;
        let attempt = unwind::try_label(number);
        let done = unwind::label("done", number);
        let otherwise = unwind::label("else", number);
        let before = self.bound.clone();
        let mut poisoned = self.poisoned.clone();
        self.unwind_frames
            .push(unwind::ActiveFrame::Try(attempt.clone()));
        let body = self.block(hir_body, try_hir.body_id);
        self.unwind_frames.pop();
        let mut body = body?;
        // Any part of the `try` clause may have run before a handler does.
        let deleted = self.resolve().stmt_slice_deletions(clauses.body());
        let entry = before
            .iter()
            .filter(|name| !deleted.contains(name.as_str()))
            .cloned()
            .collect::<HashSet<_>>();
        poisoned.extend(self.poisoned.iter().cloned());
        let orelse = self.block(hir_body, try_hir.orelse_id)?;
        let completes = !hir_body.block(try_hir.body_id).diverges;
        let after =
            (completes && !hir_body.block(try_hir.orelse_id).diverges).then(|| self.bound.clone());

        let id = format_ident!("error{number}");
        let mut state = Handling {
            entry,
            poisoned,
            after,
            poisoned_after: self.poisoned.clone(),
            handled: false,
        };
        let handlers = if clauses.is_star() {
            self.star_clauses(try_hir, number, &mut state)?
        } else {
            self.clauses(try_hir, &id, &mut state)?
        };
        self.bound = state.after.unwrap_or(before);
        self.poisoned = state.poisoned_after;

        let next = if orelse.is_empty() { &done } else { &otherwise };
        if completes {
            body.extend(quote!(break #next;));
        }
        let caught = quote! {
            let #id: rt::Exception = #attempt: { #body };
            #handlers
        };
        self.push(if orelse.is_empty() {
            quote!(#done: { #caught })
        } else {
            let skip = state.handled.then(|| quote!(break #done;));
            quote!(#done: { #otherwise: { #caught #skip } #orelse })
        });
        Ok(())
    }

    // Emit `except` clauses, of which the first that matches runs.
    fn clauses(
        &mut self,
        try_hir: &TryBlocks,
        id: &Ident,
        state: &mut Handling,
    ) -> Result<TokenStream> {
        let mut handlers = TokenStream::new();
        for handler in try_hir.handlers {
            let body = self.clause(try_hir.hir_body, handler, id, state)?;
            let Some(caught) =
                ExceptHandlerNode::from_ast(self.arena.except_handler(handler.raw)).type_()
            else {
                handlers.extend(quote!({ #body }));
                return Ok(handlers);
            };
            let test = self.catches(id, caught)?;
            handlers.extend(quote!(if #test { #body } else));
        }
        let reraise = self.raise_expr(&quote!(#id));
        handlers.extend(quote!({ #reraise; }));
        Ok(handlers)
    }

    // Emit `except*` clauses, which run one after another. Each takes the part
    // of the exception that it matches, and what they leave or raise is raised
    // after the last one.
    fn star_clauses(
        &mut self,
        try_hir: &TryBlocks,
        number: usize,
        state: &mut Handling,
    ) -> Result<TokenStream> {
        let exception = format_ident!("error{number}");
        let left = format_ident!("left{number}");
        let unbound = state.entry.clone();
        let mut handlers = quote!(let mut #left = rt::Unhandled::new(#exception););
        for hir_handler in try_hir.handlers {
            let handler = ExceptHandlerNode::from_ast(self.arena.except_handler(hir_handler.raw));
            let number = self.tries;
            self.tries += 1;
            let attempt = unwind::try_label(number);
            let next = unwind::label("next", number);
            let id = format_ident!("error{number}");
            self.unwind_frames
                .push(unwind::ActiveFrame::Try(attempt.clone()));
            let body = self.clause(try_hir.hir_body, hir_handler, &id, state);
            self.unwind_frames.pop();
            let body = body?;
            let ends = !try_hir.hir_body.block(hir_handler.body).diverges;
            // An earlier clause can run before a later one does.
            for name in self.resolve().stmt_slice_deletions(handler.body()) {
                state.entry.remove(name);
            }
            if let Some(name) = handler.name() {
                state.entry.remove(name);
            }
            state.poisoned.extend(state.poisoned_after.iter().cloned());

            let caught = handler
                .type_()
                .context("internal error: an `except*` clause without a class")?;
            let error = format_ident!("error");
            let (guards, test) =
                self.exception_test(&error, caught, &quote!(rt::Class::matched_in_group))?;
            let leave = ends.then(|| quote!(break #next;));
            handlers.extend(quote!({
                #guards
                if let Some(#id) = #left.matched(|#error| #test)? {
                    #next: {
                        let raised: rt::Exception = #attempt: { #body #leave };
                        #left.raised(raised);
                    }
                }
            }));
        }
        handlers.extend(quote!(#left.finish()?;));
        if state.handled {
            // Rust cannot tell that a clause ran where `finish` returns.
            for name in state.after.iter().flatten() {
                if !unbound.contains(name) {
                    self.retry |= self.cells.insert(name.clone());
                }
            }
        } else {
            handlers.extend(quote!(unreachable!();));
        }
        Ok(handlers)
    }

    // Emit the body of a clause and add how it ends to `state`.
    fn clause(
        &mut self,
        hir_body: &HirBody,
        hir_handler: &HirExceptHandler,
        id: &Ident,
        state: &mut Handling,
    ) -> Result<TokenStream> {
        let handler = ExceptHandlerNode::from_ast(self.arena.except_handler(hir_handler.raw));
        self.bound.clone_from(&state.entry);
        self.poisoned.clone_from(&state.poisoned);
        let runs = self.resolve().stmt_slice_runs(handler.body());
        let body = if runs {
            self.handler(hir_body, hir_handler, id)?
        } else {
            quote!(unreachable!();)
        };
        state.poisoned_after.extend(self.poisoned.drain());
        if runs && !hir_body.block(hir_handler.body).diverges {
            state.handled = true;
            state
                .after
                .get_or_insert_with(|| self.bound.clone())
                .retain(|name| self.bound.contains(name));
        }
        Ok(body)
    }

    fn handler(
        &mut self,
        hir_body: &HirBody,
        hir_handler: &HirExceptHandler,
        exception: &Ident,
    ) -> Result<TokenStream> {
        let handler = ExceptHandlerNode::from_ast(self.arena.except_handler(hir_handler.raw));
        self.capture(|scope| {
            if let Some((name, range)) = handler.name_ident() {
                scope.push(quote!(let #exception = #exception.shared();));
                let caught = (quote!(#exception.clone()), RustType::Exception);
                let ty = scope.ty(&handler)?;
                let (value, ty) = expr::cast(caught, ty)?;
                scope.bind_caught(name, range, value, ty)?;
            }
            scope.caught.push((exception.clone(), false));
            let body = scope.block(hir_body, hir_handler.body);
            let (_, raised) = scope.caught.pop().expect("the clause caught an exception");
            // Each `raise` raises the same object.
            if raised && handler.name().is_none() {
                scope.push(quote!(let #exception = #exception.shared();));
            }
            scope.push(body?);
            if let Some(name) = handler.name() {
                scope.bound.remove(name);
            }
            Ok(())
        })
    }

    // The arms of a match on an `rt::Exit` that carry on the returns, breaks and
    // continues of `blocks`.
    fn resumed_exits(&self, hir_body: &HirBody, blocks: &[BlockId]) -> TokenStream {
        let unwind = hir_body.unwind();
        let returned = self.returns.map(|_| {
            let action = self.return_expr(&quote!(value));
            quote!(rt::Exit::Return(value) => #action,)
        });
        let broken = (self.loop_depth > 0 && blocks.iter().any(|&id| unwind.block(id).breaks))
            .then(|| {
                let action = self.break_expr();
                quote!(rt::Exit::Break => #action,)
            });
        let continued = (self.loop_depth > 0
            && blocks.iter().any(|&id| unwind.block(id).continues))
        .then(|| {
            let action = self.continue_expr();
            quote!(rt::Exit::Continue => #action,)
        });
        let other = (returned.is_none() || broken.is_none() || continued.is_none())
            .then(|| quote!(_ => unreachable!(),));
        quote!(#returned #broken #continued #other)
    }

    // Emit `statement` from `items`, its last ones. Each item holds the items
    // after it and the body. `__exit__` is emitted twice, like a `finally`
    // clause, so that Rust sees the names that the body binds as assigned where
    // its end is reached.
    pub(super) fn with_statement(
        &mut self,
        hir_body: &HirBody,
        statement: WithNode<'_>,
        body_id: BlockId,
    ) -> Result<()> {
        let items = statement.items();
        self.with_items(hir_body, statement, &items, body_id)
    }

    pub(super) fn with_items(
        &mut self,
        hir_body: &HirBody,
        statement: WithNode<'_>,
        items: &[WithItemNode<'_>],
        body_id: BlockId,
    ) -> Result<()> {
        if let Some((&item, rest)) = items.split_first() {
            return self.with_item(hir_body, statement, item, rest, body_id);
        }
        let block = self.block(hir_body, body_id)?;
        self.push(block);
        Ok(())
    }

    // Emit what a manager covers: its target, which binds the value at
    // `entered`, the items after it and the body.
    fn with_region(
        &mut self,
        hir_body: &HirBody,
        statement: WithNode<'_>,
        target: Option<ExprNode<'_>>,
        entered: &Ident,
        rest: &[WithItemNode<'_>],
        body_id: BlockId,
    ) -> Result<TokenStream> {
        self.capture(|scope| {
            if let Some(target) = target {
                let bound = scope.capture(|scope| scope.bind_item(&Operand::Expr(target)))?;
                scope.push(quote!({ let item = #entered; #bound }));
            }
            scope.with_items(hir_body, statement, rest, body_id)
        })
    }

    fn with_item(
        &mut self,
        hir_body: &HirBody,
        statement: WithNode<'_>,
        item: WithItemNode<'_>,
        rest: &[WithItemNode<'_>],
        body_id: BlockId,
    ) -> Result<()> {
        let (enter, exit_method) = Dunder::managers(statement.is_async());
        let number = self.tries;
        self.tries += 1;
        let context_expr = item.context_expr();
        let range = context_expr.range();
        let (manager, manager_ty) = self.expr(context_expr.as_ast())?;
        let Some(_) = manager_ty.receivers() else {
            // The gate rejects this manager, unless the emitter is the first to
            // see it.
            if self.shared.rejected() {
                self.push(quote!(unreachable!();));
                return Ok(());
            }
            return Err(Unsupported::operation(
                &context_expr,
                "a `with` statement over a value that is not an object of the program's classes",
            ));
        };
        let manager_code = stmt::ungroup(manager);
        let manager_id = format_ident!("manager{number}");
        let entered_id = format_ident!("entered{number}");
        let object = (quote!(#manager_id), manager_ty);
        let suppresses = self
            .resolve()
            .manager_suppresses(context_expr, statement.is_async());
        let entered = self.object_enter(range, enter, object.clone())?;
        let entered_code = stmt::ungroup(entered.0);
        // Without a target, the statement drops the result before the body.
        let entered_code = if item.optional_vars().is_some() {
            quote!(let #entered_id = #entered_code;)
        } else {
            quote!(drop(#entered_code);)
        };
        let (leave, next, done) = (
            unwind::finally_label(number),
            unwind::label("next", number),
            unwind::label("done", number),
        );
        let before = self.bound.clone();
        let outside = self.exits.enter_finally(&before);
        let target = item.optional_vars();
        self.unwind_frames
            .push(unwind::ActiveFrame::Finally(leave.clone()));
        let region = self.with_region(hir_body, statement, target, &entered_id, rest, body_id);
        self.unwind_frames.pop();
        let mut region = region?;
        let inside = self.exits.leave_finally(outside);
        let completes = !self.resolve().with_diverges_within(statement, rest);
        let after = mem::replace(&mut self.bound, before);
        for name in self.resolve().stmt_slice_deletions(statement.body()) {
            self.bound.remove(name);
        }
        self.exits.join(inside, &self.bound);
        if suppresses {
            self.poisoned.extend(after.difference(&self.bound).cloned());
        } else {
            self.bound = after;
        }

        let exit = format_ident!("exit{number}");
        let returns = self.returns.unwrap_or(RustType::None);
        let optional = RustType::Exception.optional();
        let arguments = vec![(quote!(error.clone()), optional); 3];
        let exited = stmt::ungroup(self.object_exit(range, exit_method, object, &arguments)?.0);
        let normal = completes.then(|| quote!(let error: #optional = None; let _ = #exited;));
        if completes {
            region.extend(quote!(break #next;));
        }
        let reraise = self.raise_expr(&quote!(error));
        let (raised, finished) = if suppresses {
            (
                quote!(rt::Exit::Raise(error) => if !suppressed { #reraise },),
                Some(quote!(break #done;)),
            )
        } else {
            (quote!(rt::Exit::Raise(error) => #reraise,), None)
        };
        let arms = self.resumed_exits(hir_body, &[body_id]);
        let exits = quote! {
            #next: {
                let #exit: rt::Exit<#returns> = #leave: { #region };
                let error: #optional = match &#exit {
                    rt::Exit::Raise(error) => Some(error.clone()),
                    _ => None,
                };
                let suppressed = #exited;
                match #exit { #raised #arms }
                #finished
            }
            #normal
        };
        let exits = if suppresses {
            quote!(#done: { #exits })
        } else {
            exits
        };
        self.push(quote! {
            {
                let #manager_id = #manager_code;
                #entered_code
                #exits
            }
        });
        Ok(())
    }

    // Emit a `finally` clause twice: for control that leaves the other
    // clauses early, which `unwind::route` turns into the value of their
    // block, and for control that reaches their end.
    fn finished(&mut self, try_hir: &TryBlocks) -> Result<()> {
        let clauses = try_hir.clauses;
        let hir_body = try_hir.hir_body;
        let number = self.tries;
        self.tries += 1;
        let leave = unwind::finally_label(number);
        let next = unwind::label("next", number);
        let before = self.bound.clone();
        let outside = self.exits.enter_finally(&before);
        self.unwind_frames
            .push(unwind::ActiveFrame::Finally(leave.clone()));
        let region = self.capture(|scope| {
            if clauses.has_handlers() {
                scope.handled(try_hir)
            } else {
                let body = scope.block(hir_body, try_hir.body_id)?;
                scope.push(body);
                Ok(())
            }
        });
        self.unwind_frames.pop();
        let mut region = region?;
        let inside = self.exits.leave_finally(outside);
        let completes = !self.resolve().clauses_diverge(clauses);
        let after = mem::replace(&mut self.bound, before);
        let poisoned = self.poisoned.clone();
        for name in self.resolve().try_pre_finally_deletions(clauses) {
            self.bound.remove(name);
        }
        for name in clauses.handler_names() {
            self.bound.remove(name);
        }
        let early = self.block(hir_body, try_hir.final_id)?;
        self.exits.join(inside, &self.bound);

        let exit = format_ident!("exit{number}");
        let returns = self.returns.unwrap_or(RustType::None);
        let mut pre_finally_blocks = vec![try_hir.body_id, try_hir.orelse_id];
        pre_finally_blocks.extend(try_hir.handlers.iter().map(|handler| handler.body));
        let arms = self.resumed_exits(hir_body, &pre_finally_blocks);
        if completes {
            region.extend(quote!(break #next;));
        }
        let reraise = self.raise_expr(&quote!(error));
        let resume = (!hir_body.block(try_hir.final_id).diverges).then(|| {
            quote! {
                match #exit {
                    rt::Exit::Raise(error) => #reraise,
                    #arms
                }
            }
        });
        self.push(quote! {
            #next: {
                let #exit: rt::Exit<#returns> = #leave: { #region };
                #early
                #resume
            }
        });
        if completes {
            // The first copy reported what this one rejects.
            let (rejected, silenced) = (self.rejected.len(), self.silenced.len());
            (self.bound, self.poisoned) = (after, poisoned);
            let normal = self.block(hir_body, try_hir.final_id)?;
            self.push(normal);
            self.rejected.truncate(rejected);
            self.silenced.truncate(silenced);
        }
        Ok(())
    }
}

struct TryBlocks<'a> {
    hir_body: &'a HirBody,
    clauses: TryNode<'a>,
    body_id: BlockId,
    handlers: &'a [HirExceptHandler],
    orelse_id: BlockId,
    final_id: BlockId,
}

// What an exception holds besides the attributes of its class.
fn state((exception, ty): &Typed) -> TokenStream {
    match ty {
        RustType::Object(class) if class.extended => quote!(#exception.raisable()),
        RustType::Object(_) => quote!(#exception.raisable),
        _ => quote!(#exception.raisable()?),
    }
}

fn group_state((exception, ty): &Typed) -> TokenStream {
    match ty {
        RustType::Object(class) if class.extended => quote!(#exception.group()),
        RustType::Object(_) => quote!(#exception.group),
        _ => unreachable!("group_state called on non-object"),
    }
}

// Read the attribute `name` of `exception`, which a built-in class defines.
pub(super) fn inherited(exception: &Typed, name: &str) -> Result<Typed> {
    let attribute = Attribute::named(name).context("not an attribute of an exception")?;
    Ok(read(exception, attribute))
}

// Read an attribute that a built-in class defines, of `exception`.
pub(super) fn read(exception: &Typed, attribute: Attribute) -> Typed {
    let state = state(exception);
    let (code, ty) = exception;
    match attribute {
        Attribute::Args => (quote!(#state.args()), RustType::Tuple),
        Attribute::Cause => (quote!(#state.cause()), RustType::Exception.optional()),
        Attribute::Code | Attribute::Value => (quote!(#state.kept()), RustType::Value),
        Attribute::Message if matches!(ty, RustType::Object(_)) => {
            let group = group_state(exception);
            (quote!(#group.message()), RustType::String)
        }
        Attribute::Exceptions if matches!(ty, RustType::Object(_)) => {
            let group = group_state(exception);
            (quote!(#group.children()), RustType::Tuple)
        }
        Attribute::Message => (quote!(#code.group_message()?), RustType::String),
        Attribute::Exceptions => (quote!(#code.exceptions()?), RustType::Tuple),
    }
}
