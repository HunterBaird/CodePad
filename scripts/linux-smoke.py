import json
import os
from pathlib import Path
import pty
import select
import signal
import sys
import tempfile
import time


def exercise(executable, scenario):
    with tempfile.TemporaryDirectory(prefix="codepad-linux-smoke-") as temporary:
        root = Path(temporary)
        app = root / "app.py"
        app.write_text("""import os, sys, time
assert all(stream.isatty() for stream in (sys.stdin, sys.stdout, sys.stderr))
assert os.environ['CODEPAD_SMOKE_VALUE'] == 'value with spaces'
sys.stderr.write('Visible prompt: '); sys.stderr.flush()
if sys.argv[1] == 'input':
    assert input() == 'hello'
    print('input-received')
else:
    time.sleep(30)
""")
        (root / "run.json").write_text(json.dumps({
            "executable": sys.executable, "args": [str(app), scenario],
            "folder": str(root), "environment": {"CODEPAD_SMOKE_VALUE": "value with spaces"},
        }))
        pid, terminal = pty.fork()
        if pid == 0:
            os.execv(executable, [executable, "--codepad-session", str(root)])
        transcript = b""
        acted = False
        reaped = False
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                if select.select([terminal], [], [], 0.1)[0]:
                    try:
                        transcript += os.read(terminal, 4096)
                    except OSError:
                        break
                if b"Visible prompt: " in transcript and not acted:
                    if scenario == "input":
                        os.write(terminal, b"hello\n")
                    elif scenario == "ctrl-c":
                        os.write(terminal, b"\x03")
                    else:
                        (root / "stop").write_text("stop")
                    acted = True
                ended, _ = os.waitpid(pid, os.WNOHANG)
                if ended:
                    reaped = True
                    break
            assert acted, f"Interactive prompt was hidden: {transcript!r}"
            result = json.loads((root / "report.json").read_text())
            assert result["status"] == ("finished" if scenario == "input" else "stopped"), result
            if scenario == "input":
                assert b"input-received" in transcript, transcript
            print(f"PASS {scenario}: real console streams, prompt, environment, {result['status']}")
        finally:
            if not reaped:
                try:
                    os.kill(pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
                os.waitpid(pid, 0)
            os.close(terminal)


if __name__ == "__main__":
    executable = str(Path(sys.argv[1]).resolve())
    for scenario in ("input", "ctrl-c", "stop"):
        exercise(executable, scenario)
