use std::collections::{BTreeSet, HashMap};

use ruff_python_ast::{Expr, ExprCall};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::types::Type;

use super::super::{
    Cause, Invocation, Phase, ResultKind, Value, Values,
    graph::{Body, Inputs},
    resolve, summaries,
};
use super::{Collector, unknown};
use crate::analysis::{self, aliases::InferredType as _};

impl<'a> Collector<'_, 'a, '_> {
    fn external_targets(
        &self,
        module: &str,
        member: &str,
        receiver: &Values,
        unbound: bool,
    ) -> Vec<(String, String)> {
        let original = (module.to_owned(), member.to_owned());
        if unbound || receiver.is_empty() || !member.contains('.') {
            return vec![original];
        }
        let method = member.rsplit('.').next().expect("member has a name");
        let mut targets = BTreeSet::new();
        for value in receiver {
            let candidate = if let Value::Retained(site) = value {
                let target = &self.engine.sites[site].target;
                let class = target.1.strip_suffix(".__init__").unwrap_or(&target.1);
                (target.0.clone(), format!("{class}.{method}"))
            } else {
                original.clone()
            };
            if summaries::lookup(&candidate.0, &candidate.1, self.version()).is_some() {
                targets.insert(candidate);
            } else {
                targets.insert(original.clone());
            }
        }
        targets.into_iter().collect()
    }

    pub(super) fn retained_attribute(
        &mut self,
        receiver: &Values,
        member: &str,
        range: TextRange,
    ) -> Values {
        receiver
            .iter()
            .flat_map(|value| {
                if let Value::Retained(site) = value {
                    let target = &self.engine.sites[site].target;
                    let name = format!("{}.{}", target.1, member);
                    if summaries::lookup(&target.0, &name, self.version()).is_some() {
                        return Values::from([self.engine.external_method(
                            self.node,
                            range,
                            (target.0.clone(), name),
                            receiver,
                        )]);
                    }
                }
                unknown()
            })
            .collect()
    }

    pub(super) fn call(&mut self, call: &'a ExprCall) -> Values {
        let mut receiver = Values::new();
        let mut unbound = false;
        let functions = if let Expr::Attribute(attr) = call.func.as_ref() {
            receiver = self.expr(&attr.value);
            self.uncertain(attr, Cause::Attribute);
            if matches!(
                attr.value
                    .inferred_type(&self.engine.program.modules[self.module()].model),
                Some(Type::ClassLiteral(_))
            ) {
                unbound = true;
            }
            if let Some(value) = resolve::external(self.engine, self.node, &call.func) {
                Values::from([value])
            } else if let Some(value) = self.source_attribute(&call.func, &receiver) {
                value
            } else {
                self.retained_attribute(&receiver, attr.attr.as_str(), attr.range())
            }
        } else {
            self.expr(&call.func)
        };
        let args: Vec<_> = call
            .arguments
            .args
            .iter()
            .map(|arg| self.expr(arg))
            .collect();
        let keywords: HashMap<_, _> = call
            .arguments
            .keywords
            .iter()
            .map(|keyword| {
                if keyword.arg.is_none() {
                    self.uncertain(keyword, Cause::Protocol);
                }
                (
                    keyword
                        .arg
                        .as_ref()
                        .map_or_else(String::new, ToString::to_string),
                    self.expr(&keyword.value),
                )
            })
            .collect();
        let mut result = Values::new();
        let functions = self.refine_external(functions, &receiver, unbound);
        for function in functions {
            let (function, receiver, unbound) = match function {
                Value::BoundExternal(module, member, site) => (
                    Value::External(module, member),
                    self.engine
                        .receivers
                        .get(&site)
                        .cloned()
                        .unwrap_or_else(unknown),
                    false,
                ),
                Value::UnboundExternal(module, member) => {
                    (Value::External(module, member), Values::new(), true)
                }
                value => (value, receiver.clone(), unbound),
            };
            if let Value::External(module, member) = &function
                && let Some(values) = self.external_call(
                    call,
                    (module, member),
                    Inputs {
                        args: args.clone(),
                        keywords: keywords.clone(),
                        receiver: receiver.clone(),
                    },
                    unbound,
                )
            {
                result.extend(values);
                continue;
            }
            result.extend(self.activate(
                &Values::from([function]),
                Phase::Immediate,
                Invocation::Direct,
                call,
                &args,
                &keywords,
            ));
        }
        if result.contains(&Value::Unknown) {
            self.uncertain(call, Cause::Lifetime);
        }
        result
    }

    fn refine_external(&self, functions: Values, receiver: &Values, unbound: bool) -> Values {
        functions
            .into_iter()
            .flat_map(|function| {
                if let Value::External(module, member) = &function {
                    self.external_targets(module, member, receiver, unbound)
                        .into_iter()
                        .map(|(module, member)| Value::External(module, member))
                        .collect::<Values>()
                } else if let Value::BoundExternal(module, member, site) = &function {
                    let captured = self
                        .engine
                        .receivers
                        .get(site)
                        .cloned()
                        .unwrap_or_else(unknown);
                    self.external_targets(module, member, &captured, false)
                        .into_iter()
                        .map(|(module, member)| Value::BoundExternal(module, member, *site))
                        .collect::<Values>()
                } else {
                    Values::from([function])
                }
            })
            .collect()
    }

    fn consume(&mut self, call: &ExprCall, member: &str, args: &[Values]) -> Values {
        self.uncertain(call, Cause::Protocol);
        let Some(iterable) = args.first() else {
            return unknown();
        };
        if member == "iter" {
            if args.len() != 1 {
                return unknown();
            }
            return iterable
                .iter()
                .map(|value| match value {
                    Value::Deferred(_, Phase::Iterated) => value.clone(),
                    _ => Value::Unknown,
                })
                .collect();
        }
        let yielded = self.activate(
            iterable,
            Phase::Iterated,
            Invocation::Direct,
            call,
            &[],
            &HashMap::new(),
        );
        if member == "next" { yielded } else { unknown() }
    }

    fn external_call(
        &mut self,
        call: &ExprCall,
        target: (&str, &str),
        inputs: Inputs,
        unbound: bool,
    ) -> Option<Values> {
        let (module, member) = target;
        let Inputs {
            args,
            keywords,
            receiver,
        } = inputs;
        if module == "builtins"
            && matches!(
                member,
                "next" | "iter" | "list" | "tuple" | "set" | "sum" | "any" | "all"
            )
        {
            return Some(self.consume(call, member, &args));
        }
        let summary = summaries::lookup(module, member, self.version())?;
        let (arguments, instance) = if unbound && member.contains('.') && !args.is_empty() {
            (args[1..].to_vec(), args[0].clone())
        } else {
            (args, receiver)
        };
        let site = self.engine.site(
            self.node,
            call.range(),
            (module.to_owned(), member.to_owned()),
            summary,
            Inputs {
                args: arguments,
                keywords,
                receiver: instance,
            },
        );
        if summary.phase == Phase::Immediate {
            self.engine
                .edge(self.node, site, Phase::Immediate, Invocation::Direct);
        }
        if !summary.complete {
            self.uncertain(call, Cause::OpaqueCall);
        }
        let value = match summary.result {
            ResultKind::Plain => Value::Plain,
            ResultKind::Unknown => Value::Unknown,
            ResultKind::Deferred(phase) => Value::Deferred(site, phase),
            ResultKind::Retained => Value::Retained(site),
        };
        self.uncertain(call, Cause::Lifetime);
        Some(Values::from([value]))
    }

    pub(super) fn source_attribute(&mut self, expr: &Expr, receiver: &Values) -> Option<Values> {
        let model = &self.engine.program.modules[self.module()].model;
        let definition = expr
            .inferred_type(model)?
            .definition(model.db(), &model.program_environment())?
            .definition()?;
        let source = self
            .engine
            .program
            .module_index(definition.file(model.db()))?;
        if self.engine.program.modules[source].cyclic {
            return Some(unknown());
        }
        let function = *self.engine.definitions.get(&definition)?;
        if let Body::Function(def) = self.engine.bodies[function].2 {
            let defining = &self.engine.program.modules[source].model;
            if !analysis::decorators::running(defining, def)
                .iter()
                .all(|decorator| {
                    analysis::builtin(defining, &decorator.expression, "staticmethod")
                        || analysis::builtin(defining, &decorator.expression, "classmethod")
                })
            {
                return Some(unknown());
            }
            if definition.scope(model.db())
                == ty_python_core::global_scope(
                    model.db(),
                    self.engine.program.modules[source].model.program_file(),
                )
                && self
                    .engine
                    .globals
                    .get(&(source, definition.place(model.db())))
                    .is_some_and(|count| *count > 1)
            {
                return Some(unknown());
            }
        }
        let value = if matches!(expr.inferred_type(model), Some(Type::BoundMethod(_))) {
            self.engine.method(
                self.node,
                expr.range(),
                function,
                match self.engine.function_value(self.node, function) {
                    Value::Function(_, environment) => environment,
                    _ => return Some(unknown()),
                },
                receiver,
            )
        } else {
            self.engine.function_value(self.node, function)
        };
        Some(Values::from([value]))
    }
}
