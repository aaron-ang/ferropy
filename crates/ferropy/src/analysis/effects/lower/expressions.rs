use std::collections::HashMap;

use ruff_python_ast::{Expr, ExprAttribute, ExprGenerator, ExprLambda, visitor};
use ruff_text_size::Ranged;
use ty_python_semantic::types::Type;

use super::super::{Cause, Effect, Invocation, Phase, Value, Values, resolve};
use super::{Collector, plain, unknown};
use crate::analysis::{self, aliases::InferredType as _};

impl<'a> Collector<'_, 'a, '_> {
    pub(super) fn expr(&mut self, expr: &'a Expr) -> Values {
        if analysis::unreachable(
            &self.engine.program.modules[self.module()].model,
            expr.range(),
        ) {
            return plain();
        }
        match expr {
            Expr::Name(name) => {
                let values = resolve::name(self.engine, self.node, name);
                if values.contains(&Value::Unknown) {
                    self.uncertain(expr, Cause::DynamicBinding);
                    self.lifetime(expr, &values);
                }
                values
            }
            Expr::NumberLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_)
            | Expr::StringLiteral(_)
            | Expr::BytesLiteral(_)
            | Expr::EllipsisLiteral(_) => plain(),
            Expr::Call(call) => self.call(call),
            Expr::Lambda(lambda) => self.lambda(lambda),
            Expr::Await(awaited) => {
                let value = self.expr(&awaited.value);
                self.record(expr, Effect::Suspend, Cause::Primitive("await"));
                self.uncertain(expr, Cause::Protocol);
                self.activate(
                    &value,
                    Phase::Awaited,
                    Invocation::Direct,
                    expr,
                    &[],
                    &HashMap::new(),
                )
            }
            Expr::Yield(value) => {
                let values = value
                    .value
                    .as_ref()
                    .map_or_else(plain, |value| self.expr(value));
                self.engine.yielded(self.node, &values);
                self.record(expr, Effect::Suspend, Cause::Primitive("yield"));
                unknown()
            }
            Expr::YieldFrom(value) => {
                let values = self.expr(&value.value);
                let result = self.activate(
                    &values,
                    Phase::Iterated,
                    Invocation::Direct,
                    expr,
                    &[],
                    &HashMap::new(),
                );
                self.engine.yielded(self.node, &result);
                self.uncertain(expr, Cause::Protocol);
                self.record(expr, Effect::Suspend, Cause::Primitive("yield from"));
                unknown()
            }
            Expr::Attribute(attribute) => self.attribute(expr, attribute),
            Expr::BinOp(binary) => {
                let left = self.expr(&binary.left);
                let right = self.expr(&binary.right);
                if left
                    .iter()
                    .chain(&right)
                    .all(|value| *value == Value::Plain)
                {
                    plain()
                } else {
                    self.uncertain(expr, Cause::Protocol);
                    unknown()
                }
            }
            Expr::Tuple(_) | Expr::List(_) | Expr::Set(_) | Expr::Dict(_) => {
                visitor::walk_expr(self, expr);
                self.uncertain(expr, Cause::Lifetime);
                if matches!(expr, Expr::Set(_) | Expr::Dict(_)) {
                    self.uncertain(expr, Cause::Protocol);
                }
                unknown()
            }
            Expr::Generator(generator) => self.generator(expr, generator),
            _ => {
                self.uncertain(expr, Cause::Protocol);
                self.uncertain(expr, Cause::Lifetime);
                visitor::walk_expr(self, expr);
                unknown()
            }
        }
    }

    fn lambda(&mut self, lambda: &'a ExprLambda) -> Values {
        if let Some(parameters) = &lambda.parameters {
            for parameter in parameters.iter_non_variadic_params() {
                if let Some(default) = &parameter.default {
                    let values = self.expr(default);
                    let function = self.engine.locations[&(self.module(), lambda.range())];
                    self.default(function, &parameter.parameter, &values);
                    self.lifetime(default.as_ref(), &values);
                }
            }
        }
        self.uncertain(lambda, Cause::Lifetime);
        Values::from([self.engine.function_value(
            self.node,
            self.engine.locations[&(self.module(), lambda.range())],
        )])
    }

    fn attribute(&mut self, expr: &'a Expr, attribute: &'a ExprAttribute) -> Values {
        let receiver = self.expr(&attribute.value);
        self.uncertain(expr, Cause::Attribute);
        if let Some(Value::External(module, member)) =
            resolve::external(self.engine, self.node, expr)
        {
            let model = &self.engine.program.modules[self.module()].model;
            let value = if member.contains('.') {
                if matches!(
                    attribute.value.inferred_type(model),
                    Some(Type::ClassLiteral(_))
                ) {
                    Value::UnboundExternal(module, member)
                } else {
                    self.engine.external_method(
                        self.node,
                        attribute.range(),
                        (module, member),
                        &receiver,
                    )
                }
            } else {
                Value::External(module, member)
            };
            Values::from([value])
        } else {
            self.source_attribute(expr, &receiver).unwrap_or_else(|| {
                self.retained_attribute(&receiver, attribute.attr.as_str(), attribute.range())
            })
        }
    }

    fn generator(&mut self, expr: &'a Expr, generator: &'a ExprGenerator) -> Values {
        let values = generator
            .generators
            .first()
            .map_or_else(unknown, |first| self.expr(&first.iter));
        let declaration = self.engine.locations[&(self.module(), generator.range())];
        let environment = match self.engine.function_value(self.node, declaration) {
            Value::Function(_, environment) => environment,
            _ => self.node,
        };
        let id =
            self.engine
                .activation(self.node, generator.range(), declaration, environment, true);
        let known = self.engine.iterators.entry(id).or_default();
        let before = known.len();
        known.extend(values);
        self.engine.changed |= before != known.len();
        self.uncertain(expr, Cause::Protocol);
        self.uncertain(expr, Cause::Lifetime);
        Values::from([Value::Deferred(id, Phase::Iterated)])
    }
}
