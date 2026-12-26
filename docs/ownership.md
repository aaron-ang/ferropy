# Ownership of mutable Python values

Generated Rust preserves Python object sharing. A type proven by ty establishes
which operations are supported. It does not establish uniqueness, absence of
aliases, or a Rust lifetime.

## Runtime representations

The strict runtime's `PyList` and `PyDict` are shared `Rc<RefCell<_>>` handles.
Assigning, passing, returning, or storing a handle in another container preserves
the same object.
Rebinding a name changes that name's handle and leaves other aliases intact.
Repeated arguments may refer to the same object, including when one argument
will be mutated and another read.

Mixed binaries and Python extensions use CPython objects. Eligible local numeric
lists in mixed functions already use native storage until they escape, then
share one Python list. Storage changes must preserve the same aliasing and
observable lifetime requirements as the shared representation.

Extra strong references and delayed decrefs can change finalizers, weakrefs and
resource release even when mutations remain alias-correct. Callers and callees
must both preserve argument and temporary lifetimes.

Calls and aliases can invalidate a narrowed container-item type. The emitter
checks values when unboxing them and keeps numeric kinds tagged. A uniqueness
analysis must not treat narrowing as proof that an alias cannot mutate an item.

## Evaluation and borrow lifetimes

Evaluate a call's receiver and arguments in Python order before borrowing the
receiver's contents for mutation. Plain assignment evaluates its value before its
target's container and key. Evaluation can call code that mutates the receiver,
returns an alias, or raises an exception. No `Ref` or `RefMut` may survive across
such an evaluation unless every intervening operation, alias, call and cleanup
has a compatible effect. This is the conservative default; a longer borrow needs
an explicit proof. Runtime accessors return owned values or cloned handles,
and mutation methods acquire their borrow after their arguments are evaluated.

Iteration must preserve a live container's behavior when the body mutates it.
A Rust reference to an element cannot outlive an operation that may resize or
replace its storage. Dict and set iterators must also raise the mutation
errors that [Known differences](differences.md) describes. Borrowing for an
entire loop or function call needs separate proof.

## Conditions for ownership changes

An owned container may replace a shared handle only when the compiler proves
that no reachable alias can observe its storage or identity. The proof includes
arguments, return values, nested containers, globals, callbacks and retained
references in called code. Unknown calls preserve shared handles.

A handle may move instead of clone at its last use only if every control-flow
path proves the old binding is dead and Python object lifetimes stay unchanged.
Rebinding a name does not by itself prove that its old object is dead. Aliases
and nested containers can keep it alive.

By default, end a read borrow before the next possible mutation or call that can
expose the object. An exclusive borrow additionally requires proof that no other reference
can access the object for the entire borrow. Independent Python parameters do
not provide this proof. In particular, `extend_from(xs, xs)` must remain valid.

Keep shared handles whenever uniqueness or a borrow lifetime is uncertain and
the shared representation is correct. If no supported representation preserves
semantics, reject the construct through the strict gate. Rust borrow-checker
failures and runtime borrow panics are compiler errors, not acceptable Python
behavior. Measure storage and clone optimizations separately before adoption.

## Verified native ownership operations

Native emission records ownership operations alongside generated Rust. Each
owned read names its actual Rust local and Python source range. Typed expression
results carry an owned-value contract; native iterators additionally promise
owned items. These contracts come from emission, not from parsing Rust syntax.
Function and module bodies share this pipeline. Runtime globals and constants
keep their existing storage access rules.

A private adapter uses `syn` to read the emitted tree's lexical scopes and
control flow. Polonius checks initialization, liveness and proposed moves across
branches, short-circuit paths and loops. Unknown syntax or missing ownership
contracts retain clones. Repeated occurrences of one operation must all permit
the same rewrite. Receiver and argument uses stay live until their enclosing
operation finishes.

The emitter can move native non-`Copy` values at proven last uses, including
optional and tagged values. Native non-`Copy` parameters use shared references
when the body neither consumes nor rebinds them. Caller and callee conventions
converge through the existing signature checks, including recursive calls.
Public Rust library wrappers retain their owned interfaces. Truth tests use the
runtime's shared `Truth` protocol, so conditions do not consume or box their
operands. Tagged values and native values use the same truth rules.

These are handle and value rewrites. They do not establish unique container
contents, emit long-lived `Ref` or `RefMut` values, or change mixed-runtime
lifetimes. Datafrog supplies alias propagation for loan checks; longer borrow
intervals remain verifier tests. The standalone Polonius engine is experimental
and does not replace rustc or differential comparison with CPython.

## Execution effects

Execution analysis records possible thread creation, process creation, suspension
and unknown behavior, with the source location introducing each effect. Calls use
ty's reaching definitions. Module initialization and function bodies have separate
summaries; coroutine and generator bodies contribute effects when activated.
Callback, parameter and return-value flow preserve this distinction.
Bounded call contexts retain unknown behavior when merging would lose callback
identity.

Implicit protocols, descriptors, destruction and opaque calls retain unknown
effects wherever behavior cannot be established. Function summaries account for
unknown external inputs. Unknown effects prevent a single-threaded safety
conclusion; process creation and suspension alone do not imply thread creation.

Diagnostic policy consumes these facts separately from ownership and native
placement. Existing language gates and exported module-thread guards remain
in force. Changing a runtime's thread policy does not change the meaning of the
effect facts or establish compatible borrow lifetimes.
