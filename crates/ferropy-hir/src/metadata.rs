//! Precomputed, frontend-independent program, module, and class metadata tables.
//!
//! Moving these plain data tables into `ferropy-hir` keeps trivial field and
//! MRO lookups off the `Frontend` trait.

use std::collections::{HashMap, HashSet};

use crate::dunder::{Dunder, SpecialAttr};
use crate::handles::{ClassDefHandle, ExprHandle, FunctionDefHandle};
use crate::ops::HirPythonVersion;
use crate::query::{
    ClassScope, DataclassField, Descriptor, EnumVariant, HirLookup, HirMemberKind, Role,
};
use crate::rust_type::{Receivers, RustType};
use crate::span::Span;

/// Precomputed metadata for a transpiled Python program.
#[derive(Clone, Debug)]
pub struct ProgramMeta {
    pub modules: Vec<ModuleMeta>,
    pub stop_iteration: bool,
    pub family_methods: HashSet<(usize, String)>,
    pub python_version: HirPythonVersion,
    pub classes: ClassTable,
}

/// Precomputed metadata for one module in a [`ProgramMeta`].
#[derive(Clone, Debug)]
pub struct ModuleMeta {
    pub name: String,
    pub source_text: String,
    pub cyclic: bool,
    pub lazy_names: HashSet<String>,
    pub lazy_submodules: HashSet<String>,
    pub rebound_globals: HashSet<String>,
}

/// A class in another class's bases or method resolution order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassBase {
    Class(usize),
    Exception(&'static str),
    External,
    Unknown,
}

/// One member bound or declared in a class body.
#[derive(Clone, Debug)]
pub struct ClassMember {
    pub name: String,
    pub dunder: Option<Dunder>,
    pub range: Span,
    pub kind: HirMemberKind,
}

/// Pure dataclass metadata for a class decorated with `@dataclass`.
#[derive(Clone, Debug)]
pub struct ClassDataclass {
    /// The fields that the class's own body declares. [`ClassTable::fields`] adds
    /// those of the base classes.
    pub own: Vec<DataclassField>,
    pub frozen: bool,
    pub slots: bool,
    pub generated: Vec<Dunder>,
    pub names: Vec<ExprHandle>,
}

impl ClassDataclass {
    /// Report whether `@dataclass` generates the special method `name`.
    #[must_use]
    pub fn generates(&self, name: Dunder) -> bool {
        self.generated.contains(&name)
    }
}

/// Pure enumeration metadata for a class inheriting from `enum.Enum`.
#[derive(Clone, Debug)]
pub struct ClassEnum {
    pub variants: Vec<EnumVariant>,
    pub generated: Vec<Dunder>,
    pub names: Vec<ExprHandle>,
}

impl ClassEnum {
    /// Report whether `Enum` generates the special method `name`.
    #[must_use]
    pub fn generates(&self, name: Dunder) -> bool {
        self.generated.contains(&name)
    }

    /// Return the variant named `name`, if any.
    #[must_use]
    pub fn variant(&self, name: &str) -> Option<&EnumVariant> {
        self.variants.iter().find(|variant| variant.name == name)
    }

    /// Return the canonical members of this enumeration, excluding aliases.
    pub fn members(&self) -> impl Iterator<Item = &EnumVariant> {
        self.variants
            .iter()
            .filter(|variant| variant.alias.is_none())
    }
}

/// Precomputed metadata for one class in [`ClassTable`].
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "stores independent precomputed class traits (abstract, builtin, exception, metaclass, etc.)"
)]
pub struct ClassEntry {
    pub module: usize,
    pub statement: ClassDefHandle,
    pub name: String,
    pub name_range: Span,
    pub key: String,
    pub scope: ClassScope,
    pub bases: Vec<ClassBase>,
    pub mro: Option<Vec<ClassBase>>,
    pub members: Vec<ClassMember>,
    pub dataclass: Option<ClassDataclass>,
    /// The dataclass fields of the class, also those that it inherits, in order:
    /// the class that declares each and the position among its own fields.
    pub fields: Vec<(usize, usize)>,
    pub enumeration: Option<ClassEnum>,
    pub family: Vec<usize>,
    pub object_type: RustType,
    pub exact_type: RustType,
    pub is_metaclass: bool,
    pub metaclass: Option<usize>,
    pub is_group: bool,
    pub is_exception_group: bool,
    pub exceptions: Vec<&'static str>,
    pub holds_undeclared: bool,
    pub weakrefable: bool,
    pub undeclared_slots: Vec<String>,
    pub declared_slots: Option<HashSet<String>>,
    pub names: Vec<String>,
    pub mapping: Option<bool>,
    pub line: Vec<usize>,
    pub descriptors: HashMap<String, Descriptor>,
}

/// Frontend-independent class table replacing direct reads of `analysis::Classes`
/// and `rust_type::ClassTable` in code generation.
#[derive(Clone, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "stores independent whole-program class flags precomputed once during analysis"
)]
pub struct ClassTable {
    pub entries: Vec<ClassEntry>,
    pub homes: HashMap<String, HashMap<usize, usize>>,
    pub replaced_methods: HashSet<(usize, String)>,
    pub exception_members: HashMap<&'static str, HashSet<String>>,
    pub compares: bool,
    pub finalizes: bool,
    pub formats: bool,
    pub names_values: bool,
    pub drops_suspended: bool,
}

impl ClassTable {
    /// Return the classes in `class`'s family (itself and its subclasses).
    pub fn family(&self, class: usize) -> impl Iterator<Item = usize> + '_ {
        self.entries[class].family.iter().copied()
    }

    /// Return the `RustType` representing any instance of `class` (or its family).
    #[must_use]
    pub fn object(&self, class: usize) -> RustType {
        self.entries[class].object_type
    }

    /// Return the `RustType` representing an exact instance of `class`.
    #[must_use]
    pub fn exact(&self, class: usize) -> RustType {
        self.entries[class].exact_type
    }

    /// Return the positions of the classes whose objects `receivers` hold, each once.
    #[must_use]
    pub fn concrete(&self, receivers: Receivers) -> Vec<usize> {
        let mut concrete: Vec<usize> = match receivers {
            Receivers::Class(class) => self.family(class.index).collect(),
            Receivers::Union(union) => union
                .members
                .iter()
                .flat_map(|member| self.family(member.index))
                .collect(),
        };
        concrete.sort_unstable();
        concrete.dedup();
        concrete
    }

    /// Return the scope where `class` is defined.
    #[must_use]
    pub fn scope(&self, class: usize) -> ClassScope {
        self.entries[class].scope
    }

    /// Return the C3 method resolution order of `class`, if known.
    #[must_use]
    pub fn resolution_order(&self, class: usize) -> Option<&[ClassBase]> {
        self.entries[class].mro.as_deref()
    }

    /// Report whether instances of `class` support weak references.
    #[must_use]
    pub fn weakrefable(&self, class: usize) -> bool {
        self.entries[class].weakrefable
    }

    /// Report whether objects of the class at `class` have no hash, since the
    /// first class with an `__eq__` in its method resolution order comes
    /// before any `__hash__`.
    #[must_use]
    pub fn unhashable(&self, class: usize) -> bool {
        let binds = |class: usize, name: Dunder| {
            let mut members = self.entries[class].members.iter();
            members.any(|member| member.dunder == Some(name)) || self.generates(class, name)
        };
        self.entries[class]
            .line
            .iter()
            .copied()
            .find(|&class| binds(class, Dunder::Eq) || binds(class, Dunder::Hash))
            .is_some_and(|class| !binds(class, Dunder::Hash))
    }

    /// The attribute name and role of a function in the body of `class`.
    #[must_use]
    pub fn role_of(
        &self,
        class: usize,
        def: FunctionDefHandle,
        fallback_name: &str,
    ) -> (String, Role) {
        self.entries[class]
            .members
            .iter()
            .find_map(|member| match member.kind {
                HirMemberKind::Function(found, role) if found == def => {
                    Some((member.name.clone(), role))
                }
                _ => None,
            })
            .unwrap_or_else(|| (fallback_name.to_owned(), Role::Decorated))
    }

    /// Report whether any class defines an ordering/equality method.
    #[must_use]
    pub fn compares(&self) -> bool {
        self.compares
    }

    /// Report whether any class defines `__del__`.
    #[must_use]
    pub fn finalizes(&self) -> bool {
        self.finalizes
    }

    /// Report whether any class defines `__format__`.
    #[must_use]
    pub fn formats(&self) -> bool {
        self.formats
    }

    /// Report whether any class has named class values (e.g. enums).
    #[must_use]
    pub fn names_values(&self) -> bool {
        self.names_values
    }

    /// Report whether `class` is a metaclass (inherits from `type`).
    #[must_use]
    pub fn is_metaclass(&self, class: usize) -> bool {
        self.entries[class].is_metaclass
    }

    /// Return the resolved program metaclass of `class`, if other than `type`.
    #[must_use]
    pub fn metaclass(&self, class: usize) -> Option<usize> {
        self.entries[class].metaclass
    }

    /// Report whether `class` inherits from `BaseExceptionGroup` or `ExceptionGroup`.
    #[must_use]
    pub fn is_group(&self, class: usize) -> bool {
        self.entries[class].is_group
    }

    /// Report whether `class` inherits from `ExceptionGroup`.
    #[must_use]
    pub fn is_exception_group(&self, class: usize) -> bool {
        self.entries[class].is_exception_group
    }

    /// Return the built-in exception base names of `class`.
    #[must_use]
    pub fn exceptions(&self, class: usize) -> &[&'static str] {
        &self.entries[class].exceptions
    }

    /// Report whether `class` instances can hold undeclared attributes.
    #[must_use]
    pub fn holds_undeclared(&self, class: usize) -> bool {
        self.entries[class].holds_undeclared
    }

    /// Return the undeclared slot names of `class`.
    #[must_use]
    pub fn undeclared_slots(&self, class: usize) -> &[String] {
        &self.entries[class].undeclared_slots
    }

    /// Report whether instances of `class` can hold an attribute `name`.
    #[must_use]
    pub fn has_slot(&self, class: usize, name: &str) -> bool {
        self.entries[class].line.iter().any(|&ancestor| {
            self.entries[ancestor]
                .declared_slots
                .as_ref()
                .is_none_or(|slots| {
                    slots.contains(name) || slots.contains(SpecialAttr::Dict.as_str())
                })
        })
    }

    /// Report whether instances of `class` have a `__dict__` slot for arbitrary attributes.
    #[must_use]
    pub fn has_dict(&self, class: usize) -> bool {
        self.has_slot(class, SpecialAttr::Dict.as_str())
    }

    /// Report whether the program declares or assigns the attribute `name` of
    /// the instances of `class`, other than with `setattr`.
    #[must_use]
    pub fn declares(&self, class: usize, name: &str) -> bool {
        self.entries[class].names.iter().any(|n| n == name)
    }

    /// Return the attribute names stored on instances of `class`.
    #[must_use]
    pub fn names(&self, class: usize) -> &[String] {
        &self.entries[class].names
    }

    /// Report whether `class` implements the mapping protocol.
    #[must_use]
    pub fn mapping(&self, class: usize) -> Option<bool> {
        self.entries[class].mapping
    }

    /// Return the home class that owns storage for attribute `name` on `class`.
    #[must_use]
    pub fn home(&self, class: usize, name: &str) -> usize {
        let line = &self.entries[class].line;
        let homes = self.homes.get(name);
        line.iter()
            .find_map(|owner| homes?.get(owner).copied())
            .unwrap_or(line[line.len() - 1])
    }

    /// Report whether method `name` on `class` is replaced at runtime.
    #[must_use]
    pub fn is_replaced_method(&self, class: usize, name: &str) -> bool {
        self.replaced_methods.contains(&(class, name.to_owned()))
    }

    /// Report whether `(owner, role, name)` is a dynamic method.
    #[must_use]
    pub fn is_dynamic_method(&self, owner: usize, role: Role, name: &str) -> bool {
        role == Role::Decorated || self.is_replaced_method(owner, name)
    }

    /// Apply Python private name mangling for `class`, if applicable.
    #[must_use]
    pub fn mangled(&self, class: Option<usize>, name: &str) -> String {
        let Some(class) = class else {
            return name.to_owned();
        };
        if !name.starts_with("__") || name.ends_with("__") {
            return name.to_owned();
        }
        let stripped = self.entries[class].name.trim_start_matches('_');
        if stripped.is_empty() {
            name.to_owned()
        } else {
            format!("_{stripped}{name}")
        }
    }

    /// Report whether `class` generates `dunder` via `@dataclass` or `Enum`.
    #[must_use]
    pub fn generates(&self, class: usize, dunder: Dunder) -> bool {
        self.entries[class]
            .dataclass
            .as_ref()
            .is_some_and(|dc| dc.generates(dunder))
            || self.entries[class]
                .enumeration
                .as_ref()
                .is_some_and(|en| en.generates(dunder))
    }

    /// Return the dataclass fields of `class` in order, also those that it
    /// inherits and those that only `__init__` takes.
    #[must_use]
    pub fn described_fields(&self, class: usize) -> Vec<&DataclassField> {
        let fields = self.entries[class].fields.iter();
        fields
            .filter_map(|&(owner, position)| {
                self.entries[owner].dataclass.as_ref()?.own.get(position)
            })
            .collect()
    }

    /// Return the dataclass fields that the objects of `class` hold, in order.
    #[must_use]
    pub fn fields(&self, class: usize) -> Vec<&DataclassField> {
        let mut fields = self.described_fields(class);
        fields.retain(|field| !field.init_only);
        fields
    }

    /// Return the fields that the generated `__init__` of `class` takes, in the
    /// order of its parameters.
    #[must_use]
    pub fn field_parameters(&self, class: usize) -> Vec<&DataclassField> {
        let mut fields = self.described_fields(class);
        fields.retain(|field| field.init);
        fields.sort_by_key(|field| field.keyword_only);
        fields
    }

    /// Return the class that defines special method `dunder` on `class`, if any.
    #[must_use]
    pub fn defined(&self, class: usize, dunder: Dunder) -> Option<usize> {
        self.method_owner(class, dunder.as_str())
    }

    /// Return the defining class and function handle of special method `dunder`
    /// on `class`, if defined by a function statement.
    #[must_use]
    pub fn defined_fn(&self, class: usize, dunder: Dunder) -> Option<(usize, FunctionDefHandle)> {
        match self.lookup(class, dunder.as_str()) {
            HirLookup::Function {
                owner,
                def: Some(def),
                ..
            } => Some((owner, def)),
            _ => None,
        }
    }

    /// Return the class in `class`'s MRO that defines method `name`, if any.
    #[must_use]
    pub fn method_owner(&self, class: usize, name: &str) -> Option<usize> {
        match self.lookup(class, name) {
            HirLookup::Function {
                owner,
                role: Role::Method,
                ..
            } => Some(owner),
            _ => None,
        }
    }

    /// Look up attribute `name` on `class` along its MRO.
    #[must_use]
    pub fn lookup(&self, class: usize, name: &str) -> HirLookup {
        let order = self.entries[class].mro.as_deref().unwrap_or_default();
        self.lookup_in(class, order, name)
    }

    /// Look up attribute `name` on `class` strictly after `after` in its MRO (for `super()`).
    #[must_use]
    pub fn lookup_after(&self, class: usize, after: usize, name: &str) -> HirLookup {
        let order = self.entries[class]
            .mro
            .as_deref()
            .and_then(|order| {
                let pos = order
                    .iter()
                    .position(|&base| base == ClassBase::Class(after))?;
                Some(&order[pos + 1..])
            })
            .unwrap_or_default();
        self.lookup_in(class, order, name)
    }

    /// Look up attribute `name` on `class`'s metaclass, if it has one.
    #[must_use]
    pub fn lookup_metaclass(&self, class: usize, name: &str) -> Option<(usize, HirLookup)> {
        let meta = self.entries[class].metaclass?;
        let lookup = self.lookup(meta, name);
        (!matches!(lookup, HirLookup::Instance)).then_some((meta, lookup))
    }

    /// Return the class index defined by `handle`, if any.
    #[must_use]
    pub fn defined_by(&self, handle: ClassDefHandle) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.statement == handle)
    }

    /// Return the value expression of a class attribute if `owner` assigns it.
    #[must_use]
    pub fn class_value_expr(&self, owner: usize, name: &str) -> Option<ExprHandle> {
        self.entries[owner].members.iter().rev().find_map(|member| {
            if member.name == name
                && let HirMemberKind::Value(expr) = member.kind
            {
                Some(expr)
            } else {
                None
            }
        })
    }

    /// Return the `FunctionDefHandle` of method `name` in `owner`'s body, if any.
    #[must_use]
    pub fn method_def(&self, owner: usize, name: &str) -> Option<FunctionDefHandle> {
        self.entries[owner].members.iter().rev().find_map(|member| {
            if member.name == name
                && let HirMemberKind::Function(def, _) = member.kind
            {
                Some(def)
            } else {
                None
            }
        })
    }

    fn exception_defines(&self, builtin: &'static str, name: &str) -> bool {
        self.exception_members
            .get(builtin)
            .is_some_and(|members| members.contains(name))
    }

    fn lookup_in(&self, concrete: usize, order: &[ClassBase], name: &str) -> HirLookup {
        let mut found = None;
        for &base in order {
            let owner = match base {
                ClassBase::Class(owner) => owner,
                ClassBase::Exception(exc) if !self.exception_defines(exc, name) => continue,
                _ => break,
            };
            let bindings: Vec<_> = self.entries[owner]
                .members
                .iter()
                .filter(|member| {
                    member.name == name && !matches!(member.kind, HirMemberKind::Declaration)
                })
                .collect();
            let generated = name
                .parse::<Dunder>()
                .is_ok_and(|dunder| self.generates(owner, dunder));
            if !bindings.is_empty() || generated {
                found = Some((owner, bindings));
                break;
            }
        }
        let Some((owner, members)) = found else {
            let builtin = order.iter().find_map(|&base| match base {
                ClassBase::Exception(exc) if self.exception_defines(exc, name) => Some(exc),
                _ => None,
            });
            return match builtin {
                Some(exc) => HirLookup::Exception(exc),
                None => HirLookup::Instance,
            };
        };
        let accessor = |member: &&ClassMember| {
            matches!(
                member.kind,
                HirMemberKind::Function(_, Role::Getter | Role::Setter | Role::Deleter)
            )
        };
        let instance = self.entries[concrete].names.iter().any(|n| n == name);
        match members.as_slice() {
            [] => HirLookup::Function {
                owner,
                def: None,
                role: Role::Method,
            },
            members if members.iter().all(accessor) => HirLookup::Property { owner },
            [
                ClassMember {
                    kind: HirMemberKind::Function(def, role),
                    ..
                },
            ] => HirLookup::Function {
                owner,
                def: Some(*def),
                role: *role,
            },
            [
                ClassMember {
                    kind: HirMemberKind::Value(_),
                    ..
                },
            ] => {
                if let Some(&descriptor) = self.entries[owner].descriptors.get(name) {
                    HirLookup::Descriptor(Descriptor {
                        instance: (!descriptor.is_data() || !descriptor.has_get) && instance,
                        ..descriptor
                    })
                } else {
                    HirLookup::Value { owner, instance }
                }
            }
            _ => HirLookup::Other,
        }
    }
}
