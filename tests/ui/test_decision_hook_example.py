"""The example hook of the decision hooks guide (docs/decision-hooks.md, section 4), run as
the guide says against a server with the rollout schedules plugin on: only the plugin sets
a flag for all devices."""
import json
import pathlib
import re
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.request

import pytest

from conftest import turn_on_schedules
from server import Server

GUIDE = pathlib.Path(__file__).resolve().parents[2] / "docs/decision-hooks.md"


def example():
    """The guide's Python block that is the hook."""
    blocks = re.findall(r"```python\n(.*?)```", GUIDE.read_text(), flags=re.DOTALL)
    hooks = [block for block in blocks if 'PLUGIN = "rollout-schedules"' in block]
    assert len(hooks) == 1, "the guide has no one example hook"
    return hooks[0]


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


@pytest.fixture
def hooked(tmp_path, component):
    """A server that allows a hook over http, the plugin on, and the example registered with
    the rule deny and running."""
    server = Server(tmp_path, sign_in=False, tables="[decision_hooks]\nallow_http = true\n")
    turn_on_schedules(server, component)
    server.api("POST", "/v1/flags", {"name": "new-ui"})
    server.api("POST", "/v1/groups", {"name": "lab"})
    port = free_port()
    url = f"http://127.0.0.1:{port}/"
    secret = server.api("POST", "/v1/decision-hooks", {"url": url, "timeout_ms": 5000, "on_no_answer": "deny"})["secret"]
    script = tmp_path / "hook.py"
    script.write_text(example())
    hook = subprocess.Popen([sys.executable, "-I", str(script)], env={"HOOK_SECRET": secret, "PORT": str(port)})
    hung = time.monotonic() + 60
    while True:
        with socket.socket() as attempt:
            if attempt.connect_ex(("127.0.0.1", port)) == 0:
                break
        assert hook.poll() is None and time.monotonic() < hung, "the example does not listen"
        # pause: the example says nothing once it listens.
        time.sleep(0.05)
    yield server, url
    hook.terminate()
    hook.wait()
    server.close()


def refusal(call):
    with pytest.raises(urllib.error.HTTPError) as refused:
        call()
    return refused.value.code, json.loads(refused.value.read())["error"]


def test_only_the_rollout_schedules_plugin_sets_a_flag_for_all_devices(hooked):
    server, url = hooked
    # A person's setting for all devices is refused, with the hook's reason.
    status, said = refusal(lambda: server.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "on"}))
    assert status == 403
    assert "new-ui reaches all devices only through a rollout schedule" in said, said
    status, _ = refusal(lambda: server.api("PUT", "/v1/flags/new-ui/settings/all", {"value": "10%"}))
    assert status == 403
    # A group's setting goes through.
    server.api("PUT", "/v1/flags/new-ui/settings/groups/lab", {"value": "on"})

    # The plugin's steps go through, a schedule template's too.
    schedule_template = {"name": "standard", "steps": [{"percent": 25, "wait_seconds": 3600}], "confirmed_percent": 90}
    server.api("POST", "/v1/plugins/rollout-schedules/actions/schedule-template-create", schedule_template)
    created = server.api("POST", "/v1/plugins/rollout-schedules/actions/create", {"flag": "new-ui", "schedule_template": "standard"})
    assert (created["state"], created["percent"]) == ("running", 25)
    flag = next(each for each in server.api("GET", "/v1/flags")["flags"] if each["name"] == "new-ui")
    assert flag["settings"]["all_devices"] == "25%"

    # A question that IoF did not sign is not answered.
    forged = urllib.request.Request(
        url,
        method="POST",
        data=b'{"type":"flag.setting_set","data":{}}',
        headers={"webhook-id": "dec_0", "webhook-timestamp": str(int(time.time())), "webhook-signature": "v1,AAAA"},
    )
    with pytest.raises(urllib.error.HTTPError) as unsigned:
        urllib.request.urlopen(forged, timeout=5)
    assert unsigned.value.code == 401
