import os
import signal
import subprocess
import sys
from pathlib import Path


def interrupt(command, signum):
    process = subprocess.Popen(
        command,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        start_new_session=True,
        text=True,
    )
    try:
        executable = Path(process.stdout.readline().strip())
        assert executable.is_file()
        os.killpg(process.pid, signum)
        process.communicate(timeout=30)
        return process.returncode, executable
    finally:
        if process.poll() is None:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()


ferropy, release = sys.argv[1:]
for signum in [signal.SIGINT, signal.SIGQUIT]:
    expected, _ = interrupt([sys.executable, "program.py"], signum)
    actual, executable = interrupt(
        [
            ferropy,
            "run",
            "--debug",
            "--backend",
            "source",
            "--python-version",
            release,
            "program.py",
        ],
        signum,
    )
    shell_status = lambda code: 128 - code if code < 0 else code
    assert shell_status(actual) == shell_status(expected), (signum, actual, expected)
    assert not executable.parent.exists(), executable

result = subprocess.run(
    [
        ferropy,
        "run",
        "--debug",
        "--backend",
        "source",
        "--python-version",
        release,
        "program.py",
        "--",
        "terminate",
    ],
    capture_output=True,
    text=True,
    timeout=60,
)
assert result.returncode == -signal.SIGTERM, result
assert not Path(result.stdout.strip()).parent.exists(), result.stdout

print("verified")
