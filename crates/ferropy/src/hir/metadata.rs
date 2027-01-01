//! Lower frontend [`Program`] and [`Classes`] into frontend-independent
//! [`ferropy_hir::metadata::ProgramMeta`] and [`ClassTable`].

use std::collections::{HashMap, HashSet};
use std::ptr;

use ferropy_hir::dunder::Dunder;
use ferropy_hir::metadata::{
    ClassBase, ClassDataclass, ClassEntry, ClassEnum, ClassMember, ClassTable, ModuleMeta,
    ProgramMeta,
};
use ferropy_hir::ops::HirPythonVersion;
use ferropy_hir::query::{
    DataclassDefault, DataclassField, Descriptor, EnumGiven, EnumVariant, HirMemberKind,
};
use ferropy_hir::span::Span;
use ruff_text_size::Ranged;

use super::arena::NodeArena;
use super::resolve::{self, Base, Classes, MemberKind, Program, Rebound, shared_methods};
use super::span::SpanExt;
use crate::analysis::{dataclasses, enums};

/// Build a `'static` [`ProgramMeta`] snapshot from `program` and `classes`.
pub(crate) fn build<'a>(
    program: &'a Program<'_>,
    classes: &Classes<'a, '_>,
    arena: &mut NodeArena<'a>,
    python_version: HirPythonVersion,
) -> ProgramMeta {
    let modules = program
        .modules
        .iter()
        .map(|module| {
            let rebound = Rebound::new(&module.model, &module.parsed);
            ModuleMeta {
                name: module.name.clone(),
                source_text: resolve::module_source_text(module),
                cyclic: module.cyclic,
                lazy_names: module.lazy_names.clone(),
                lazy_submodules: module.lazy_submodules.clone(),
                rebound_globals: rebound.globals().map(str::to_owned).collect(),
            }
        })
        .collect();

    let stop_iteration = program.modules.iter().any(resolve::names_stop_iteration);
    let family_methods = shared_methods::collect(program, classes);
    let class_table = build_classes(program, classes, arena);

    ProgramMeta {
        modules,
        stop_iteration,
        family_methods,
        python_version,
        classes: class_table,
    }
}

fn lower_base(base: Base<'_>) -> ClassBase {
    match base {
        Base::Class(c) => ClassBase::Class(c),
        Base::Exception(e) => ClassBase::Exception(e),
        Base::External(_) => ClassBase::External,
        Base::Unknown => ClassBase::Unknown,
    }
}

#[expect(clippy::too_many_lines, reason = "builds all fields of ClassEntry")]
fn build_classes<'a>(
    program: &'a Program<'_>,
    classes: &Classes<'a, '_>,
    arena: &mut NodeArena<'a>,
) -> ClassTable {
    let entries = (0..classes.entries.len())
        .map(|index| {
            let class = &classes.entries[index];
            let statement = arena.intern_class_def(class.statement);
            let members = class
                .members
                .iter()
                .map(|member| ClassMember {
                    name: member.name.clone(),
                    dunder: member.dunder,
                    range: Span::from_text_range(member.range),
                    kind: match member.kind {
                        MemberKind::Function(def, role) => {
                            HirMemberKind::Function(arena.intern_function_def(def), role)
                        }
                        MemberKind::Value(expr) => HirMemberKind::Value(arena.intern_expr(expr)),
                        MemberKind::Declaration => HirMemberKind::Declaration,
                        MemberKind::Other => HirMemberKind::Other,
                    },
                })
                .collect();

            let dataclass = class.dataclass.as_ref().map(|dc| ClassDataclass {
                own: dc
                    .own
                    .iter()
                    .map(|field| DataclassField {
                        name: field.name.clone(),
                        owner: field.owner,
                        target: arena.intern_name(field.target),
                        annotation: arena.intern_expr(field.annotation),
                        default: match field.default {
                            dataclasses::Default::Required => DataclassDefault::Required,
                            dataclasses::Default::Value(e) => {
                                DataclassDefault::Value(arena.intern_expr(e))
                            }
                            dataclasses::Default::Factory(e) => {
                                DataclassDefault::Factory(arena.intern_expr(e))
                            }
                        },
                        keyword_only: field.keyword_only,
                        init: field.init,
                        init_only: field.init_only,
                        repr: field.repr,
                        compare: field.compare,
                        hash: field.hash,
                        call: field.call.map(|c| arena.intern_call(c)),
                    })
                    .collect(),
                frozen: dc.frozen,
                slots: dc.slots,
                generated: dc.generated.clone(),
                names: dc.names.iter().map(|e| arena.intern_expr(e)).collect(),
            });

            let fields = classes
                .described_fields(index)
                .into_iter()
                .filter_map(|field| {
                    let own = &classes.entries[field.owner].dataclass.as_ref()?.own;
                    let position = own.iter().position(|other| ptr::eq(other, field))?;
                    Some((field.owner, position))
                })
                .collect();

            let enumeration = class.enumeration.as_ref().map(|en| ClassEnum {
                variants: en
                    .variants
                    .iter()
                    .map(|variant| EnumVariant {
                        name: variant.name.to_owned(),
                        target: arena.intern_name(variant.target),
                        value: match variant.value {
                            enums::Given::Expr(e) => EnumGiven::Expr(arena.intern_expr(e)),
                            enums::Given::Auto(n) => EnumGiven::Auto(n),
                        },
                        alias: variant.alias,
                    })
                    .collect(),
                generated: en.generated.clone(),
                names: en.names.iter().map(|e| arena.intern_expr(e)).collect(),
            });

            let mut descriptors = HashMap::new();
            for ((owner, name), &desc_class) in classes.descriptors_table() {
                if *owner == index {
                    descriptors.insert(
                        name.clone(),
                        Descriptor {
                            owner: index,
                            class: desc_class,
                            has_get: classes.defined(desc_class, Dunder::Get).is_some(),
                            has_set: classes.defined(desc_class, Dunder::Set).is_some(),
                            has_delete: classes.defined(desc_class, Dunder::Delete).is_some(),
                            instance: false,
                        },
                    );
                }
            }

            let declared_slots: Option<HashSet<String>> = classes
                .slots(index)
                .map(|slots| slots.into_iter().collect());

            ClassEntry {
                module: class.module,
                statement,
                name: class.statement.name.to_string(),
                name_range: Span::from_text_range(class.statement.name.range()),
                key: class.key.clone(),
                scope: class.scope,
                bases: class.bases.iter().copied().map(lower_base).collect(),
                mro: classes
                    .resolution_order(index)
                    .map(|order| order.iter().copied().map(lower_base).collect()),
                members,
                dataclass,
                fields,
                enumeration,
                family: program.classes.family(index).collect(),
                object_type: program.classes.object(index),
                exact_type: program.classes.exact(index),
                is_metaclass: classes.is_metaclass(index),
                metaclass: classes.metaclass(index),
                is_group: classes.is_group(index),
                is_exception_group: classes.is_exception_group(index),
                exceptions: classes.exceptions(index),
                holds_undeclared: classes.holds_undeclared(index),
                weakrefable: classes.weakrefable(index),
                undeclared_slots: classes.undeclared_slots(index).into_iter().collect(),
                declared_slots,
                names: classes.names(index).into_iter().collect(),
                mapping: classes.mapping(index),
                line: classes.line(index),
                descriptors,
            }
        })
        .collect();

    ClassTable {
        entries,
        homes: classes.homes_table().clone(),
        replaced_methods: classes.replaced_methods_set().clone(),
        exception_members: classes.exception_members(),
        compares: classes.compares(),
        finalizes: classes.finalizes(),
        formats: classes.formats(),
        names_values: classes.names_values(),
        drops_suspended: classes.drops_suspended_flag(),
    }
}
