"""Exercise the Python block shipped inside the example without launching runners."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import time

workflow = (Path(__file__).resolve().parents[1] / "examples/router-workflow.yml").read_text()
code = textwrap.dedent(workflow.split("python3 - <<'PY'\n")[1].split("\n          PY")[0])
mac = "minirunner-linux"
gh = "ubuntu-latest"
bs = "blacksmith-2vcpu-ubuntu-2404"
now = int(time.time())
state = dict(updated_at=now, billing_at=now, github_jobs=10, mac_label=mac, free_slots=2, overflow_label="untrusted")


def check(payload, expected, enabled="true", slots="1"):
    with tempfile.TemporaryDirectory() as directory:
        output = Path(directory) / "output"
        env = dict(MINIRUNNER_STATE=json.dumps(payload), JOB_COUNT=str(len(expected)),
                   MAC_LABEL=mac, FALLBACK_LABEL=gh, GITHUB_OUTPUT=str(output),
                   BLACKSMITH=enabled, GITHUB_SLOTS=slots)
        subprocess.run([sys.executable, "-c", code], env=env, check=True)
        result = dict(line.split("=", 1) for line in output.read_text().splitlines())
        assert result["runner"] == expected[0]
        assert json.loads(result["matrix"])["include"] == [
            {"shard": i, "runner": label} for i, label in enumerate(expected)
        ]


check(state, [mac, mac, gh, bs])
check(state, [mac, mac, gh, mac], enabled="")
check(state, [mac])
check(dict(state, free_slots=0), [bs], slots="0")
check(dict(state, free_slots=1), [mac, gh, gh, bs], slots="2")
for bad in (None, {}, dict(state, updated_at=now-301), dict(state, updated_at=now+120),
            dict(state, mac_label="other"), dict(state, free_slots=-1)):
    check(bad, [bs, bs])
for denied in (dict(state, github_jobs=0), dict(state, billing_at=now-301),
               dict(state, billing_at=now+60), dict(state, github_jobs="invalid"),
               dict(updated_at=now, mac_label=mac, free_slots=2)):
    check(denied, [mac, mac, bs, bs])
    check(denied, [mac, mac, mac, mac], enabled="")
check(dict(state, github_jobs=1), [mac, mac, gh, bs], slots="2")
print("22 routing scenarios passed")
