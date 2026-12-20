# Alias analysis experiment

The prototype in `crates/ferropy/src/analysis/ownership.rs` is compiled only for
compiler tests.
It does not change emitted Rust, accepted programs, or strict-gate diagnostics.
Run it with `cargo test -p ferropy --lib analysis::ownership`.

Both approaches consume the same Ruff statements and ty-derived list and integer
types. The direct approach interprets statements and scans subsequent statements
at an alias assignment. The IR approach first materializes typed operations with
source ranges, then interprets them. Both distinguish name bindings from the
source range identifying a newly allocated list. Append preserves that identity.
Rebinding changes the name's object and leaves its aliases intact.

The comparison covers the original example with bare name reads in place of
prints, a positive last-use candidate,
a later read, a nested container, an opaque call, and a branch. Both produce the
same binding identities, candidate source ranges, and unknown source ranges. The
last-use example reports one candidate. That variant reports none because
it reads `xs` before rebinding it. Handling that example with fewer clones would
need a richer representation of alias lifetimes or ownership transfers.

Tracked lists start with exact integer literals. Builtin list appends of integer
literals and bare name reads are accepted only while their list arguments retain
that provenance. Print remains unknown because a custom stdout can run arbitrary
Python. Annotated integers and opaque list values remain barriers.
Other calls are barriers. Branches and nested containers are also barriers in this
straight-line experiment. They invalidate candidate proofs and tracked bindings.
Ty supplies types but never supplies evidence that a mutable object has no aliases.

The direct version needs no additional instruction storage. The IR version stores
one operation per statement and avoids repeating type classification during later
scans. Both use the same binding state and last-use rule, with quadratic worst-case
scanning. That shared rule makes the representation comparison fair, but agreement
alone is not an independent correctness proof. Differential translation tests cover
the source behavior on every supported CPython release.

Keep direct analysis for a narrowly scoped last-use optimization. This experiment
has not demonstrated a need for a compiler-wide typed IR. Neither prototype handles
escaping references, callbacks, arbitrary expressions, or control-flow joins, so
neither is a production uniqueness proof. Additional analyses should justify a
shared representation before it enters the compiler pipeline. Continue emitting
safe Rust through rustc in either design.

No production clone elision is enabled, so generated handle-clone counts remain
unchanged. The rebinding translation retains exactly one `PyList` handle clone,
recorded by the `straight_line_rebinding` snapshot. No runtime performance gain
is claimed or inferred from candidate counts.
