use std::iter;

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprCall, ExprName, StmtClassDef, StmtFunctionDef};
use ruff_text_size::Ranged;

use super::attributes;
use super::expr::{self, Typed};
use super::operands::{self, CallSite, Operand};
use super::operators;
use super::sequence::Sequence;
use super::{
    Emitter, Signature, Unsupported, bytes, imports, iterables, projection::Consumption,
    scope::Access, strings,
};
use crate::analysis::{self, dunder::Dunder, exceptions, operators as analysis_operators};
use crate::hir::{
    ops::HirOperator,
    resolve::{builtins, types as resolve_types},
};
use crate::program::Binding;
use crate::rust_type::RustType::{self, Bool, Complex, Dict, List, Tuple};

impl Emitter<'_, '_> {
    pub(super) fn call(
        &mut self,
        call: &ExprCall,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        self.unawaited(|scope| scope.emit_call(call, inferred, consumption))
    }

    pub(super) fn emit_call(
        &mut self,
        call: &ExprCall,
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let args = call.arguments.args.as_ref();
        if analysis::object_setattr(&self.model, &call.func) {
            return self.object_setattr(call);
        }
        if self.held_class(&Operand::Expr(&call.func)) {
            return self.call_held_class(CallSite(call), &Operand::Expr(&call.func), inferred);
        }
        if let Some(called) = self.class_call(call, inferred)? {
            let inferred = self.result_type(inferred);
            return self.widened(specialized(called, inferred)?, inferred, call.start());
        }
        if let Some(function) = self.program.library_function(self.module, &call.func) {
            let pos = operands::positional_args(&call.arguments.args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            let passing = if super::unpacking::unpacks(crate::hir::nodes::CallNode::from_ast(call))
            {
                Some(self.passing(crate::hir::nodes::CallNode::from_ast(call))?)
            } else {
                None
            };
            let kinds = resolve_types::fold_kinds(&self.resolve(), call);
            let python = self.python_type(call);
            return self.library_function_call(
                call,
                &Operand::Expr(&call.func),
                pos,
                kw,
                passing,
                kinds,
                &python,
                function,
                inferred,
            );
        }
        let variable = match call.func.as_ref() {
            Expr::Name(name) => !analysis::builtin(&self.model, &call.func, &name.id),
            Expr::Attribute(attr) => {
                self.program.module_of(self.module, &attr.value).is_some()
                    || analysis::is_super(&self.model, &attr.value)
                    || self.class_of(&attr.value)?.is_some()
            }
            _ => true,
        };
        if variable {
            if let Some(called) =
                self.call_function_local(crate::hir::nodes::CallNode::from_ast(call))?
            {
                return specialized(called, inferred);
            }
            if let Some(called) =
                self.call_stored(crate::hir::nodes::CallNode::from_ast(call), inferred)?
            {
                return Ok(called);
            }
        }
        if let Expr::Attribute(attr) = call.func.as_ref() {
            return self.emit_attribute_call(call, attr, args, inferred, consumption);
        }
        let Expr::Name(name) = call.func.as_ref() else {
            bail!("{}: expected direct call", self.location(call.start()))
        };
        if analysis::builtin(&self.model, &call.func, name.id.as_str()) {
            return self.builtin_call(call, name, inferred);
        }
        let Some((sig, guard)) = self.named_function(call, name, "calling")? else {
            return Ok((quote!(unreachable!()), inferred));
        };
        let called = self.invoke(crate::hir::nodes::CallNode::from_ast(call), sig, &name.id)?;
        let called = specialized(called, self.result_type(inferred))?;
        Ok(imports::guarded(guard, called))
    }

    fn emit_attribute_call(
        &mut self,
        call: &ExprCall,
        attr: &ExprAttribute,
        args: &[Expr],
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        if matches!(self.ty(attr.value.as_ref()), Ok(RustType::Future)) {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.future_method(
                call,
                attr,
                &Operand::Expr(&attr.value),
                &attr.attr,
                &pos,
                &kw,
                inferred,
            );
        }
        if let Some((sig, guard)) = self.module_attribute_function(call, attr, "calling")? {
            let called =
                self.invoke(crate::hir::nodes::CallNode::from_ast(call), sig, &attr.attr)?;
            let called = specialized(called, self.result_type(inferred))?;
            return Ok(imports::guarded(guard, called));
        }
        if builtins::dict_class_method(&self.model, &call.func) {
            self.check_no_keywords(call)?;
            let args = operands::positional_args(args);
            return self.dict_from_keys(call, &args);
        }
        if attr.attr.as_str() == "sort" && self.ty(attr.value.as_ref())? == List {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.sort(CallSite(call), &Operand::Expr(&attr.value), &pos, &kw);
        }
        if builtins::bytes_class_method(&self.model, &call.func) {
            let args = operands::positional_args(args);
            return self.bytes_class_method(attr, &attr.attr, &args);
        }
        if builtins::str_class_method(&self.model, &call.func) {
            self.check_no_keywords(call)?;
            let args = operands::positional_args(args);
            return self.str_maketrans(call, &args);
        }
        if bytes::method(self.ty(attr.value.as_ref())?, &attr.attr) {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.bytes_method(attr, &Operand::Expr(&attr.value), &attr.attr, pos, kw);
        }
        if strings::method(self.ty(attr.value.as_ref())?, &attr.attr) {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.str_method(call, attr, &Operand::Expr(&attr.value), &attr.attr, pos, kw);
        }
        if attr.attr.as_str() == "update" && self.ty(attr.value.as_ref())? == Dict {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.dict_update(call, &Operand::Expr(&attr.value), &pos, &kw);
        }
        self.check_no_keywords(call)?;
        self.method(attr, args, inferred, consumption)
    }

    // Call the builtin that `name` names.
    fn builtin_call(
        &mut self,
        call: &ExprCall,
        name: &ExprName,
        inferred: RustType,
    ) -> Result<Typed> {
        let args = call.arguments.args.as_ref();
        let node_args: Vec<_> = args
            .iter()
            .map(crate::hir::nodes::ExprNode::from_ast)
            .collect();
        if let Some(made) = self.builtin_exception(
            crate::hir::nodes::ExprNode::from_ast(&call.func),
            &node_args,
        )? {
            return Ok((quote!(#made.shared()), RustType::Exception));
        }
        if matches!(name.id.as_str(), "min" | "max") {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.extreme(CallSite(call), &pos, &kw, name.id.as_str(), inferred);
        }
        if name.id.as_str() == "aiter"
            && let [iterable] = args
        {
            return self.aiter(&Operand::Expr(iterable), inferred);
        }
        if name.id.as_str() == "sorted" {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.sorted(CallSite(call), &pos, &kw);
        }
        if name.id.as_str() == "print" {
            let print = self.print(call)?;
            return Ok((quote!({ #print }), RustType::None));
        }
        if name.id.as_str() == "bytes" {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.bytes_constructor(call, pos, kw);
        }
        if name.id.as_str() == "pow" && !call.arguments.keywords.is_empty() {
            return self.pow_keyword_call(call, inferred);
        }
        if name.id.as_str() == "round" && !call.arguments.keywords.is_empty() {
            return self.round_keyword_call(call, inferred);
        }
        if name.id.as_str() == "sum" {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            let kinds = resolve_types::fold_kinds(&self.resolve(), call);
            let python = self.python_type(call);
            return self.fold(call, &pos, &kw, kinds, &python, &iterables::SUM);
        }
        if name.id.as_str() == "dict" {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.dict_constructor(call, &pos, &kw);
        }
        if matches!(
            name.id.as_str(),
            "enumerate" | "zip" | "map" | "filter" | "reversed"
        ) {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.lazy_builtin(call, &pos, &kw, name.id.as_str());
        }
        if name.id.as_str() == "iter" && args.len() == 2 {
            let pos = operands::positional_args(args);
            let kw = operands::keyword_args(&call.arguments.keywords);
            return self.lazy_builtin(call, &pos, &kw, "iter");
        }
        self.check_no_keywords(call)?;
        let args = args.iter().map(Operand::Expr).collect::<Vec<_>>();
        self.builtin(call, name.id.as_str(), &args, inferred)
    }

    // Find the first-party function that `attr` reads from a module, with
    // the checks that the module has run, or `None` when `attr` reads no
    // module. `verb` names what the code does with the function in a
    // rejection.
    pub(super) fn module_attribute_function(
        &mut self,
        node: &impl Ranged,
        attr: &ExprAttribute,
        verb: &str,
    ) -> Result<Option<(Signature, Option<TokenStream>)>> {
        let Some(module) = self.program.module_of(self.module, &attr.value) else {
            return Ok(None);
        };
        let binding = self.program.binding(module, &attr.attr);
        let found = match binding {
            Binding::Function(source, StmtFunctionDef { name, .. })
            | Binding::Class(source, StmtClassDef { name, .. }) => {
                self.shared.signatures[source].get(name.as_str()).cloned()
            }
            _ => None,
        };
        let Some(sig) = found else {
            let construct = match binding {
                Binding::Function(..) | Binding::Class(..) => {
                    bail!("{}: undeclared function", self.location(node.start()))
                }
                Binding::Block(owner) => format!(
                    "{verb} `{}`, which `{}` binds in a block",
                    attr.attr, self.program.modules[owner].name
                ),
                _ => format!("{verb} `{}`, which is not a function", attr.attr),
            };
            return Err(Unsupported::operation(node, construct));
        };
        let mut guard = self.guard_module(crate::hir::nodes::ExprNode::from_ast(&attr.value))?;
        if self.program.modules[module].cyclic
            || (sig.block && sig.module == module)
            || self.program.modules[module]
                .lazy_names
                .contains(attr.attr.as_str())
        {
            let (check, _) = self.read_global(
                module,
                attr.attr.as_str(),
                RustType::None,
                Access::Attribute,
            )?;
            guard = Some(quote! { #guard #check; });
        }
        Ok(Some((sig, guard)))
    }

    // Find the first-party function that `name` reads at `node`, with any
    // check that its def has run, or `None` in a program that is already
    // rejected.
    pub(super) fn named_function(
        &mut self,
        node: &impl Ranged,
        name: &ExprName,
        verb: &str,
    ) -> Result<Option<(Signature, Option<TokenStream>)>> {
        // A rejected statement bound this name, so the program is already
        // rejected. Go on with ty's type, as reads of such names do.
        if self.poisoned.contains(name.id.as_str()) {
            return Ok(None);
        }
        let nested = self
            .nested
            .get(name.id.as_str())
            .filter(|_| analysis::names_function(&self.model, name));
        let (sig, guard) = if let Some(key) = nested {
            // A nested function that did not declare is in a rejected
            // program.
            let Some(sig) = self.functions.get(key).cloned() else {
                return Ok(None);
            };
            if self.defined.contains(name.id.as_str()) && !self.bound.contains(name.id.as_str()) {
                return Err(unrun(name, verb));
            }
            (sig, None)
        } else if let Some(found) =
            self.imported_function(node, crate::hir::nodes::NameNode::from_ast(name), verb)?
        {
            found
        } else {
            self.module_function(node, name, verb)?
        };
        if self.locals.contains_key(name.id.as_str())
            || self.comprehension_variable(name.id.as_str()).is_some()
        {
            return Err(Unsupported::operation(
                node,
                format!("{verb} `{}` where a local variable shadows it", name.id),
            ));
        }
        Ok(Some((sig, guard)))
    }

    // Find a function this module defines at the top level, with the check
    // that its def has run.
    fn module_function(
        &mut self,
        call: &impl Ranged,
        name: &ExprName,
        verb: &str,
    ) -> Result<(Signature, Option<TokenStream>)> {
        let Some(sig) = self.functions.get(name.id.as_str()).cloned() else {
            if analysis::module_level(&self.model, name)
                && let Binding::Function(..) | Binding::Class(..) =
                    self.program.binding(self.module, &name.id)
            {
                bail!("{}: undeclared function", self.location(call.start()));
            }
            return Err(Unsupported::operation(
                call,
                format!("{verb} `{}`, which this module does not define", name.id),
            ));
        };
        // Python binds the name to a signature until the implementation runs.
        let signature = self.returns.is_none()
            && !self.bound.contains(name.id.as_str())
            && self.program.reads_overload(self.module, name);
        if self.unbound(name) || signature {
            return Err(unrun(name, verb));
        }
        // A callback during initialization can precede a later def.
        let guard = if sig.block && self.returns.is_none() {
            if !self.bound.contains(name.id.as_str()) {
                return Err(unrun(name, verb));
            }
            None
        } else if sig.block || self.program.modules[self.module].cyclic {
            self.guard(crate::hir::nodes::NameNode::from_ast(name))?
        } else {
            if self.returns.is_some() && analysis::module_level(&self.model, name) {
                self.check_builtin_fallback(name)?;
                // A caller cannot run before its own def. A forward
                // call is safe too if nothing between the two defs can
                // invoke the caller, even indirectly.
                // Code in a class runs only once its statement has.
                if name.start() < sig.last_effect && !self.enclosed(name) {
                    return Err(unrun(name, verb));
                }
            }
            None
        };
        Ok((sig, guard))
    }

    // The strict gate reports keyword arguments to callees other than the
    // program's own functions, `print` statements and the builtins that
    // accept them.
    pub(super) fn check_no_keywords(&self, call: &ExprCall) -> Result<()> {
        if call.arguments.keywords.is_empty() {
            Ok(())
        } else {
            bail!("{}: keyword arguments", self.location(call.start()))
        }
    }

    pub(super) fn method(
        &mut self,
        attr: &ExprAttribute,
        args: &[Expr],
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let receiver = self.ty(attr.value.as_ref())?;
        if attr.attr.as_str() == "__aiter__" && args.is_empty() && receiver.receivers().is_none() {
            return self.aiter(&Operand::Expr(&attr.value), inferred);
        }
        if receiver.is_set() {
            let receiver = self.borrowed(&attr.value)?;
            let python = self.python_type(&attr.value);
            let args = args.iter().map(Operand::Expr).collect::<Vec<_>>();
            return self.set_method_of(attr, receiver, &python, &attr.attr, &args, inferred);
        }
        if receiver == RustType::Exception && exceptions::is_group_method(&attr.attr) {
            let node_args: Vec<_> = args
                .iter()
                .map(crate::hir::nodes::ExprNode::from_ast)
                .collect();
            return self.group_method(
                crate::hir::nodes::AttrNode::from_ast(attr),
                &node_args,
                inferred,
            );
        }
        let kind = match receiver {
            RustType::Generator => Some("generator"),
            RustType::Coroutine => Some("coroutine"),
            _ => None,
        };
        if let Some(kind) = kind {
            let pos = operands::positional_args(args);
            return self.generator_method(
                attr,
                &Operand::Expr(&attr.value),
                &attr.attr,
                &pos,
                inferred,
                kind,
            );
        }
        let receiver = if receiver.is_numeric() {
            Operand::Expr(&attr.value)
        } else {
            // Methods borrow the receiver, so a local is used without cloning.
            let value = self.borrowed(&attr.value)?;
            Operand::Read(value, &attr.value)
        };
        let args = args.iter().map(Operand::Expr).collect::<Vec<_>>();
        let python = self.python_type(&attr.value);
        self.method_of(
            attr,
            &receiver,
            &python,
            &attr.attr,
            &args,
            inferred,
            consumption,
        )
    }

    // Emit method `name` of a receiver whose Python type is `python`.
    #[expect(
        clippy::too_many_arguments,
        reason = "a method call and a method value each pass every part"
    )]
    pub(super) fn method_of(
        &mut self,
        node: &impl Ranged,
        receiver: &Operand,
        python: &str,
        name: &str,
        args: &[Operand],
        inferred: RustType,
        consumption: Consumption,
    ) -> Result<Typed> {
        let ty = self.operand_type(receiver)?;
        if ty.is_numeric() && name == "conjugate" && args.is_empty() {
            let value = self.numeric_operand(receiver)?;
            return Ok((quote!(#value.conjugate()), RustType::Number));
        }
        let (value, _) = self.borrowed_operand(receiver)?;
        if let Some(called) = self.container_method(&value, ty, name, args)? {
            return Ok(called);
        }
        let (code, available) = match (ty, name, args) {
            (List, "append", [item]) => {
                let item = self.boxed_operand(item)?;
                return Ok((quote!(#value.append(#item)), RustType::None));
            }
            (List, "pop", []) => (
                quote!(#value.pop(None)?),
                self.item_operand_type(receiver, List)?,
            ),
            (List, "pop", [index]) => {
                let index = self.index_operand(index)?;
                (
                    quote!(#value.pop(Some(#index))?),
                    self.item_operand_type(receiver, List)?,
                )
            }
            (List, "remove", [item]) => {
                let item = self.boxed_operand(item)?;
                return Ok((quote!(#value.remove(&#item)?), RustType::None));
            }
            (List | Tuple | RustType::Range, "count", [item]) => {
                let item = self.boxed_operand(item)?;
                return Ok((quote!(#value.count(&#item)?), RustType::Int));
            }
            (List | Tuple, "index", [item, bounds @ ..]) if bounds.len() <= 2 => {
                let item = self.boxed_operand(item)?;
                if let [Operand::Expr(start), Operand::Expr(stop)] = bounds
                    && self.converts_index(self.ty(*start)?)
                {
                    // Both bounds are evaluated before `__index__` runs.
                    let bounds = [Some(Operand::Expr(start)), Some(Operand::Expr(stop))];
                    let (operands, bounds) = self.integer_operands(&bounds, false, &[0, 1])?;
                    let mut sequence = Sequence::default();
                    let list = sequence.bind("receiver", quote!(&#value));
                    let item = sequence.bind("item", item);
                    sequence.append(operands);
                    let index = quote!(#list.index(&#item, #(Some(&#bounds)),*)?);
                    return Ok((sequence.block(index), RustType::Int));
                }
                let mut bounds = bounds.iter();
                let mut bound = || match bounds.next() {
                    Some(bound) => self.index_operand(bound).map(|bound| quote!(Some(#bound))),
                    None => Ok(quote!(None)),
                };
                let (start, stop) = (bound()?, bound()?);
                let index = quote!(#value.index(&#item, #start, #stop)?);
                return Ok((index, RustType::Int));
            }
            (RustType::Range, "index", [item]) => {
                let item = self.boxed_operand(item)?;
                return Ok((quote!(#value.index(&#item)?), RustType::Int));
            }
            (Dict, "get", [key]) => {
                let key = self.boxed_operand(key)?;
                (
                    quote!(#value.get_or(#key, Value::None)?),
                    self.item_operand_type(receiver, Dict)?.optional(),
                )
            }
            (Dict, "get", [key, default]) => {
                let key = self.boxed_operand(key)?;
                let default = self.value_operand(default)?;
                let available = self.item_operand_type(receiver, Dict)?.join(default.1);
                let default = expr::boxed(default);
                (quote!(#value.get_or(#key, #default)?), available)
            }
            (Dict, "keys" | "values" | "items", []) => {
                return Ok((dict_view_expr(&value, name), RustType::DictView));
            }
            (RustType::DictView, "isdisjoint", [other]) => {
                let other = self.source_operand(other)?;
                return Ok((quote!(#value.isdisjoint(#other)?), Bool));
            }
            (RustType::Slice, "indices", [length]) => {
                let length = self.index_operand(length)?;
                return Ok((quote!(#value.indices(#length)?), Tuple));
            }
            _ => match self.dict_item_method(receiver, &value, ty, name, args, inferred)? {
                Some(found) => found,
                None => {
                    return Err(Unsupported::operation(
                        node,
                        format!("method `{name}` of `{python}`"),
                    ));
                }
            },
        };
        consumption.project(node, code, inferred, available)
    }

    // Report whether an operand is an object, which a conversion builtin calls
    // a method of.
    fn object_operand(&self, arg: &Operand) -> bool {
        self.operand_type(arg)
            .is_ok_and(|ty| ty.receivers().is_some())
    }

    // Emit `format(object, spec)`, which evaluates the object, then the spec.
    // An object formats with its class's `__format__`, or as `str` with the
    // empty spec.
    fn object_format(&mut self, arg: &Operand, spec: Option<&Operand>) -> Result<Typed> {
        let object = self.boxed_operand(arg)?;
        let spec = if let Some(spec) = spec {
            self.expected_operand(spec, RustType::String)?
        } else {
            quote!("")
        };
        let mut sequence = Sequence::default();
        let value = sequence.bind("value", object);
        let spec = sequence.bind("spec", spec);
        let code = sequence.block(quote!(#value.format(&#spec, PYTHON)?));
        Ok((code, RustType::String))
    }

    // Emit a call of a builtin that calls a method of the object that is its
    // first argument, or `iter` or `next` of another value. Return `None` for
    // any other call.
    fn object_builtin(
        &mut self,
        node: &impl Ranged,
        name: &str,
        args: &[Operand],
        inferred: RustType,
    ) -> Result<Option<Typed>> {
        let [arg, rest @ ..] = args else {
            return Ok(None);
        };
        if !self.object_operand(arg) {
            // `iter` and `next` also take a generator, or an `Iterable`.
            let iterates = matches!(name, "iter" | "next");
            return iterates
                .then(|| self.iteration(node, name, args, inferred))
                .transpose();
        }
        let range = node.range();
        Ok(Some(match (name, rest) {
            ("abs", []) => {
                let value = self.value_operand(arg)?;
                self.object_unary(range, Dunder::Abs, "abs()", value, inferred)?
            }
            ("round", [] | [_]) => {
                let value = self.value_operand(arg)?;
                // The digits keep their type, so a `bool` reaches `__round__` as a `bool`.
                let digits = match rest.first() {
                    Some(digits) => Some(self.value_operand(digits)?),
                    None => None,
                };
                self.object_round(range, value, digits.as_ref(), inferred)?
            }
            ("int", []) => {
                let value = self.value_operand(arg)?;
                self.object_int(range, value)?
            }
            ("float", []) => {
                let value = self.value_operand(arg)?;
                self.object_float(range, value)?
            }
            ("format", [] | [_]) => self.object_format(arg, rest.first())?,
            ("iter", []) => {
                let value = self.value_operand(arg)?;
                if value
                    .1
                    .receivers()
                    .is_some_and(|receivers| !self.iterators_agree(receivers, Dunder::Iter))
                    && inferred == RustType::Generator
                {
                    let boxed = expr::boxed(value);
                    (quote!(rt::object::iterate(#boxed)?), RustType::Generator)
                } else {
                    self.object_iterator(range, Dunder::Iter, value)?
                }
            }
            ("next", []) => {
                let value = self.value_operand(arg)?;
                self.object_next(range, value, inferred)?
            }
            ("next", [default]) => {
                let object = self.boxed_operand(arg)?;
                let default = self.boxed_operand(default)?;
                let next = quote!(rt::object::stepping(#object).next_or(#default)?);
                expr::unbox(next, inferred)?
            }
            _ => return Ok(None),
        }))
    }

    // Emit `ord(c)` for `str`, `bytes`, or a tagged value.
    fn ord_call(&mut self, arg: &Operand) -> Result<Typed> {
        let code = match self.operand_type(arg)? {
            RustType::String => {
                let (text, _) = self.borrowed_operand(arg)?;
                quote!(rt::strings::ord_str(&#text)?)
            }
            RustType::Bytes => {
                let (bytes, _) = self.borrowed_operand(arg)?;
                quote!(rt::strings::ord_bytes(#bytes.as_ref())?)
            }
            _ => {
                let value = self.tagged_operand(arg)?;
                quote!(rt::strings::ord(&#value)?)
            }
        };
        Ok((code, RustType::Int))
    }

    // Emit `divmod(a, b)`.
    fn divmod_call(&mut self, node: &impl Ranged, a: &Operand, b: &Operand) -> Result<Typed> {
        if self.object_operand(a) || self.object_operand(b) {
            return Err(Unsupported::planned(node, "`divmod` on an object"));
        }
        let left = self.numeric_operand(a)?;
        let right = self.numeric_operand(b)?;
        Ok((quote!(#left.divmod(#right)?), Tuple))
    }

    // Emit `pow(...)` with keyword arguments `base`, `exp`, `mod`.
    fn pow_keyword_call(&mut self, call: &ExprCall, inferred: RustType) -> Result<Typed> {
        let args = call.arguments.args.iter().map(Operand::Expr).collect();
        let bound = self.arguments(
            None,
            "pow",
            args,
            operands::keyword_args(&call.arguments.keywords),
            None,
        )?;
        let (Some(base), Some(exp)) = (bound.get(0), bound.get(1)) else {
            bail!("{}: invalid pow call", self.location(call.start()));
        };
        let (code, ty) = self.pow_call(call, base, exp, bound.get(2), inferred)?;
        Ok((bound.setup.block(code), ty))
    }

    // Emit `pow(base, exp)` or `pow(base, exp, mod)`.
    fn pow_call(
        &mut self,
        node: &impl Ranged,
        base: &Operand,
        exp: &Operand,
        modulus: Option<&Operand>,
        inferred: RustType,
    ) -> Result<Typed> {
        let has_mod = match modulus {
            None => false,
            Some(m) => self.operand_type(m)? != RustType::None,
        };
        if !has_mod {
            if self.object_operand(base) || self.object_operand(exp) {
                let left = self.value_operand(base)?;
                let right = self.value_operand(exp)?;
                let left = self.pow_operand(base, left);
                let right = self.pow_operand(exp, right);
                let operation = operators::Operation {
                    range: node.range(),
                    kind: analysis_operators::Operation::Binary(HirOperator::Pow),
                };
                return self.operate(operation, left, right, inferred);
            }
            let base = self.numeric_operand(base)?;
            let exp = self.numeric_operand(exp)?;
            return Ok((
                quote!(#base.binary(rt::Op::Pow, #exp, PYTHON)?),
                RustType::Number,
            ));
        }
        let modulus = modulus.expect("checked above");
        if self.object_operand(base) || self.object_operand(exp) || self.object_operand(modulus) {
            return Err(Unsupported::planned(
                node,
                "three-argument `pow` on an object",
            ));
        }
        let base = self.numeric_operand(base)?;
        let exp = self.numeric_operand(exp)?;
        let modulus = match self.operand_type(modulus)? {
            RustType::Optional(_) => {
                let (code, inner) = self.value_operand(modulus)?;
                let RustType::Optional(inner) = inner else {
                    unreachable!("checked above");
                };
                let conv =
                    self.converted((quote!(m), *inner), RustType::Number, modulus.start())?;
                quote!(match #code { Some(m) => Some(#conv), None => None })
            }
            RustType::Value => {
                let code = self.tagged_operand(modulus)?;
                quote!(match #code {
                    Value::None => None,
                    other => Some(other.number()?),
                })
            }
            _ => {
                let code = self.numeric_operand(modulus)?;
                quote!(Some(#code))
            }
        };
        Ok((
            quote!(#base.pow_mod(#exp, #modulus, PYTHON)?),
            RustType::Number,
        ))
    }

    fn pow_operand(&self, operand: &Operand<'_>, (code, ty): Typed) -> operators::Operand {
        let described = self.operand_python_type(operand);
        let name = described.clone().unwrap_or_else(|| "object".to_owned());
        operators::Operand {
            code,
            ty,
            name,
            described,
            range: operand.source_range(),
            signed_literal: operand.signed_literal(),
        }
    }

    // Emit `round(...)` with keyword arguments `number`, `ndigits`.
    fn round_keyword_call(&mut self, call: &ExprCall, inferred: RustType) -> Result<Typed> {
        let args = call.arguments.args.iter().map(Operand::Expr).collect();
        let bound = self.arguments(
            None,
            "round",
            args,
            operands::keyword_args(&call.arguments.keywords),
            None,
        )?;
        let Some(number) = bound.get(0) else {
            bail!("{}: invalid round call", self.location(call.start()));
        };
        let (code, ty) = if self.object_operand(number) {
            let value = self.value_operand(number)?;
            let digits = match bound.get(1) {
                Some(d) => Some(self.value_operand(d)?),
                None => None,
            };
            self.object_round(call.range(), value, digits.as_ref(), inferred)?
        } else {
            self.round_call(number, bound.get(1))?
        };
        Ok((bound.setup.block(code), ty))
    }

    // Emit `round(number)` or `round(number, ndigits)` for built-in numbers.
    fn round_call(&mut self, arg: &Operand, digits: Option<&Operand>) -> Result<Typed> {
        self.check_unknown_object(arg, Dunder::Round)?;
        let n = self.numeric_operand(arg)?;
        let digits = match digits {
            None => quote!(None),
            Some(d) => match self.operand_type(d)? {
                RustType::None => quote!(None),
                RustType::Optional(inner) => {
                    let (code, _) = self.value_operand(d)?;
                    let conv = if self.converts_index(*inner) {
                        self.object_index(d.range(), (quote!(d), *inner))?
                    } else {
                        self.converted((quote!(d), *inner), RustType::Int, d.start())?
                    };
                    quote!(match #code { Some(d) => Some(#conv), None => None })
                }
                RustType::Value => {
                    let code = self.tagged_operand(d)?;
                    quote!(match #code {
                        Value::None => None,
                        other => Some(other.index()?),
                    })
                }
                _ => {
                    let digits = self.integer_operand(d)?;
                    quote!(Some(#digits))
                }
            },
        };
        Ok((quote!(#n.round(#digits)?), RustType::Number))
    }

    // Emit `complex(value)` or `complex(real, imaginary)`.
    fn complex_call(
        &mut self,
        node: &impl Ranged,
        value: &Operand,
        imaginary: Option<&Operand>,
    ) -> Result<TokenStream> {
        for arg in iter::once(value).chain(imaginary) {
            self.check_unknown_float(arg)?;
        }
        Ok(match (value, imaginary) {
            (arg, None) if self.operand_type(arg)? == RustType::String => {
                let (text, _) = self.borrowed_operand(arg)?;
                quote!(rt::parse::complex(&#text)?)
            }
            (arg, None) if self.object_operand(arg) => {
                let value = self.value_operand(arg)?;
                let (value, _) = self.object_float(node.range(), value)?;
                quote!(#value.complex()?)
            }
            (a, Some(b)) if self.object_operand(a) || self.object_operand(b) => {
                let (a, b) = self.object_parts(node.range(), a, b)?;
                quote!({ #a #b real.pair(&imaginary)? })
            }
            (a, Some(b)) => {
                let (a, b) = (self.numeric_operand(a)?, self.numeric_operand(b)?);
                quote!(#a.pair(&#b)?)
            }
            (arg, None) => {
                let value = self.numeric_operand(arg)?;
                quote!(#value.complex()?)
            }
        })
    }

    // Emit `iter` or `next` of a value that is not an object, which the
    // object's methods serve in `object_builtin`.
    fn iteration(
        &mut self,
        node: &impl Ranged,
        name: &str,
        args: &[Operand],
        inferred: RustType,
    ) -> Result<Typed> {
        match (name, args) {
            // `lazy_builtin` emits a direct call.
            ("iter", [_, _]) => Err(Unsupported::operation(
                node,
                "`iter` with a sentinel as a function that another builtin calls",
            )),
            ("iter", [arg]) => {
                let value = match arg {
                    Operand::Expr(expr) => self.iterable(&Operand::Expr(expr))?,
                    _ => self.value_operand(arg)?,
                };
                let Some(iterable) = expr::convert(value, RustType::Iterable) else {
                    bail!("{}: unsupported iter argument", self.location(arg.start()));
                };
                Ok((quote!(#iterable.start()?), RustType::Generator))
            }
            ("next", [arg, default @ ..]) if default.len() <= 1 => {
                self.next_of_generator(arg, default.first(), inferred)
            }
            _ => bail!("{}: unsupported {name} call", self.location(node.start())),
        }
    }

    // Emit `next(generator)` or `next(generator, default)`, which takes one
    // item and leaves the generator usable for the next pass.
    fn next_of_generator(
        &mut self,
        arg: &Operand,
        default: Option<&Operand>,
        inferred: RustType,
    ) -> Result<Typed> {
        let (generator, ty) = self.borrowed_operand(arg)?;
        if ty != RustType::Generator {
            return Err(Unsupported::operation(
                &arg.range(),
                "`next` of a value that is neither a generator nor an object",
            ));
        }
        let item = match default {
            None => quote!(#generator.next_item()?),
            Some(default) => {
                let default = self.boxed_operand(default)?;
                quote!(#generator.next_or(#default)?)
            }
        };
        expr::unbox(item, inferred)
    }

    // Emit a call of a builtin, whose result has the type `inferred` when a
    // method of an object gives it.
    pub(super) fn builtin(
        &mut self,
        node: &impl Ranged,
        name: &str,
        args: &[Operand],
        inferred: RustType,
    ) -> Result<Typed> {
        if let Some(called) = self.object_builtin(node, name, args, inferred)? {
            return Ok(called);
        }
        let result = match (name, args) {
            ("len", [arg]) => (self.length(node.range(), arg)?, RustType::Int),
            ("isinstance", [value, Operand::Expr(classes)]) => {
                if let Operand::Expr(value) = value {
                    self.only_inspects([*value]);
                }
                let value = self.tagged_operand(value)?;
                (self.class_test(&value, classes, "is_instance")?, Bool)
            }
            ("issubclass", [Operand::Expr(class), Operand::Expr(classes)]) => {
                let class = self.inspected(&Operand::Expr(class))?;
                (self.class_test(&class, classes, "is_subclass")?, Bool)
            }
            ("int", [] | [_] | [_, _]) => (self.int_call(node, args)?, RustType::Int),
            ("float", [] | [_]) => (self.float_call(node, args)?, RustType::F64),
            ("bool", []) => (quote!(false), Bool),
            ("bool", [Operand::Expr(arg)]) => (self.value_truth(arg)?, Bool),
            ("bool", [arg]) => {
                let (value, ty) = self.borrowed_operand(arg)?;
                (self.truth_of(arg.range(), &value, ty)?, Bool)
            }
            ("repr", [arg]) => {
                let value = self.tagged_operand(arg)?;
                (quote!(#value.repr()?), RustType::String)
            }
            ("ascii" | "bin" | "oct" | "hex" | "chr" | "ord" | "divmod" | "pow", _) => {
                self.number_or_char_builtin(node, name, args, inferred)?
            }
            ("str", []) => (quote!(String::new()), RustType::String),
            ("str", [arg]) => {
                let value = self.tagged_operand(arg)?;
                (quote!(#value.to_str()?), RustType::String)
            }
            ("complex", []) => (quote!(Complex64::default()), Complex),
            ("complex", [value, imaginary @ ..]) if imaginary.len() <= 1 => {
                (self.complex_call(node, value, imaginary.first())?, Complex)
            }
            ("abs", [arg]) => {
                self.check_unknown_object(arg, Dunder::Abs)?;
                let value = self.numeric_operand(arg)?;
                (quote!(#value.absolute()?), RustType::Number)
            }
            ("round", [arg]) => self.round_call(arg, None)?,
            ("round", [arg, digits]) => self.round_call(arg, Some(digits))?,
            ("set" | "frozenset", _) => self.set_constructor(node, name, args)?,
            ("slice", [_, ..]) if args.len() <= 3 => self.slice_constructor(args)?,
            ("range", _) if matches!(args.len(), 1..=3) => self.range_constructor(args)?,
            ("list" | "tuple" | "any" | "all" | "sum", _) => {
                self.iterable_builtin(node, name, args)?
            }
            ("hash", [arg]) => {
                let value = self.tagged_operand(arg)?;
                (quote!(#value.hash()?), RustType::Int)
            }
            ("type", [arg]) => self.class_of_value(node, arg)?,
            ("print", args) => {
                let mut statements = TokenStream::new();
                for (index, arg) in args.iter().enumerate() {
                    if index > 0 {
                        statements.extend(quote!(rt::print!(" ");));
                    }
                    let value = self.tagged_operand(arg)?;
                    statements.extend(quote!(rt::print!("{}", #value.to_str()?);));
                }
                (quote!({ #statements rt::print!("\n"); }), RustType::None)
            }
            ("callable", [arg]) => {
                let value = self.tagged_operand(arg)?;
                (quote!(#value.callable()), Bool)
            }
            ("getattr", [object, name, default @ ..]) if default.len() < 2 => self.reflect(
                node,
                attributes::Access::Get,
                [object, name],
                default.first(),
            )?,
            ("setattr", [object, name, value]) => {
                self.reflect(node, attributes::Access::Set, [object, name], Some(value))?
            }
            ("hasattr", [object, name]) => {
                self.reflect(node, attributes::Access::Has, [object, name], None)?
            }
            ("delattr", [object, name]) => {
                self.reflect(node, attributes::Access::Delete, [object, name], None)?
            }
            _ => {
                return Err(Unsupported::planned(node, format!("builtin `{name}`")));
            }
        };
        Ok(result)
    }

    // Emit a `slice(stop)`, `slice(start, stop)`, or `slice(start, stop, step)` call.
    fn slice_constructor(&mut self, args: &[Operand]) -> Result<Typed> {
        let (lower, upper, step) = match args {
            [upper] => (
                quote!(Value::None),
                self.boxed_operand(upper)?,
                quote!(Value::None),
            ),
            [lower, upper] => (
                self.boxed_operand(lower)?,
                self.boxed_operand(upper)?,
                quote!(Value::None),
            ),
            [lower, upper, step] => (
                self.boxed_operand(lower)?,
                self.boxed_operand(upper)?,
                self.boxed_operand(step)?,
            ),
            _ => unreachable!("slice_constructor takes 1 to 3 arguments"),
        };
        Ok((quote!(PySlice::new(#lower, #upper, #step)), RustType::Slice))
    }

    // Emit a call of `object.__setattr__`, which does what `setattr` does since
    // no class that the gate admits has a `__setattr__` of its own.
    fn object_setattr(&mut self, call: &ExprCall) -> Result<Typed> {
        self.check_no_keywords(call)?;
        match call.arguments.args.as_ref() {
            [object, name @ Expr::StringLiteral(_), value] => self.reflect(
                call,
                attributes::Access::Set,
                [&Operand::Expr(object), &Operand::Expr(name)],
                Some(&Operand::Expr(value)),
            ),
            _ => Err(Unsupported::planned(
                call,
                "`object.__setattr__` other than with a literal name",
            )),
        }
    }

    // Test `value` for `classes` with the runtime's method `test` if the emitter
    // knows each class, and otherwise with the one that takes a value.
    fn class_test(
        &mut self,
        value: &TokenStream,
        classes: &Expr,
        test: &str,
    ) -> Result<TokenStream> {
        if self.names_classes(classes) {
            let classes = self.classes(classes)?;
            let test = format_ident!("{test}");
            return Ok(quote!(#value.#test(&[#(#classes),*])));
        }
        self.check_origin(classes)?;
        self.only_inspects([classes]);
        let classes = self.tagged(classes)?;
        let test = format_ident!("{test}_of");
        Ok(quote!(#value.#test(&#classes)?))
    }

    // Report whether `classes`, which can be a tuple, names each class.
    fn names_classes(&self, classes: &Expr) -> bool {
        exceptions::named(classes)
            .iter()
            .all(|class| self.names_class_statically(&Operand::Expr(class)))
    }

    // The classes that a class test or a class pattern names, each with any
    // check that the program has defined it.
    pub(super) fn classes(&mut self, classes: &Expr) -> Result<Vec<TokenStream>> {
        let names = exceptions::named(classes);
        self.only_inspects(names);
        let mut found = Vec::new();
        for name in names {
            let class = match name {
                Expr::Name(_) => self.class_reference(&Operand::Expr(name))?,
                _ => self.class_expr_value(&Operand::Expr(name))?,
            };
            let (class, _) = match class {
                Some(class) => class,
                None => self.undeclared_class(name, RustType::Class)?,
            };
            found.push(class);
        }
        Ok(found)
    }

    // Emit `range(end)`, `range(start, end)`, or `range(start, end, step)`.
    fn range_constructor(&mut self, args: &[Operand]) -> Result<Typed> {
        let code = match args {
            [end] => {
                let end = self.index_operand(end)?;
                quote!(rt::PyRange::from_stop((#end).clone()))
            }
            [Operand::Expr(start), Operand::Expr(end)] => {
                let (sequence, values) = self.integer_operands(
                    &[Some(Operand::Expr(start)), Some(Operand::Expr(end))],
                    false,
                    &[0, 1],
                )?;
                sequence.block(quote!(rt::PyRange::from_bounds(#(#values),*)))
            }
            [start, end] => {
                let start = self.index_operand(start)?;
                let end = self.index_operand(end)?;
                quote!(rt::PyRange::from_bounds((#start).clone(), (#end).clone()))
            }
            [
                Operand::Expr(start),
                Operand::Expr(end),
                Operand::Expr(step),
            ] => {
                let (sequence, values) = self.integer_operands(
                    &[
                        Some(Operand::Expr(start)),
                        Some(Operand::Expr(end)),
                        Some(Operand::Expr(step)),
                    ],
                    false,
                    &[0, 1, 2],
                )?;
                sequence.block(quote!(rt::PyRange::new(#(#values),*)?))
            }
            [start, end, step] => {
                let start = self.index_operand(start)?;
                let end = self.index_operand(end)?;
                let step = self.index_operand(step)?;
                quote!(rt::PyRange::new((#start).clone(), (#end).clone(), (#step).clone())?)
            }
            _ => unreachable!("range takes 1 to 3 arguments"),
        };
        Ok((code, RustType::Range))
    }

    fn number_or_char_builtin(
        &mut self,
        node: &impl Ranged,
        name: &str,
        args: &[Operand],
        inferred: RustType,
    ) -> Result<Typed> {
        Ok(match (name, args) {
            ("ascii", [arg]) => {
                let value = self.tagged_operand(arg)?;
                (quote!(#value.ascii()?), RustType::String)
            }
            ("bin" | "oct" | "hex", [arg]) => {
                self.check_unknown_object(arg, Dunder::Index)?;
                let value = self.index_operand(arg)?;
                let method = format_ident!("{name}");
                (quote!((#value).#method()), RustType::String)
            }
            ("chr", [arg]) => {
                self.check_unknown_object(arg, Dunder::Index)?;
                let value = self.index_operand(arg)?;
                (quote!(rt::strings::chr(#value, PYTHON)?), RustType::String)
            }
            ("ord", [arg]) => self.ord_call(arg)?,
            ("divmod", [a, b]) => self.divmod_call(node, a, b)?,
            ("pow", [base, exp]) => self.pow_call(node, base, exp, None, inferred)?,
            ("pow", [base, exp, modulus]) => {
                self.pow_call(node, base, exp, Some(modulus), inferred)?
            }
            _ => {
                return Err(Unsupported::operation(
                    node,
                    format!("builtin `{name}` with these arguments"),
                ));
            }
        })
    }
}

fn dict_view_expr(value: &TokenStream, name: &str) -> TokenStream {
    let view = match name {
        "keys" => quote!(rt::View::Keys),
        "values" => quote!(rt::View::Values),
        "items" => quote!(rt::View::Items),
        _ => unreachable!("matched view name"),
    };
    quote!(rt::PyDictView::new(#value.clone(), #view))
}

// Give the result of a call the type that the arguments make of it. A generic
// function returns a tagged value where its return annotation names a type
// variable, and a method that a subclass inherits returns the type that `Self`
// has in the class that defines it.
pub(super) fn specialized((code, ty): Typed, inferred: RustType) -> Result<Typed> {
    if ty.is_tagged() {
        expr::unbox(code, inferred)
    } else {
        expr::cast((code, ty), inferred)
    }
}

// Reject `verb` applied to the function or class `name` where some path may
// not have run its definition.
pub(super) fn unrun(name: &ExprName, verb: &str) -> anyhow::Error {
    Unsupported::unbound(
        name,
        format!("{verb} `{}` where its definition may not have run", name.id),
    )
}
