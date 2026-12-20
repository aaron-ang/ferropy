# Build feedback

Use stable Rust and LLVM by default. For a program that compiles entirely to
Rust, `ferropy run --debug app.py` avoids release optimization while editing.
Cranelift remains an experiment for strict development binaries.

The [benchmark harness](../crates/ferropy/benches/feedback.py) measures a small
function, list construction and traversal, and a project whose function lives
in an imported module. It copies a prebuilt CLI before starting, so compiling
Ferropy itself and another build replacing that CLI do not affect the samples.
Each backend and program has its own Cargo target directory.

## Reproduce

Install a pinned nightly and its backend separately from stable:

```sh
rustup toolchain install nightly-2026-12-17 --profile minimal
rustup component add rustc-codegen-cranelift-preview --toolchain nightly-2026-12-17
```

Build the CLI once, then run the harness with an output directory that does not
exist. The offline option requires the generated runtime's dependencies to
already be in Cargo's registry cache.

```sh
cargo build --locked -p ferropy --bin ferropy
python3.14 crates/ferropy/benches/feedback.py \
  --ferropy target/debug/ferropy \
  --nightly nightly-2026-12-17 \
  --python python3.14 \
  --samples 20 \
  --offline \
  --output /tmp/ferropy-feedback
```

The four configurations are stable release, stable development, nightly LLVM
development, and nightly Cranelift development. Development builds disable debug
information, and every configuration uses two Cargo jobs. The CLI's own profile
is determined by the supplied binary; its hash and both Rust compiler versions
are recorded in `metadata.json`.

The first invocation for each target is artifact-cold, with the registry and OS
file cache already available. It is one observation, not a reliable cold-build
ranking. Unchanged runs and edits rotate the backend order each round. Each edit
changes one function's result. CPython checks every output without writing
bytecode caches, including imports whose size and integer modification time
could otherwise hide an edit.

`samples.jsonl` records invocation-to-first-byte time, pre-Cargo work, Cargo wall
time, cumulative linker duration, and the interval from Cargo completion to first
output. Pre-Cargo work includes analysis, emission, package preparation and
Cargo-wrapper startup. This proxy does not isolate analysis alone. Cargo includes
linking; linker durations can overlap and must not be added to Cargo time or
treated as an exclusive wall-time phase. The last
interval includes wrapper completion, Cargo JSON processing, process startup and
execution. The measured CLI returned Cargo's artifact path directly; executable
publication and copying are outside these measurements. Per-sample traces and
stderr are retained.

`execution.jsonl` separately measures process startup and first output from the
compiled binaries. These programs do little runtime work, so those samples
mostly measure startup. Their backend order also rotates each round.

On Linux, samples record aggregate active CPU time and the benchmark process
tree's CPU time. Their difference estimates other activity, with scheduler tick
rounding. Inspect it alongside the running jobs before interpreting timings.
Interleaving reduces drift; it cannot remove contention from competing builds.
The summary uses the median and nearest-rank p95 with explicit sample counts.

## Measurements

Measured on 2026-12-20 UTC, with other build jobs idle, on ARM64 Linux
6.17.0-1026-nvidia with 20 logical CPUs. The prebuilt development CLI used
optimized compiler dependencies. Stable was Rust 1.100.0; the pinned nightly
was 1.102.0-nightly. CPU affinity was not pinned. The aggregate counter
difference estimated activity outside the recorded process tree at about 0.66
CPU cores on average: 3.3% of the 20-core capacity, or about one third of observed
active CPU time. That includes kernel work and scheduler rounding. This is a
small shared-host experiment, not an exclusive-machine performance guarantee.

All times below are instrumented: the Python Cargo/linker wrappers add common
startup and JSON-processing overhead. No wrapper overhead was subtracted.
The contended pilot measurements are excluded.

Times are seconds. Each warm cell is median / nearest-rank p95, with 20 samples.
The cold column contains one artifact-cold observation per configuration.

| Program | Configuration | Cold (n=1) | Unchanged (n=20) | One-function edit (n=20) |
| --- | --- | ---: | ---: | ---: |
| Small | Stable release | 5.331 | 0.066 / 0.077 | 0.254 / 0.269 |
| Small | Stable dev | 2.990 | 0.064 / 0.074 | 0.233 / 0.256 |
| Small | Nightly LLVM | 3.173 | 0.066 / 0.076 | 0.246 / 0.257 |
| Small | Nightly Cranelift | 3.367 | 0.067 / 0.079 | 0.227 / 0.249 |
| Lists | Stable release | 5.526 | 0.071 / 0.086 | 0.310 / 0.348 |
| Lists | Stable dev | 3.262 | 0.070 / 0.089 | 0.244 / 0.276 |
| Lists | Nightly LLVM | 3.473 | 0.067 / 0.089 | 0.243 / 0.282 |
| Lists | Nightly Cranelift | 3.207 | 0.070 / 0.080 | 0.240 / 0.256 |
| Modules | Stable release | 6.466 | 0.068 / 0.076 | 0.257 / 0.280 |
| Modules | Stable dev | 3.625 | 0.069 / 0.077 | 0.246 / 0.263 |
| Modules | Nightly LLVM | 3.940 | 0.068 / 0.078 | 0.252 / 0.258 |
| Modules | Nightly Cranelift | 3.504 | 0.068 / 0.080 | 0.244 / 0.257 |

Cranelift reduced the median edit time by roughly 3–19 ms (1–8%) relative to
the same nightly with LLVM. This does not justify a new default or a portable
speedup claim. Stable development builds avoid nightly and captured most of
the improvement over release builds for these inputs. Unchanged runs showed
no useful backend difference.

The warm-edit breakdown below reports independent medians in milliseconds.
Linking is nested inside Cargo time; the columns must not be summed as separate
phases. Direct execution includes process startup and has 20 interleaved samples
per row.

| Program | Configuration | Pre-Cargo | Cargo wall | Link cumulative | Post-Cargo | Direct first output |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Small | Stable release | 36.9 | 206.8 | 63.6 | 7.8 | 0.67 |
| Small | Stable dev | 37.1 | 184.7 | 99.4 | 8.1 | 0.90 |
| Small | Nightly LLVM | 38.4 | 191.1 | 101.0 | 7.8 | 1.03 |
| Small | Nightly Cranelift | 37.0 | 182.2 | 94.4 | 8.2 | 0.74 |
| Lists | Stable release | 42.9 | 259.6 | 62.9 | 7.7 | 0.69 |
| Lists | Stable dev | 41.7 | 195.3 | 104.0 | 7.6 | 1.11 |
| Lists | Nightly LLVM | 40.7 | 190.7 | 104.6 | 7.8 | 0.77 |
| Lists | Nightly Cranelift | 37.9 | 192.9 | 99.5 | 7.7 | 1.19 |
| Modules | Stable release | 43.1 | 205.7 | 66.7 | 7.9 | 0.79 |
| Modules | Stable dev | 43.5 | 194.9 | 104.4 | 8.2 | 0.78 |
| Modules | Nightly LLVM | 43.4 | 197.1 | 103.8 | 8.2 | 1.05 |
| Modules | Nightly Cranelift | 42.9 | 191.6 | 97.7 | 8.0 | 1.05 |

Retained Cargo logs show that warm edits rebuilt only the program crate.
The runtime and registry dependencies stayed fresh. Development linking took
about 94–105 ms, roughly half of Cargo wall time. A code-generation backend
cannot remove the other startup, analysis and linking costs.

The frozen CLI SHA-256 was
`328d66a40656aba391eaaff65dc77d7f56ffb03e2cdf4563204f795fd5533708`.

For an opt-in strict-binary experiment with the pinned backend:

```sh
RUSTUP_TOOLCHAIN=nightly-2026-12-17 \
RUSTFLAGS="-Zcodegen-backend=cranelift" \
CARGO_TARGET_DIR=/tmp/ferropy-cranelift \
ferropy run --strict --debug app.py
```

## Correctness and backend limits

The prebuilt CLI passed 100 comparisons against CPython across Python 3.11–3.15:
the three programs on all four configurations, plus division-by-zero and
out-of-range indexing on all configurations. Successful output, exit status and
the final exception message matched.

Both backends rejected the same conflicting vector borrow with `E0502`.
Changing the backend retains rustc's type and borrow checking; it changes machine
code generation. This does not establish equivalent support for every runtime
feature.

On the pinned ARM64 nightly, a Rust panic probe with a drop guard and
`catch_unwind` printed `dropped` and `caught true` under LLVM. The Cranelift preview
exited with status 101 without either line, including with `-C panic=unwind`.
Explicit `panic=abort` terminated both versions. This preview also emitted
`fp-armv8` target-feature ABI warnings against the prebuilt standard library.
These findings concern that toolchain, rather than every Cranelift build.

The CPython bridge depends on catching Rust panics before returning through C.
Do not infer bridge compatibility from successful strict-binary compilation.
Upstream describes unwinding as experimental and unavailable on Windows and
macOS; enabling it requires building an appropriately configured backend.
[Cranelift backend support](https://github.com/rust-lang/rustc_codegen_cranelift#platform-support),
[unwinding tracking issue](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1567).

Upstream distributes the preview on Linux and macOS for x86-64 and ARM64, and on
x86-64 Windows. Windows ARM64 is unsupported. Only ARM64 Linux was executed for
this experiment; the other platforms need their own correctness and timing runs.
