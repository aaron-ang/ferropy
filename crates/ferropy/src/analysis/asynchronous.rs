//! Find the calls that an `await` takes the result of at once.

use ruff_python_ast::{Expr, ExprCall};
use ty_python_semantic::ProgramEnvironment;

use super::aliases::InferredType;
use crate::analysis::Model;
use crate::rust_type::{self, RustType};

/// What a call does to an asynchronous iterator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Next,
    Send,
    Throw,
    Close,
}

/// A call of `anext` or of a method of an asynchronous generator, whose result
/// the program must await.
pub(crate) struct Operation<'e> {
    pub(crate) kind: Kind,
    pub(crate) iterator: &'e Expr,
    pub(crate) arguments: &'e [Expr],
}

/// Find the operation that `call` starts, if it is one. A call of a method of
/// an object of the program is an ordinary call.
pub(crate) fn operation<'e, 'db>(
    model: &Model<'db>,
    environment: &ProgramEnvironment<'db>,
    call: &'e ExprCall,
) -> Option<Operation<'e>> {
    let arguments = call.arguments.args.as_ref();
    if super::builtin(model, &call.func, "anext") {
        let (iterator, arguments) = arguments.split_first()?;
        return Some(Operation {
            kind: Kind::Next,
            iterator,
            arguments,
        });
    }
    let Expr::Attribute(attr) = call.func.as_ref() else {
        return None;
    };
    let kind = match attr.attr.as_str() {
        "__anext__" => Kind::Next,
        "asend" => Kind::Send,
        "athrow" => Kind::Throw,
        "aclose" => Kind::Close,
        _ => return None,
    };
    let ty = attr.value.inferred_type(model)?;
    let (receiver, _) = rust_type::async_iterable(model.db(), environment, ty)?;
    // An `AsyncIterator` has no other method.
    (receiver == RustType::AsyncGenerator || kind == Kind::Next).then_some(Operation {
        kind,
        iterator: &attr.value,
        arguments,
    })
}
