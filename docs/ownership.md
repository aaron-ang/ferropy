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
must both preserve argument and temporary lifetimes. Current mixed boundaries
have unresolved lifetime cases, including parameter finalization; these rules
define the required behavior for closing them.

Calls and aliases can invalidate a narrowed container-item type. The emitter
checks values when unboxing them and keeps numeric kinds tagged. A uniqueness
analysis must not treat narrowing as proof that an alias cannot mutate an item.

## Evaluation and borrow lifetimes

Evaluate a call's receiver and arguments in Python order before borrowing the
receiver's contents for mutation. Plain assignment evaluates its value before its
target's container and key. Evaluation can call code that mutates the receiver,
returns an alias, or raises an exception. No `Ref` or `RefMut` may survive across
such an evaluation. Runtime accessors return owned values or cloned handles,
and mutation methods acquire their borrow after their arguments are evaluated.

Iteration must preserve a live container's behavior when the body mutates it.
A Rust reference to an element cannot outlive an operation that may resize or
replace its storage. Dictionary iterators must also preserve Python's mutation
errors. Borrowing for an entire loop or function call needs separate proof.

## Conditions for ownership changes

An owned container may replace a shared handle only when the compiler proves
that no reachable alias can observe its storage or identity. The proof includes
arguments, return values, nested containers, globals, callbacks and retained
references in called code. Unknown calls preserve shared handles.

A handle may move instead of clone at its last use only if every control-flow
path proves the old binding is dead and Python object lifetimes stay unchanged.
Rebinding a name does not by itself prove that its old object is dead. Aliases
and nested containers can keep it alive.

A read borrow ends before the next possible mutation or call that can expose the
object. An exclusive borrow additionally requires proof that no other reference
can access the object for the entire borrow. Independent Python parameters do
not provide this proof. In particular, `extend_from(xs, xs)` must remain valid.

Keep shared handles whenever uniqueness or a borrow lifetime is uncertain and
the shared representation is correct. If no supported representation preserves
semantics, reject the construct through the strict gate. Rust borrow-checker
failures and runtime borrow panics are compiler errors, not acceptable Python
behavior. Measure storage and clone optimizations separately before adoption.
