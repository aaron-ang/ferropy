//! Place each operation of a native body in its function's code, so that an
//! exception it raises gets the traceback entry that `CPython` gives it.
//!
//! An entry names an instruction, whose positions give the line and the
//! columns that a traceback shows. `CPython`'s compiler gives an operation's
//! instruction the positions of the node it compiles, but which node, and
//! which instruction runs the operation, differ between releases. So the
//! emitter lists candidates for each operation, a node's positions and the
//! names of the instructions that may run it, and the build picks the first
//! that names an instruction of the code that the release compiles.

use proc_macro2::TokenStream;
use quote::quote;
use ruff_db::source;
use ruff_python_ast::ExprAttribute;
use ruff_text_size::{Ranged as _, TextRange, TextSize};

use super::function::Emitter;

/// `a op b` and `a op= b`, and a subscript from 3.14.
pub(super) const BINARY: &[&str] = &["BINARY_OP"];
/// `-a` and `~a`, and `+a`, which runs as an intrinsic.
pub(super) const UNARY: &[&str] = &["UNARY_NEGATIVE", "UNARY_INVERT", "CALL_INTRINSIC_1"];
/// `not a` as a value.
pub(super) const NOT: &[&str] = &["UNARY_NOT", "TO_BOOL"];
/// A test of a value's truth from 3.13, before the jump that it decides.
const TO_BOOL: &[&str] = &["TO_BOOL"];
/// A jump that tests a value's truth itself, before 3.13.
const JUMP: &[&str] = &["POP_JUMP_IF_FALSE", "POP_JUMP_IF_TRUE"];
/// A comparison, which also tests its result's truth in a condition from
/// 3.13.
pub(super) const COMPARE: &[&str] = &["COMPARE_OP", "CONTAINS_OP"];
pub(super) const CALL: &[&str] = &["CALL", "CALL_KW"];
pub(super) const LOAD_ATTR: &[&str] = &["LOAD_ATTR"];
pub(super) const STORE_ATTR: &[&str] = &["STORE_ATTR"];
pub(super) const SUBSCRIPT: &[&str] = &["BINARY_SUBSCR", "BINARY_SLICE", "BINARY_OP"];
pub(super) const STORE_SUBSCRIPT: &[&str] = &["STORE_SUBSCR", "STORE_SLICE"];
pub(super) const SLICE: &[&str] = &["BUILD_SLICE"];
pub(super) const GLOBAL: &[&str] = &["LOAD_GLOBAL"];
/// A free variable, such as a method's `__class__` or a type parameter.
const DEREF: &[&str] = &["LOAD_DEREF"];
/// The attribute of `super()` or `super(class, instance)`, which also runs
/// the call.
pub(super) const SUPER_ATTR: &[&str] = &["LOAD_SUPER_ATTR"];
/// A local that may be unbound.
pub(super) const LOCAL: &[&str] = &["LOAD_FAST_CHECK"];
pub(super) const CONSTANT: &[&str] = &["LOAD_CONST", "RETURN_CONST"];
/// A list, tuple or set display, which may be a constant or extend an
/// empty one with a constant.
pub(super) const DISPLAY: &[&str] = &[
    "BUILD_LIST",
    "BUILD_TUPLE",
    "BUILD_SET",
    "LIST_EXTEND",
    "SET_UPDATE",
    "LOAD_CONST",
];
pub(super) const DICT: &[&str] = &["BUILD_MAP", "BUILD_CONST_KEY_MAP", "MAP_ADD", "DICT_UPDATE"];
/// The conversion of a replacement field: `!s`, `!r` or `!a`.
pub(super) const CONVERT: &[&str] = &["CONVERT_VALUE", "FORMAT_VALUE"];
/// The formatting of a replacement field.
pub(super) const FORMAT: &[&str] = &["FORMAT_SIMPLE", "FORMAT_WITH_SPEC", "FORMAT_VALUE"];
/// The joining of an f-string's parts.
pub(super) const JOIN: &[&str] = &["BUILD_STRING"];
pub(super) const ITER: &[&str] = &["GET_ITER"];
pub(super) const NEXT: &[&str] = &["FOR_ITER"];
/// An assignment to several targets.
pub(super) const UNPACK: &[&str] = &["UNPACK_SEQUENCE", "UNPACK_EX"];
pub(super) const RAISE: &[&str] = &["RAISE_VARARGS"];
pub(super) const MATCH: &[&str] = &["CHECK_EXC_MATCH", "CHECK_EG_MATCH"];
pub(super) const ENTER: &[&str] = &["BEFORE_WITH", "LOAD_SPECIAL", "CALL"];
pub(super) const EXIT_NORMAL: &[&str] = &["CALL"];
pub(super) const EXIT_ERROR: &[&str] = &["WITH_EXCEPT_START", "CALL"];
pub(super) const JUMP_BACK: &[&str] = &["JUMP_BACKWARD"];

/// Where the build finds an operation in its function's code: the first of
/// `candidates` that names an instruction, or else the instruction whose
/// positions most closely enclose `fallback`'s. An operation that only
/// fails when memory runs out, such as building a tuple of arguments, may
/// have no instruction of its own.
#[derive(Clone, Debug)]
pub(crate) struct Site {
    pub(crate) candidates: Vec<Candidate>,
    pub(crate) fallback: Span,
    /// What the operation loads by an index, if it does.
    pub(crate) operand: Option<Operand>,
}

/// What an operation loads by an index that only its code tells.
#[derive(Clone, Debug)]
pub(crate) enum Operand {
    /// A constant, by its index in `co_consts`.
    Constant(ConstantUse),
    /// The free variable named, by its index in `co_freevars`.
    Free(String),
}

#[derive(Clone, Debug)]
pub(crate) enum ConstantUse {
    Value,
    List,
    Set,
    DictKeys(usize),
    Text(String),
}

/// A way to find an operation's instruction.
#[derive(Clone, Debug)]
pub(crate) enum Candidate {
    /// The `nth` instruction, in the code's order, at `span` and named one
    /// of `family`.
    At {
        span: Span,
        family: &'static [&'static str],
        nth: usize,
    },
    /// The last `JUMP_BACKWARD` on a line from `first` to `last`: where a
    /// loop whose header starts on `first` and whose body ends on `last`
    /// jumps back. Its positions are its test's or its body's last
    /// instruction's, depending on the release.
    BackEdge { first: u32, last: u32 },
}

/// Positions as `co_positions` gives them: lines from 1, and columns in
/// bytes of UTF-8 from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) line: u32,
    pub(crate) column: u32,
    pub(crate) end_line: u32,
    pub(crate) end_column: u32,
}

/// An operation's site, as the index that `Frame::at` takes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Check(usize);

impl Check {
    /// `result`, a `PyResult`, with its error placed at the site, and `?`.
    pub(super) fn on(self, result: &TokenStream) -> TokenStream {
        let index = self.0;
        quote!(frame.at(#result, #index)?)
    }

    /// The site's index, for runtime calls that place errors themselves.
    pub(super) fn index(self) -> usize {
        self.0
    }
}

impl Emitter<'_, '_> {
    pub(super) fn constant_site(&mut self, range: TextRange, usage: ConstantUse) -> Check {
        let site = self.site(range, CONSTANT);
        self.sites[site.index()].operand = Some(Operand::Constant(usage));
        site
    }

    /// The site of the read at `range` of the free variable `name`.
    pub(super) fn free_site(&mut self, name: &str, range: TextRange) -> Check {
        let site = self.site(range, DEREF);
        self.sites[site.index()].operand = Some(Operand::Free(name.to_owned()));
        site
    }

    /// The site of the first instruction at `range` named one of `family`.
    pub(super) fn site(&mut self, range: TextRange, family: &'static [&'static str]) -> Check {
        self.site_nth(range, family, 0)
    }

    /// The site of the `nth` instruction at `range` named one of `family`.
    pub(super) fn site_nth(
        &mut self,
        range: TextRange,
        family: &'static [&'static str],
        nth: usize,
    ) -> Check {
        let span = self.span(range);
        self.site_of(vec![Candidate::At { span, family, nth }], range)
    }

    /// The site of the `nth` test of a value's truth at `range`. From 3.13
    /// `TO_BOOL` tests it, before the jump at the same positions.
    pub(super) fn truth_site(&mut self, range: TextRange, nth: usize) -> Check {
        let span = self.span(range);
        let candidates = [TO_BOOL, JUMP]
            .into_iter()
            .map(|family| Candidate::At { span, family, nth })
            .collect();
        self.site_of(candidates, range)
    }

    /// The site of the first of `candidates` that names an instruction.
    pub(super) fn site_of(&mut self, candidates: Vec<Candidate>, fallback: TextRange) -> Check {
        let fallback = self.span(fallback);
        self.sites.push(Site {
            candidates,
            fallback,
            operand: None,
        });
        Check(self.sites.len() - 1)
    }

    /// The site of an instruction at `range` that `attribute`, the node it
    /// compiles or the callee it calls, places: from 3.12, an attribute
    /// whose name ends on a later line than `range` starts moves the start
    /// to the name, as `update_start_location_to_match_attr` does.
    pub(super) fn attribute_site(
        &mut self,
        range: TextRange,
        attribute: &ExprAttribute,
        family: &'static [&'static str],
    ) -> Check {
        let span = self.span(range);
        let mut candidates = vec![Candidate::At {
            span,
            family,
            nth: 0,
        }];
        let end = self.span(attribute.range());
        if span.line != end.end_line {
            // The name's length in characters, as `PyUnicode_GET_LENGTH`
            // counts it, from the end column in bytes.
            let length = u32::try_from(attribute.attr.as_str().chars().count()).unwrap_or(u32::MAX);
            let line = end.end_line;
            let column = end.end_column.saturating_sub(length);
            let end_line = span.end_line.max(line);
            let end_column = if line == end_line {
                span.end_column.max(column)
            } else {
                span.end_column
            };
            candidates.push(Candidate::At {
                span: Span {
                    line,
                    column,
                    end_line,
                    end_column,
                },
                family,
                nth: 0,
            });
        }
        self.site_of(candidates, range)
    }

    /// The site of where the loop at `range`, whose body ends at `body_end`,
    /// jumps back.
    pub(super) fn back_edge_site(&mut self, range: TextRange, body_end: TextSize) -> Check {
        let first = self.span(range).line;
        let last = self.span(TextRange::empty(body_end)).line;
        self.site_of(vec![Candidate::BackEdge { first, last }], range)
    }

    /// `range`'s positions, as `CPython` gives them.
    pub(super) fn span(&self, range: TextRange) -> Span {
        let db = self.model.db();
        let file = self.model.file();
        let text = source::source_text(db, file);
        let index = source::line_index(db, file);
        let position = |offset: TextSize| {
            let line = index.line_index(offset);
            let start = index.line_start(line, &text);
            let mut column = u32::from(offset - start);
            // The tokenizer drops a byte order mark before it counts columns.
            if line.get() == 1 && text.starts_with('\u{FEFF}') {
                column = column.saturating_sub(3);
            }
            (u32::try_from(line.get()).unwrap_or(u32::MAX), column)
        };
        let (line, column) = position(range.start());
        let (end_line, end_column) = position(range.end());
        Span {
            line,
            column,
            end_line,
            end_column,
        }
    }
}
