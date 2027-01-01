use std::{
    collections::{HashMap, HashSet},
    mem,
    rc::Rc,
};

use anyhow::{Context, Result, anyhow};
use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use ruff_db::source;
use ruff_python_ast::{ExprRef, Identifier, PythonVersion, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::{SemanticModel, types::Type};

use super::comprehensions::Frame;
use super::expr::{Admitted, Typed};
use super::loops::Exits;
use super::scope::Local;
use super::{Crate, Unsupported, classes, finals, functions};
use crate::analysis::{
    self,
    aliases::InferredType,
    classes::Classes,
    dunder::Dunder,
    dynamic::{self, Uses},
    exceptions, managers,
    ownership::Operations,
    rebinding::Rebound,
};
use crate::diagnostics;
use crate::hir;
use crate::program::{Module, Program};
use crate::rust_type::{self, RustType, UnsupportedType};

// The tables are shared until written, since each probe for diagnostics works on
// a copy of the state.
#[derive(Clone)]
pub(super) struct Shared {
    pub(super) signatures: Rc<Vec<HashMap<String, Signature>>>,
    pub(super) constants: Rc<HashMap<(usize, String), finals::Constant>>,
    pub(super) globals: Rc<HashMap<(usize, String), (usize, RustType)>>,
    pub(super) slots: HashMap<usize, usize>,
    // The names that the entry's own code keeps in locals, in this pass.
    pub(super) unshared: Rc<HashSet<String>>,
    // Whether a global's storage or a signature widened, which changes code
    // already emitted for other modules.
    pub(super) retry: bool,
    pub(super) gated: Rc<Vec<Vec<TextRange>>>,
    // The names of functions that did not declare in a rejected program,
    // by module. Their bodies are only checked.
    pub(super) undeclared: Rc<Vec<(usize, TextRange)>>,
    // The storage of the attributes of each class's instances, by class and
    // name, each with its slot.
    pub(super) attributes: Rc<HashMap<(usize, String), (usize, RustType)>>,
    // The copies of inherited methods that code calls, by module and key.
    pub(super) inherited: Rc<HashSet<(usize, String)>>,
    // Inherited methods emitted once taking `&E{owner}` instead of one
    // `copy_key` copy per concrete subclass, keyed by `(owner, method_name)`.
    pub(super) family_methods: Rc<HashSet<(usize, String)>>,
    // The classes that code can call through a class value, which needs the
    // function that builds an object from tagged arguments.
    pub(super) constructed: HashSet<usize>,
    // The classes whose objects a call of `dict` through a value can read as
    // mappings, which needs the function that adds their entries to a dict.
    pub(super) mappings: HashSet<usize>,
    // The classes whose `__call__` a function runs, as it does once code reads
    // a value, which can hold an object, as a function.
    pub(super) called: HashSet<usize>,
    // Whether a module names something that raises `StopIteration`. Only then can a
    // program raise it, so a loop over a generator expression stores it.
    pub(super) stop_iteration: bool,
    // Whether a class defines `__next__`. Only then can a generator step an
    // iterator object, whose `__iter__` a new pass over the generator calls.
    pub(super) next_method: bool,
    // The calls that `async` functions await in place, by caller and callee,
    // each with whether it boxes the callee's future. The others form no cycle,
    // so that every future has a size.
    pub(super) awaits: Rc<HashMap<(FunctionKey, FunctionKey), bool>>,
    pub(super) kind: Crate,
}

// A function's module and its key there.
pub(super) type FunctionKey = (usize, String);

impl Shared {
    pub(super) fn new(
        program: &Program,
        classes: &Classes,
        gated: Vec<Vec<TextRange>>,
        kind: Crate,
    ) -> Self {
        Self {
            signatures: Rc::default(),
            constants: Rc::default(),
            globals: Rc::default(),
            slots: HashMap::new(),
            unshared: Rc::default(),
            retry: false,
            gated: Rc::new(gated),
            undeclared: Rc::default(),
            attributes: Rc::default(),
            inherited: Rc::default(),
            family_methods: Rc::new(classes::shared::collect(program, classes)),
            constructed: HashSet::new(),
            mappings: HashSet::new(),
            called: HashSet::new(),
            stop_iteration: program.modules.iter().any(|module| {
                exceptions::names_stop_iteration(&module.model, module.parsed.suite())
            }),
            next_method: (0..classes.entries.len())
                .any(|class| classes.defined(class, Dunder::Next).is_some()),
            awaits: Rc::default(),
            kind,
        }
    }

    pub(super) fn rejected(&self) -> bool {
        self.gated.iter().any(|ranges| !ranges.is_empty())
    }

    // The path of `id`, an item that the code of `module` declares. The entry
    // module of a program is the root of its crate.
    pub(super) fn path(&self, module: usize, id: &Ident) -> TokenStream {
        if module == 0 && self.kind == Crate::Binary {
            return quote!(crate::#id);
        }
        let module = format_ident!("m{module}");
        quote!(crate::#module::#id)
    }

    // The visibility of the items of `module` that other code can name: the
    // other modules', and the root's, which declares a library's entry module.
    pub(super) fn visibility(&self, module: usize) -> Option<TokenStream> {
        (module != 0 || self.kind.is_library()).then(|| quote!(pub(crate)))
    }
}

#[derive(Clone)]
pub(super) struct Signature {
    pub(super) module: usize,
    pub(super) name: String,
    // End of the last statement before this def that could call a function.
    pub(super) last_effect: TextSize,
    pub(super) index: usize,
    // Whether the def is in a block, which binds the name only on the paths
    // that run it.
    pub(super) block: bool,
    // The values a nested function reads from the functions around it,
    // which every call passes first.
    pub(super) captures: Vec<Capture>,
    pub(super) params: Vec<RustType>,
    // The type that each parameter's annotation gives it. `params` widens it
    // to hold a `bool` that a default or a call passes for an `int`.
    // `Admitted` tells the values that the annotation admits, if its type does not.
    pub(super) annotated: Vec<(RustType, Option<Admitted>)>,
    pub(super) borrowed: Vec<bool>,
    // The name of each parameter and how a call passes it, which captures
    // lack.
    pub(super) names: Vec<Option<(String, Kind)>>,
    // The `cls` of a class method, which takes no Rust argument.
    pub(super) class_parameter: Option<(String, Kind)>,
    pub(super) defaults: Vec<Option<Fallback>>,
    pub(super) returns: RustType,
    // A library wrapper or another wide body can call this function with
    // an argument outside the narrow signature.
    pub(super) needs_wide: bool,
    // Whether code reads the function as a value.
    pub(super) stored: bool,
    // The coroutines that calls of an `async` function make, whose result is
    // `returns`.
    pub(super) coroutine: Option<Coroutine>,
}

// What a call of an `async` function needs to know of its coroutine.
#[derive(Clone)]
pub(super) struct Coroutine {
    pub(super) name: String,
    pub(super) resists_exit: bool,
}

// The `await` whose operand is the call being emitted.
#[derive(Clone, Copy)]
pub(super) struct Awaiting {
    // The type of the result of the `await`.
    pub(super) result: RustType,
    // Whether the body of the called function runs in place, so that the call
    // gives that result and not a coroutine.
    pub(super) in_place: bool,
}

impl Coroutine {
    // The coroutine of `def`, which is declared under `key`.
    pub(super) fn of(def: &StmtFunctionDef, key: &str) -> Option<Self> {
        // A call of one that yields makes no coroutine.
        (def.is_async && !analysis::yields(def)).then(|| Self {
            name: classes::original(key).to_owned(),
            resists_exit: analysis::resists_exit(def),
        })
    }
}

impl Signature {
    // How a call passes the parameter at `index`, or `None` for a capture.
    pub(super) fn kind(&self, index: usize) -> Option<Kind> {
        self.names[index].as_ref().map(|&(_, kind)| kind)
    }

    // Report whether a call of the method on its object alone lacks an argument.
    pub(super) fn needs_arguments(&self) -> bool {
        (1..self.params.len()).any(|index| {
            self.defaults[index].is_none()
                && !matches!(self.kind(index), Some(Kind::Variadic | Kind::Keywords))
        })
    }
}

// How a call can pass a parameter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    PositionalOnly,
    Positional,
    KeywordOnly,
    // `*args`, which holds the other positional arguments.
    Variadic,
    // `**kwargs`, which holds the other keyword arguments.
    Keywords,
}

// A value that a nested function reads from a function around it.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Capture {
    // The local that holds the value in the function that binds it.
    pub(super) local: String,
    // A name for the value that no other value shares, under which a
    // function that only passes it on binds it.
    pub(super) id: String,
    // Whether the function or one nested in it reads the value by name,
    // which binds it under `local`.
    pub(super) direct: bool,
    // Whether the function that binds the value keeps it in a cell, since
    // it may change or be unbound when this function reads it.
    pub(super) cell: bool,
}

// The value a call passes for a parameter it gives no argument.
#[derive(Clone)]
pub(super) enum Fallback {
    // A literal constant or a new empty container, which evaluates to an equal
    // value every time.
    Constant(Typed),
    // The value the def evaluated, which it stores in the module state that
    // this key names.
    Stored(String),
    // The value a nested function's def evaluated, which it stores in the
    // local that this key names. The function captures it too.
    Captured(String),
    // What the function in the module state that this key names returns, which
    // each call that needs the default calls.
    Called(String),
}

impl Signature {
    pub(super) fn id(&self) -> Ident {
        format_ident!("f{}", self.index)
    }

    // The index of the parameter a keyword argument binds.
    pub(super) fn keyword(&self, arg: &str) -> Option<usize> {
        self.names.iter().position(|name| {
            name.as_ref().is_some_and(|(name, kind)| {
                name == arg && matches!(kind, Kind::Positional | Kind::KeywordOnly)
            })
        })
    }

    // The parameter of a kind that the function has at most once.
    pub(super) fn variadic(&self, kind: Kind) -> Option<usize> {
        self.names
            .iter()
            .position(|name| name.as_ref().is_some_and(|&(_, found)| found == kind))
    }

    // The kind of the parameter at `index` when it collects arguments.
    pub(super) fn collects(&self, index: usize) -> Option<Kind> {
        match self.names[index] {
            Some((_, kind @ (Kind::Variadic | Kind::Keywords))) => Some(kind),
            _ => None,
        }
    }

    // The type that an argument for the parameter at `index` takes, which is a
    // tagged value where the parameter collects it.
    pub(super) fn taken(&self, index: usize) -> RustType {
        match self.collects(index) {
            Some(_) => RustType::Value,
            None => self.params[index],
        }
    }

    // The index after the last parameter that takes a positional argument.
    pub(super) fn positions(&self) -> usize {
        self.names
            .iter()
            .rposition(|name| matches!(name, Some((_, Kind::PositionalOnly | Kind::Positional))))
            .map_or(self.captures.len(), |last| last + 1)
    }

    pub(super) fn path(&self, shared: &Shared, from: usize, wide: bool) -> TokenStream {
        self.item(
            shared,
            from,
            &if wide {
                functions::wide_id(self)
            } else {
                self.id()
            },
        )
    }

    // The path of the function's item `id` from another module.
    pub(super) fn item(&self, shared: &Shared, from: usize, id: &Ident) -> TokenStream {
        if from == self.module {
            quote!(#id)
        } else {
            shared.path(self.module, id)
        }
    }
}

pub(super) struct Emitter<'a, 'db> {
    pub(super) program: &'a Program<'db>,
    pub(super) module: usize,
    pub(super) model: SemanticModel<'db>,
    pub(super) shared: &'a mut Shared,
    pub(super) classes: &'a Classes<'a, 'db>,
    // The class of the objects that the method being emitted runs for, which
    // `Self` means there.
    pub(super) class: Option<usize>,
    // The class whose body holds the code being emitted. A class can inherit
    // the method from it.
    pub(super) defining: Option<usize>,
    // The class whose own statements are being emitted.
    pub(super) class_body: Option<usize>,
    // The `cls` of the function being emitted, if it is a class method. It has no Rust parameter: it reads as the class being emitted.
    pub(super) class_parameter: Option<Identifier>,
    // The expressions whose class value the code around them only compares,
    // tests or names, so that no call reaches the class through it.
    pub(super) uncalled: Rc<HashSet<TextRange>>,
    // The types that the values of type `Any` must have where code uses them.
    pub(super) dynamic: Rc<Uses<'db>>,
    pub(super) functions: Rc<HashMap<String, Signature>>,
    // The keys of the functions defined in the function being emitted and
    // in the functions around it, by name, including those that did not
    // declare.
    pub(super) nested: HashMap<String, String>,
    // The names of the functions defined in the function being emitted,
    // which a call finds bound only on the paths that ran the def.
    pub(super) defined: HashSet<String>,
    pub(super) returns: Option<RustType>,
    // Whether an `await` runs the innermost call being emitted in place.
    pub(super) awaiting: Option<Awaiting>,
    // The function whose signature the scope's parameters follow, while
    // they can still widen.
    pub(super) function: Option<String>,
    pub(super) wide_body: bool,
    pub(super) locals: HashMap<String, Local>,
    pub(super) ownership: Operations,
    // The locals (parameters and assignment-expression targets) of the
    // lambdas whose bodies are being emitted, each with the number of
    // comprehensions around its lambda. A lambda local shadows every binding
    // of its name except a nearer comprehension's.
    pub(super) lambda_locals: Vec<(String, usize)>,
    pub(super) widened: HashMap<String, RustType>,
    // The variables of the scope that a stored generator reads at their
    // current value. A function keeps them in cells.
    pub(super) cells: HashSet<String>,
    // The number of stored generators whose steps are being emitted, which
    // run after their scope goes on.
    pub(super) generating: usize,
    // Whether a `yield` belongs to an asynchronous generator, whose `await`
    // expressions suspend its body too.
    pub(super) produces: bool,
    pub(super) retry: bool,
    pub(super) bound: HashSet<String>,
    pub(super) output: TokenStream,
    pub(super) loop_depth: usize,
    // The exceptions that the `except` clauses around the code caught,
    // innermost last, each with whether a `raise` raises it again.
    pub(super) caught: Vec<(Ident, bool)>,
    // The number of `try` statements in the scope so far, which numbers
    // their labels.
    pub(super) tries: usize,
    // The names that assignment expressions in the statement being emitted
    // bind, whose values an operand read earlier must not share.
    pub(super) rebinding: HashSet<String>,
    // Where the exits of the innermost loop go.
    pub(super) exits: Exits,
    // The comprehensions being emitted, innermost last.
    pub(super) comprehensions: Vec<Frame>,
    // The comprehension variables that a stored generator reads after their
    // comprehension goes on, each by where the comprehension first binds it,
    // with the type that its cell holds.
    pub(super) shared_targets: HashMap<TextRange, RustType>,
    // The number of comprehensions around the innermost stored generator, whose
    // variables may change before the generator reads them.
    pub(super) stored_depth: usize,
    pub(super) rejected: Vec<Unsupported>,
    // Statements in a rejected program that the emitter failed on without a
    // rejection, so their units fall back.
    pub(super) silenced: Vec<TextRange>,
    // Names that rejected statements assign, until another assignment
    // binds them. Operations of them take ty's type and emit a placeholder.
    pub(super) poisoned: HashSet<String>,
    // Names that the module binds before it runs any code that could call
    // its functions.
    pub(super) early: Rc<HashSet<String>>,
    // Module-level names that a function rebinds.
    pub(super) rebound: Rc<HashSet<String>>,
    // Names that the function being emitted declares `global`.
    pub(super) declared: HashSet<String>,
    pub(super) early_modules: Rc<HashMap<String, Vec<String>>>,
}

impl<'a, 'db> Emitter<'a, 'db> {
    pub(super) fn new(
        program: &'a Program<'db>,
        module: usize,
        classes: &'a Classes<'a, 'db>,
        shared: &'a mut Shared,
        functions: HashMap<String, Signature>,
    ) -> Self {
        let Module { model, parsed, .. } = &program.modules[module];
        let rebound = Rebound::new(model, parsed);
        Self {
            program,
            module,
            model: SemanticModel::new(model.db(), model.program_file()),
            shared,
            classes,
            class: None,
            defining: None,
            class_body: None,
            class_parameter: None,
            uncalled: Rc::default(),
            dynamic: Rc::new(dynamic::uses(program, classes, module)),
            functions: Rc::new(functions),
            nested: HashMap::new(),
            defined: HashSet::new(),
            returns: None,
            awaiting: None,
            function: None,
            wide_body: false,
            locals: HashMap::new(),
            ownership: Operations::default(),
            lambda_locals: Vec::new(),
            widened: HashMap::new(),
            cells: HashSet::new(),
            generating: 0,
            produces: false,
            retry: false,
            bound: HashSet::new(),
            output: TokenStream::new(),
            loop_depth: 0,
            caught: Vec::new(),
            tries: 0,
            rebinding: HashSet::new(),
            exits: Exits::default(),
            comprehensions: Vec::new(),
            shared_targets: HashMap::new(),
            stored_depth: 0,
            rejected: Vec::new(),
            silenced: Vec::new(),
            poisoned: HashSet::new(),
            early: Rc::default(),
            rebound: Rc::new(rebound.globals().map(str::to_owned).collect()),
            declared: HashSet::new(),
            early_modules: Rc::default(),
        }
    }
}

impl<'db> Emitter<'_, 'db> {
    pub(super) fn resolve(&self) -> hir::resolve::Context<'_, 'db> {
        hir::resolve::Context {
            program: self.program,
            module: self.module,
            model: &self.model,
            classes: self.classes,
            class: self.class,
            defining: self.defining,
        }
    }

    pub(super) fn location(&self, offset: TextSize) -> String {
        let position = diagnostics::position(self.model.db(), self.model.file(), offset);
        format!("{}:{position}", self.program.modules[self.module].path)
    }

    pub(super) fn python(&self) -> PythonVersion {
        let db = self.model.db();
        self.model.program_file().program(db).python_version(db)
    }

    pub(super) fn python_type<'e>(&self, expr: impl Into<ExprRef<'e>>) -> String {
        expr.into().inferred_type(&self.model).map_or_else(
            || "unknown".to_owned(),
            |ty| {
                ty.display(self.model.db(), &self.model.program_environment())
                    .to_string()
            },
        )
    }

    pub(super) fn push(&mut self, statement: TokenStream) {
        self.output.extend(statement);
    }

    pub(super) fn capture(
        &mut self,
        emit: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<TokenStream> {
        let outer = mem::take(&mut self.output);
        let result = emit(self);
        let block = mem::replace(&mut self.output, outer);
        result.map(|()| block)
    }

    pub(super) fn ty(&self, node: &(impl InferredType + Ranged)) -> Result<RustType> {
        let ty = node
            .inferred_type(&self.model)
            .ok_or_else(|| anyhow!("{}: missing type", self.location(node.start())))?;
        if managers::opaque_type(&self.model, ty) && self.exit_parameter(node.range()) {
            return Ok(RustType::Exception.optional());
        }
        self.rust_type(ty)
            .with_context(|| self.location(node.start()))
    }

    // Report whether `range` is a parameter that holds the exception of an
    // `__exit__` method in place of its class or traceback: its annotation, or a
    // read of it in the method.
    fn exit_parameter(&self, range: TextRange) -> bool {
        let Some(class) = self.defining.or(self.class) else {
            return false;
        };
        let class = &self.classes.entries[class];
        if class.module != self.module {
            return false;
        }
        let exit = class.statement.body.iter().find_map(|statement| {
            statement
                .as_function_def_stmt()
                .filter(|def| def.name.parse::<Dunder>().is_ok_and(Dunder::exits))
                .filter(|def| def.range().contains_range(range))
        });
        let Some(exit) = exit else {
            return false;
        };
        let source = source::source_text(self.model.db(), self.model.file());
        exit.parameters
            .iter_non_variadic_params()
            .filter_map(|param| Some((param.name(), param.annotation()?)))
            .filter(|(_, annotation)| managers::opaque_annotation(&self.model, annotation))
            .any(|(name, annotation)| {
                annotation.range() == range || name.as_str() == &source[range]
            })
    }

    pub(super) fn rust_type(&self, ty: Type<'db>) -> Result<RustType, UnsupportedType> {
        let classes = self.program.classes.scope(self.defining.or(self.class));
        let environment = self.model.program_environment();
        rust_type::to_rust_type(self.model.db(), &environment, classes, ty)
    }

    pub(super) fn is_shared_method(
        &self,
        owner: usize,
        name: &str,
        role: analysis::classes::Role,
    ) -> bool {
        role == analysis::classes::Role::Method
            && self
                .shared
                .family_methods
                .contains(&(owner, name.to_owned()))
    }
}
