"""Exercise the actual workflow client against a temporary worker hook directory."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap

root = Path(__file__).resolve().parents[1]
mac = "minirunner-linux"
gh = "ubuntu-latest"
bs = "blacksmith-2vcpu-ubuntu-2404"


def check(code, count, local, github, external, expected, hosted=gh):
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp)
        output = folder / "output"
        reply = dict(local=local, github=github, external=external, hosted=hosted, count=count)
        (folder / "allocation.json").write_text(json.dumps(reply))
        result = subprocess.run(
            [sys.executable, "-c", code.replace("/opt/minirunner", tmp)],
            env=dict(MAC_LABEL=mac, JOB_COUNT=str(count), GITHUB_OUTPUT=str(output)),
            capture_output=True, text=True, timeout=5)
        if expected is None:
            assert result.returncode and not output.exists(), result
            return
        assert result.returncode == 0, result.stderr
        assert (folder / "route-request").read_text() == str(count)
        values = dict(line.split("=", 1) for line in output.read_text().splitlines())
        assert values["runner"] == expected[0]
        assert json.loads(values["matrix"])["include"] == [
            {"shard": i, "runner": label} for i, label in enumerate(expected)
        ]


workflow = (root / "examples/local-allocator.yml").read_text()
code = textwrap.dedent(workflow.split("python3 - <<'PY'\n")[1].split("\n          PY")[0])
check(code, 6, 2, 3, 1, [mac, mac, gh, gh, gh, bs])
check(code, 4, 1, 1, 1, [mac, gh, bs, mac])
check(code, 3, 0, 0, 0, [mac] * 3)
check(code, 2, 0, 0, 2, [bs, bs])
check(code, 2, 0, 2, 0, [gh, gh])
check(code, 1, 0, 1, 0, None, "untrusted")
check(code, 1, 1, 1, 0, None)
check(code, 1, -1, 0, 1, None)
check(code, 257, 1, 0, 0, None)
check(code, 0, 0, 0, 0, None)
print("10 local allocator scenarios passed")

shared = (root / ".github/workflows/route.yml").read_text()
standalone = (root / "examples/router-workflow.yml").read_text()
assert shared.split("\njobs:\n")[1].replace('${{ inputs.job_count }}', '"1"') == (
    standalone.split("\njobs:\n")[1].split("  build:\n")[0])
assert 'runs-on: ubuntu-slim' in shared
assert 'allocate:' not in shared and 'runs-on: minirunner-linux' not in shared
script = textwrap.dedent(shared.split("script: |\n")[1])
subprocess.run(["node", str(root / "scripts/test-slim.cjs")], input=script,
               text=True, timeout=10, check=True)

auto = (root / ".github/workflows/choose-runner.yml").read_text()
assert "if: github.event.repository.private" in auto
assert "vars.MINIRUNNER_CAPACITY" in auto
assert "secrets." not in auto and "actions/checkout" not in auto
subprocess.run(["node", str(root / "scripts/test-auto.cjs")],
               input=textwrap.dedent(auto.split("script: |\n")[1]),
               text=True, timeout=10, check=True)
