# Resolved effect analysis experiment

The compiler's test-only `analysis::effects` graph separates possible thread
creation, process creation, coroutine suspension and unknown behavior. It does
not extend native support or change strict-gate diagnostics. Run model tests with
`cargo test -p ferropy --lib analysis::effects` and source-summary checks with
`cargo test -p ferropy --test codegen effects::`.

Nodes represent first-party module initializers and top-level functions. Ruff
supplies syntax and source ranges. Ty definition identities connect local calls,
including aliases and shadowed names; Program resolves first-party imports.
Fixed-point union propagates effects through call cycles and preserves their
original module and range. Known local callback arguments contribute possible
effects. Unresolved calls, callbacks, extensions and external module initialization
retain unknown effects. This is context insensitive: callbacks can contribute
when never invoked, and constructing a coroutine contributes the body's possible
effects without proving it will be awaited.

The graph consumes existing typed syntax. Effect propagation needs a call graph
and finite sets, not another statement IR. Shared type and source-location evidence
is useful, while alias and effect analyses do not yet justify a compiler-wide IR.

Summaries match ty's vendored standard-library declaration identities, never user
module or function spelling. A local `ThreadPoolExecutor` contributes no thread
effect merely because of its name. Resolved executor submissions do. Summaries
describe possible behavior, not guaranteed worker startup on every call:

| Resolved operation | Possible effects |
| --- | --- |
| `_thread.start_new_thread`, `_thread.start_joinable_thread` | Thread, callback effects |
| `threading.Thread.start` | Thread, unknown retained callback |
| Thread pool `submit` or `map` | Thread, callback effects |
| Process pool `submit` or `map` | Process and thread, callback effects |
| `asyncio.to_thread` | Thread, callback effects |
| Default event-loop DNS and `run_in_executor` | Thread, unknown executor or loop |
| `await asyncio.sleep(...)` | Suspend |

An aliased executor bound method loses its receiver identity through ty's current
public definition API. The prototype retains thread, process and unknown effects
in that case. Unknown receivers, subclasses, custom loops, decorators and dynamic
expressions remain conservative. Suspension alone introduces no thread effect.
Unknown remains explicit alongside known effects. A report containing unknowns
never establishes single-threaded execution.

`tests/fixtures/effect_summaries.py` inspects every supported installed CPython
release. It verifies `Thread.start` uses `_start_new_thread` on 3.11–3.12 and
`_start_joinable_thread` on 3.13–3.15. It verifies default executor paths for
`to_thread` and DNS, the absence of that path in `sleep`, pool submission worker
startup, and process-pool management-thread and process starts. These checks never
start workers and cannot establish arbitrary extension behavior. Revisit summary
evidence when supporting another release.

The production strict gate keeps rejecting unsupported thread, process and async
APIs. This experiment emits no new safety diagnostic and admits no new programs.
Production integration needs complete handling of implicit protocol calls,
descriptors, implicit destruction, deferred callbacks and dynamic module state,
shared diagnostics and
regression tests. Recorded unresolved-call ranges identify where future diagnostics
would explain missing evidence. CPython fallback retains its existing support
policy. A host can invoke sequential library code concurrently, so export
restrictions and ownership contracts still apply. Even an empty prototype report
is not a production safety proof: implicit destruction and protocol callbacks
require complete lifetime and dispatch modeling.
