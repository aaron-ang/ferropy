//! Emit class statements, class body names, stored/decorated methods and
//! inherited method copies.

use std::collections::HashMap;

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, ExprName, Stmt, StmtFunctionDef};
use ruff_text_size::Ranged;

use super::{CALL, ClassGuard, copy_key, method_key};
use crate::{
    analysis::{
        self,
        classes::{MemberKind, Role, generic_base},
        decorators,
    },
    codegen::{
        Emitter, Mismatch, Unsupported,
        class_hooks::Bound,
        dataclasses::Given,
        expr::{self, Typed},
        module,
        operands::Operand,
        projection::Consumption,
        stored,
    },
    hir::{
        decl::HirFunction,
        nodes::{ClassDefNode, DecoratorNode, ExprNode, FunctionDefNode, NameNode, StmtNode},
    },
    rust_type::RustType,
    syntax,
};

impl Emitter<'_, '_> {
    // Read a name in a class body that the body binds, or return `None` for
    // any other name. Only the body's own code sees its names, so a lambda
    // or comprehension in it reads past them.
    pub(in crate::codegen) fn class_name(&mut self, name: &ExprName) -> Result<Option<Typed>> {
        let Some(class) = self.class_body else {
            return Ok(None);
        };
        let key = self.classes.mangled(Some(class), &name.id);
        let member = self.classes.entries[class]
            .members
            .iter()
            .filter(|member| member.name == key)
            .min_by_key(|member| matches!(member.kind, MemberKind::Declaration));
        let Some(member) = member else {
            return Ok(None);
        };
        // Until the class statement ends, the name holds what `field` returned.
        let described = self.classes.entries[class]
            .dataclass
            .as_ref()
            .is_some_and(|dataclass| {
                let mut fields = dataclass.fields.iter();
                fields.any(|field| field.name == key && field.call.is_some())
            });
        if described
            || !matches!(member.kind, MemberKind::Value(value) if value.end() <= name.start())
            || !self.lambda_locals.is_empty()
            || !self.comprehensions.is_empty()
        {
            return Err(Unsupported::operation(
                name,
                format!(
                    "reading `{}` where the class body that also binds it cannot give its value",
                    name.id
                ),
            ));
        }
        let narrowed = self.ty(name)?;
        self.read_class(name, class, &key, narrowed, Consumption::Typed)
            .map(Some)
    }

    // Run a class statement: bind what its body binds, in order, then its
    // name.
    pub(in crate::codegen) fn class_definition(&mut self, class: ClassDefNode<'_>) -> Result<()> {
        let class = class.as_ast();
        let index = self.classes.defined_by(&self.model, class);
        // Record each rejection and go on, so one run reports them all.
        if let Err(error) = self.check_markers(&DecoratorNode::from_slice(&class.decorator_list)) {
            self.rejected.push(error.downcast()?);
        }
        self.check_library_names(index)?;
        for base in class.bases() {
            if generic_base(&self.model, base) {
                let checks = self.check_bound(ExprNode::from_ast(base))?;
                self.push(checks);
            } else if let Some((_, true)) = self.class_of(base)?
                && let ClassGuard::Declared(Some(guard)) = self.class_guard(base, "reading")?
            {
                self.push(guard);
            }
        }
        let outer = self.class_body.replace(index);
        let inherits = self.inherits_init_subclass(index);
        let mut bound = Vec::new();
        let body = self.capture(|scope| {
            scope.in_class(index, index, |scope| {
                for stmt in &class.body {
                    match scope.class_statement(index, stmt) {
                        Ok(value) => bound.extend(value),
                        Err(error) => scope.rejected.push(error.downcast()?),
                    }
                    if let Stmt::AnnAssign(assign) = stmt
                        && !scope.gated(StmtNode::from_ast(stmt))
                        && let Err(error) =
                            scope.check_annotation(ExprNode::from_ast(&assign.annotation))
                    {
                        scope.rejected.push(error.downcast()?);
                    }
                }
                scope.set_names(index, &bound, inherits)
            })
        });
        self.class_body = outer;
        self.init_subclass(ClassDefNode::from_ast(class), body?)?;
        self.metaclass_hooks(ClassDefNode::from_ast(class), index, &bound)?;
        self.store_field_defaults(index)?;
        if self.returns.is_some() {
            self.bound.insert(class.name.to_string());
        } else {
            self.bind_import(&class.name);
        }
        Ok(())
    }

    // Run a statement of a class body, and return the value that it binds.
    fn class_statement<'c>(&mut self, class: usize, stmt: &'c Stmt) -> Result<Option<Bound<'c>>> {
        if self.gated(StmtNode::from_ast(stmt)) || analysis::unreachable(&self.model, stmt.range())
        {
            return Ok(None);
        }
        let assign_target = match stmt {
            Stmt::Assign(assign) => Some(assign.targets[0].range()),
            _ => None,
        };
        if self.member_statement(class, assign_target)? {
            return Ok(None);
        }
        let ann_assign_target = stmt
            .as_ann_assign_stmt()
            .map(|assign| assign.target.range());
        let field = self.field_statement(class, ann_assign_target)?;
        if matches!(field, Some(Given::Other)) {
            return Ok(None);
        }
        let (target, value) = match stmt {
            Stmt::FunctionDef(def) if decorators::overload(&self.model, def) => {
                return self
                    .function_definition(FunctionDefNode::from_ast(def))
                    .map(|()| None);
            }
            Stmt::FunctionDef(def) => {
                self.check_markers(&DecoratorNode::from_slice(&def.decorator_list))?;
                let (name, role) = self.classes.role_of(class, def);
                let owner = &self.classes.entries[class].key;
                let key = method_key(owner, &name, role);
                if role == Role::Decorated {
                    return self
                        .decorated_method(class, def, &name, &key)
                        .map(|()| None);
                }
                let def_node = FunctionDefNode::from_ast(def);
                let defaults = self.def_default_operands(def_node);
                self.store_defaults(&key, &defaults, |scope| scope.check_signature(def_node))?;
                return self
                    .store_method_value(class, def, &name, role)
                    .map(|()| None);
            }
            Stmt::Assign(assign) if let [target] = assign.targets.as_slice() => {
                (target, Operand::Expr(assign.value.as_ref()))
            }
            Stmt::AnnAssign(assign) => match &assign.value {
                Some(value) => match field {
                    Some(Given::Value(value)) => (assign.target.as_ref(), value),
                    _ => (assign.target.as_ref(), Operand::Expr(value.as_ref())),
                },
                None => return Ok(None),
            },
            Stmt::Pass(_) => return Ok(None),
            Stmt::Expr(s) if s.value.is_string_literal_expr() => return Ok(None),
            _ => bail!("{}: unsupported statement", self.location(stmt.start())),
        };
        let Expr::Name(name) = target else {
            bail!(
                "{}: unsupported assignment target",
                self.location(target.start())
            );
        };
        let key = self.classes.mangled(Some(class), &name.id);
        if key == "__slots__" {
            return Ok(None);
        }
        let value = match stmt {
            Stmt::AnnAssign(assign) => {
                self.annotated(&value, &Operand::Expr(&assign.annotation))?
            }
            _ => self.value_operand(&value)?,
        };
        let ty = value.1;
        self.write_class(name, class, &key, value)?;
        Ok(Some(Bound {
            name: NameNode::from_ast(name),
            key,
            ty,
        }))
    }

    // Run the `def` of the decorated method `name` of `class`, which stores
    // what its decorators return in the class.
    fn decorated_method(
        &mut self,
        class: usize,
        def: &StmtFunctionDef,
        name: &str,
        key: &str,
    ) -> Result<()> {
        let mut copies = Vec::new();
        for concrete in self.program.classes.family(class).collect::<Vec<_>>() {
            // An undeclared method is rejected, and its rejection is reported.
            let Some(sig) = self.method_signature(class, concrete, name, Role::Decorated) else {
                return Ok(());
            };
            stored::check_storable(&sig, &def.name)?;
            copies.push((concrete, sig));
        }
        let RustType::Object(object) = self.program.classes.object(class) else {
            unreachable!("a class has objects");
        };
        self.check_unnamed(&def.name, RustType::Function)?;
        let decs: Vec<_> = decorators::running(self.program, self.module, def)
            .into_iter()
            .map(|d| (d.range(), Operand::Expr(&d.expression)))
            .collect();
        let def_node = FunctionDefNode::from_ast(def);
        let defaults = self.def_default_operands(def_node);
        let value = self.decorate(
            &decs,
            |scope| scope.store_defaults(key, &defaults, |scope| scope.check_signature(def_node)),
            |scope| scope.stored_method(object, copies, def.name.start()),
        )?;
        let (value, _) = expr::checked(value, RustType::Function)?;
        let (path, _) = self.class_value(class, name, RustType::Function);
        self.push(quote!(rt::Global::store(&#path, #value);));
        Ok(())
    }

    // Store the values that code reads a method of `class` as, when the body of
    // the class runs its `def`. Reads set the flag, and the program emits again.
    fn store_method_value(
        &mut self,
        class: usize,
        def: &StmtFunctionDef,
        name: &str,
        role: Role,
    ) -> Result<()> {
        let Some(own) = self.method_signature(class, class, name, role) else {
            return Ok(());
        };
        let replaced = self.classes.is_replaced_method(class, name);
        let called = name == CALL && self.shared.called.contains(&class);
        if !own.stored && !called && !replaced {
            return Ok(());
        }
        let owner = &self.classes.entries[class].key;
        let key = method_key(owner, name, role);
        let at = def.name.start();
        if replaced {
            let mut copies = Vec::new();
            for concrete in self.program.classes.family(class).collect::<Vec<_>>() {
                let Some(sig) = self.method_signature(class, concrete, name, role) else {
                    return Ok(());
                };
                stored::check_storable(&sig, &def.name)?;
                copies.push((concrete, sig));
            }
            let RustType::Object(object) = self.program.classes.object(class) else {
                unreachable!("a class has objects");
            };
            let value = self.stored_method(object, copies, at)?;
            let (path, _) = self.class_value(class, name, RustType::Function);
            self.push(quote!(rt::Global::store(&#path, #value);));
            return Ok(());
        }
        let mut values = Vec::new();
        match role {
            Role::Method => {
                let mut copies = Vec::new();
                for concrete in self.program.classes.family(class).collect::<Vec<_>>() {
                    // An undeclared method is rejected, and its rejection is reported.
                    let Some(sig) = self.method_signature(class, concrete, name, role) else {
                        return Ok(());
                    };
                    stored::check_storable(&sig, &def.name)?;
                    copies.push((concrete, sig));
                }
                let RustType::Object(object) = self.program.classes.object(class) else {
                    unreachable!("a class has objects");
                };
                values.push((key, self.stored_method(object, copies, at)?));
            }
            Role::Static => {
                stored::check_storable(&own, &def.name)?;
                values.push((key, self.stored_function(own, &def.name)?));
            }
            _ => {
                for concrete in self.program.classes.family(class).collect::<Vec<_>>() {
                    let Some(sig) = self.method_signature(class, concrete, name, role) else {
                        return Ok(());
                    };
                    stored::check_storable(&sig, &def.name)?;
                    let value = self.stored_class_method(sig, &def.name)?;
                    values.push((copy_key(key.clone(), class, concrete), value));
                }
            }
        }
        for (key, value) in values {
            let (path, _) = self.global(self.module, &stored::value_key(&key), RustType::Function);
            self.push(quote!(rt::Global::store(&#path, #value);));
        }
        Ok(())
    }

    // The value that code reads the method `name` of `owner` as, for objects of
    // the class `concrete`, which the body of `owner` stores. Return `None`
    // when the method is not declared.
    pub(super) fn method_item(
        &mut self,
        node: &impl Ranged,
        owner: usize,
        concrete: usize,
        name: &str,
        role: Role,
    ) -> Result<Option<TokenStream>> {
        // The class holds what the decorators returned or what runtime
        // replacement stored.
        if self.classes.is_dynamic_method(owner, role, name) {
            let (path, _) = self.class_value(owner, name, RustType::Function);
            return Ok(Some(quote!(rt::Global::get(&#path))));
        }
        let module = self.classes.entries[owner].module;
        let key = method_key(&self.classes.entries[owner].key, name, role);
        let Some(sig) = self.method_signature(owner, owner, name, role) else {
            return Ok(None);
        };
        if decorators::overloaded_method(
            &self.program.modules[module].model,
            self.classes.entries[owner].statement,
            name,
        ) {
            return Err(Unsupported::operation(
                node,
                "an overloaded method as a value",
            ));
        }
        stored::check_storable(&sig, node)?;
        if !sig.stored {
            self.update_signature(module, &key, |sig| sig.stored = true);
        }
        let key = if role == Role::Class {
            copy_key(key, owner, concrete)
        } else {
            key
        };
        let (path, _) = self.global(module, &stored::value_key(&key), RustType::Function);
        Ok(Some(quote!(rt::Global::get(&#path))))
    }

    // Emit the copies of a method that code calls for subclasses of the
    // class `owner` that defines it.
    pub(in crate::codegen) fn inherited(
        &mut self,
        owner: usize,
        hir_fn: &HirFunction,
        key: &str,
    ) -> Result<TokenStream> {
        let def = hir_fn.def;
        let mut items = TokenStream::new();
        for concrete in self.program.classes.family(owner).collect::<Vec<_>>() {
            let key = copy_key(key.to_owned(), owner, concrete);
            let called = self.shared.inherited.contains(&(self.module, key.clone()));
            if concrete == owner || !called {
                continue;
            }
            let copy = self.in_class(owner, concrete, |scope| {
                module::emit_functions(scope, hir_fn, &key, &HashMap::new())
            });
            match copy {
                Ok(copy) => items.extend(copy),
                // ty checks the body only for the class that defines it.
                Err(error) if error.is::<Mismatch>() && !self.shared.rejected() => {
                    self.returns = None;
                    self.function = None;
                    self.finish_scope(0);
                    let class = &self.classes.entries[concrete].statement.name;
                    self.rejected.push(Unsupported {
                        range: def.name.range(),
                        code: "unsupported-operation",
                        construct: syntax::Unsupported::new(
                            format!(
                                "inheriting `{}` in class `{class}`, which overrides what the \
                                 method uses with other types,",
                                def.name
                            ),
                            false,
                        ),
                    });
                }
                Err(error) => return Err(error),
            }
        }
        Ok(items)
    }
}
