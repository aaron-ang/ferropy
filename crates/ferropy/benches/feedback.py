import argparse
import hashlib
import json
import math
import os
import platform
import resource
import selectors
import shutil
import signal
import statistics
import subprocess
import sys
import time
from pathlib import Path

PROGRAMS = {
    "small": {
        "app.py": "def compute(x: int) -> int:\n    return x * x + MAGIC\n\nprint(compute(7))\n",
    },
    "containers": {
        "app.py": """def compute(n: int) -> int:
    xs: list[int] = []
    for i in range(n):
        xs.append(i * i)
    total = MAGIC
    for x in xs:
        total += x
    return total

print(compute(100))
""",
    },
    "modules": {
        "app.py": "from helper import compute\n\nprint(compute(7))\n",
        "helper.py": "def compute(x: int) -> int:\n    return x * x + MAGIC\n",
    },
}

CONFIGURATIONS = {
    "stable-release": ("stable", False, ""),
    "stable-dev": ("stable", True, ""),
    "nightly-llvm": (None, True, ""),
    "nightly-cranelift": (None, True, "-Zcodegen-backend=cranelift"),
}

WRAPPER = """#!/usr/bin/env python3
import json, os, subprocess, sys, time
kind = os.path.basename(sys.argv[0])
command = ['rustup', 'run', os.environ['FEEDBACK_TOOLCHAIN'], 'cargo'] if kind == 'cargo' else ['cc']
start = time.monotonic()
result = subprocess.run(command + sys.argv[1:], stdout=subprocess.PIPE)
event = dict(kind=kind, start=start, end=time.monotonic())
if kind == 'cargo':
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get('reason') == 'compiler-artifact' and 'bin' in message['target']['kind'] and message.get('executable'):
            event['executable'] = message['executable']
sys.stdout.buffer.write(result.stdout)
with open(os.environ['FEEDBACK_TRACE'], 'a') as trace:
    trace.write(json.dumps(event) + '\\n')
sys.exit(result.returncode)
"""


def cpu_usage():
    usage = resource.getrusage(resource.RUSAGE_SELF)
    children = resource.getrusage(resource.RUSAGE_CHILDREN)
    own = usage.ru_utime + usage.ru_stime + children.ru_utime + children.ru_stime
    proc = Path("/proc/stat")
    if not proc.is_file():
        return None, own
    counters = [int(value) for value in proc.read_text().splitlines()[0].split()[1:9]]
    active = sum(counters) - counters[3] - counters[4]
    return active / os.sysconf("SC_CLK_TCK"), own


def first_output(command, environment, stderr, timeout):
    start = time.monotonic()
    child = subprocess.Popen(
        command,
        env=environment,
        stdout=subprocess.PIPE,
        stderr=stderr,
        start_new_session=True,
    )
    chunks = []
    printed = None
    try:
        with selectors.DefaultSelector() as selector:
            selector.register(child.stdout, selectors.EVENT_READ)
            while selector.get_map():
                remaining = timeout - (time.monotonic() - start)
                if remaining <= 0:
                    raise subprocess.TimeoutExpired(command, timeout)
                events = selector.select(remaining)
                if not events:
                    raise subprocess.TimeoutExpired(command, timeout)
                for key, _ in events:
                    chunk = os.read(key.fd, 65536)
                    if chunk:
                        if printed is None:
                            printed = time.monotonic()
                        chunks.append(chunk)
                    else:
                        selector.unregister(key.fileobj)
        child.wait(timeout=max(0, timeout - (time.monotonic() - start)))
    except BaseException:
        try:
            os.killpg(child.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        child.communicate()
        raise
    if child.returncode:
        raise RuntimeError(
            f"{command} exited with {child.returncode}; see {stderr.name}"
        )
    return start, printed or time.monotonic(), b"".join(chunks).decode()


def main():
    parser = argparse.ArgumentParser(
        description="Measure prebuilt Ferropy CLI feedback loops on Unix."
    )
    parser.add_argument("--ferropy", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument(
        "--nightly",
        required=True,
        help="Pinned nightly with the Cranelift component installed",
    )
    parser.add_argument("--python", default=sys.executable)
    parser.add_argument("--samples", type=int, default=10)
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--timeout", type=float, default=600)
    parser.add_argument("--program", action="append", choices=PROGRAMS)
    parser.add_argument("--configuration", action="append", choices=CONFIGURATIONS)
    args = parser.parse_args()
    if (
        os.name != "posix"
        or min(args.samples, args.jobs, args.timeout) <= 0
        or not math.isfinite(args.timeout)
    ):
        parser.error("Unix and positive samples, jobs and timeout are required")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    binary = output / "ferropy"
    shutil.copy2(args.ferropy, binary)
    wrappers = output / "wrappers"
    wrappers.mkdir()
    for name in ["cargo", "linker"]:
        path = wrappers / name
        path.write_text(WRAPPER)
        path.chmod(0o755)
    toolchains = {
        name: subprocess.check_output(["rustc", f"+{name}", "-vV"], text=True)
        for name in ["stable", args.nightly]
    }
    host = next(
        line.removeprefix("host: ")
        for line in toolchains["stable"].splitlines()
        if line.startswith("host: ")
    )
    python = subprocess.check_output(
        [
            args.python,
            "-c",
            "import sys; print(f'{sys.version_info.major}.{sys.version_info.minor}')",
        ],
        text=True,
    ).strip()
    with binary.open("rb") as source:
        binary_hash = hashlib.file_digest(source, "sha256").hexdigest()
    metadata = {
        "platform": {
            "system": platform.system(),
            "release": platform.release(),
            "machine": platform.machine(),
        },
        "sampling": "cyclic backend order within each program/phase/round",
        "offline": args.offline,
        "started_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "cpus": os.cpu_count(),
        "toolchains": toolchains,
        "python": python,
        "samples": args.samples,
        "jobs": args.jobs,
        "binary_sha256": binary_hash,
    }
    (output / "metadata.json").write_text(json.dumps(metadata, indent=2) + "\n")
    rows = []
    for name in args.program or PROGRAMS:
        configurations = list(dict.fromkeys(args.configuration or CONFIGURATIONS))
        for phase, count in [
            ("cold", 1),
            ("unchanged", args.samples),
            ("edit", args.samples),
        ]:
            for sample in range(count):
                offset = sample % len(configurations)
                for configuration in configurations[offset:] + configurations[:offset]:
                    toolchain, debug, flags = CONFIGURATIONS[configuration]
                    case = output / name / configuration
                    case.mkdir(parents=True, exist_ok=True)
                    trace = case / f"{phase}-{sample}.trace.jsonl"
                    environment = {
                        name: value
                        for name, value in os.environ.items()
                        if not name.startswith("CARGO_PROFILE_")
                    }
                    environment.pop("CARGO_BUILD_TARGET", None)
                    environment.pop("CARGO_ENCODED_RUSTFLAGS", None)
                    environment.pop("RUSTC", None)
                    environment.pop("RUSTC_WRAPPER", None)
                    environment.pop("RUSTC_WORKSPACE_WRAPPER", None)
                    environment.update(
                        CARGO=str(wrappers / "cargo"),
                        CARGO_TARGET_DIR=str(case / "target"),
                        RUSTUP_TOOLCHAIN=toolchain or args.nightly,
                        RUSTFLAGS=flags,
                        CARGO_BUILD_JOBS=str(args.jobs),
                        CARGO_PROFILE_DEV_DEBUG="0",
                        CARGO_NET_OFFLINE=str(args.offline).lower(),
                        FEEDBACK_TOOLCHAIN=toolchain or args.nightly,
                        FEEDBACK_TRACE=str(trace),
                    )
                    environment[
                        f"CARGO_TARGET_{host.upper().replace('-', '_')}_LINKER"
                    ] = str(wrappers / "linker")
                    for filename, source in PROGRAMS[name].items():
                        (case / filename).write_text(
                            source.replace(
                                "MAGIC", str(sample + 2 if phase == "edit" else 1)
                            )
                        )
                    oracle = os.environ | {
                        "PYTHONPYCACHEPREFIX": str(case / "oracle-cache")
                    }
                    expected = subprocess.check_output(
                        [args.python, "-B", str(case / "app.py")], env=oracle, text=True
                    )
                    trace.write_text("")
                    command = [
                        str(binary),
                        "run",
                        "--strict",
                        "--python-version",
                        python,
                    ]
                    if debug:
                        command.append("--debug")
                    command.append(str(case / "app.py"))
                    with (case / f"{phase}-{sample}.stderr").open("w") as stderr:
                        before_host, before_own = cpu_usage()
                        start, printed, actual = first_output(
                            command, environment, stderr, args.timeout
                        )
                    after_host, after_own = cpu_usage()
                    host_cpu = (
                        after_host - before_host if after_host is not None else None
                    )
                    own_cpu = after_own - before_own
                    if actual != expected:
                        raise RuntimeError(
                            f"{name}/{configuration}/{phase}/{sample}: {actual!r} != {expected!r}"
                        )
                    events = [
                        json.loads(line) for line in trace.read_text().splitlines()
                    ]
                    cargo = [event for event in events if event["kind"] == "cargo"]
                    rows.append(
                        {
                            "program": name,
                            "configuration": configuration,
                            "phase": phase,
                            "sample": sample,
                            "first_output": printed - start,
                            "host_cpu_seconds": host_cpu,
                            "own_cpu_seconds": own_cpu,
                            "other_cpu_seconds": max(0, host_cpu - own_cpu)
                            if host_cpu is not None
                            else None,
                            "pre_cargo": cargo[0]["start"] - start,
                            "cargo": sum(
                                event["end"] - event["start"] for event in cargo
                            ),
                            "link_cumulative": sum(
                                event["end"] - event["start"]
                                for event in events
                                if event["kind"] == "linker"
                            ),
                            "post_cargo": printed - cargo[-1]["end"],
                        }
                    )
                    with (output / "samples.jsonl").open("a") as samples:
                        samples.write(json.dumps(rows[-1]) + "\n")
                    print(
                        name,
                        configuration,
                        phase,
                        sample,
                        f"{printed - start:.3f}s",
                        flush=True,
                    )
    for name in args.program or PROGRAMS:
        entries = []
        for configuration in dict.fromkeys(args.configuration or CONFIGURATIONS):
            case = output / name / configuration
            trace = case / f"edit-{args.samples - 1}.trace.jsonl"
            events = [json.loads(line) for line in trace.read_text().splitlines()]
            executable = next(
                event["executable"] for event in events if event["kind"] == "cargo"
            )
            expected = subprocess.check_output(
                [args.python, "-B", str(case / "app.py")],
                env=os.environ | {"PYTHONPYCACHEPREFIX": str(case / "oracle-cache")},
                text=True,
            )
            entries.append((configuration, case, executable, expected))
        for sample in range(args.samples):
            offset = sample % len(entries)
            for configuration, case, executable, expected in (
                entries[offset:] + entries[:offset]
            ):
                before_host, before_own = cpu_usage()
                with (case / "execution.stderr").open("w") as stderr:
                    start, printed, actual = first_output(
                        [executable], None, stderr, args.timeout
                    )
                after_host, after_own = cpu_usage()
                if actual != expected:
                    raise RuntimeError(f"direct execution mismatch: {executable}")
                host_cpu = after_host - before_host if after_host is not None else None
                own_cpu = after_own - before_own
                row = {
                    "program": name,
                    "configuration": configuration,
                    "sample": sample,
                    "first_output": printed - start,
                    "host_cpu_seconds": host_cpu,
                    "own_cpu_seconds": own_cpu,
                    "other_cpu_seconds": max(0, host_cpu - own_cpu)
                    if host_cpu is not None
                    else None,
                }
                with (output / "execution.jsonl").open("a") as execution:
                    execution.write(json.dumps(row) + "\n")
    with (output / "summary.tsv").open("w") as summary:
        summary.write("program\tconfiguration\tphase\tn\tmedian\tp95\n")
        for name, configuration, phase in dict.fromkeys(
            (row["program"], row["configuration"], row["phase"]) for row in rows
        ):
            values = sorted(
                row["first_output"]
                for row in rows
                if (row["program"], row["configuration"], row["phase"])
                == (name, configuration, phase)
            )
            summary.write(
                f"{name}\t{configuration}\t{phase}\t{len(values)}\t{statistics.median(values):.6f}\t{values[math.ceil(0.95 * len(values)) - 1]:.6f}\n"
            )


if __name__ == "__main__":
    main()
