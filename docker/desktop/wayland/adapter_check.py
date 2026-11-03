#!/usr/bin/env python3
"""Drives a cua-adapter over its JSON-lines protocol and types into the fixture's text entry.

Usage: adapter_check.py <cua-adapter> <--wayland|--xtest|--uinput>

Requires the fixture window to be running and a session that the flag's backend can reach. The
check: the capabilities report the HID actuator, the entry is focused (focusing it through
AT-SPI when it is not), the keys "o" and "k" are carried out by the actuator, and the entry then
reads back the typed text. Exits non-zero, with the reason, on any deviation.
"""
import json
import subprocess
import sys
import time


class Adapter:
    def __init__(self, path, flag):
        self.proc = subprocess.Popen(
            [path, "--allow", "fixture_window.py", flag],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def call(self, method, **fields):
        self.proc.stdin.write(json.dumps({"method": method, **fields}) + "\n")
        self.proc.stdin.flush()
        reply = json.loads(self.proc.stdout.readline())
        if not reply.get("ok", True) or "error" in reply:
            raise SystemExit(f"{method} failed: {json.dumps(reply)[:400]}")
        return reply

    def observe(self):
        reply = self.call("observe")
        for container in (reply, reply.get("result", {})):
            if "observation" in container:
                return container["observation"]
        raise SystemExit("observe returned no observation: %s" % json.dumps(reply)[:300])

    def close(self):
        self.proc.stdin.close()
        self.proc.wait(timeout=10)


def offer(observation, kind, role, pred=lambda a: True):
    for action in observation["actions"]:
        if action["kind"] == kind and action["role"] == role and action.get("supported") and pred(action):
            return action
    return None


def request(observation, handle, kind, data=None, verify=None):
    action = {"kind": kind}
    if data is not None:
        action["data"] = data
    if verify is not None:
        action["verify"] = verify
    return {"session_id": observation["session_id"], "revision": observation["revision"],
            "handle": handle, "action": action}


def main():
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    adapter = Adapter(sys.argv[1], sys.argv[2])
    caps = adapter.call("capabilities")
    backend = caps.get("result", caps).get("backend", caps.get("backend"))
    if not backend or not backend.get("uinput_available"):
        raise SystemExit("the adapter does not report an HID actuator: %r" % backend)

    observation = adapter.observe()
    entry_focused = any(a["role"] == "text" and "focused" in a["states"] for a in observation["actions"])
    if not entry_focused:
        focus = offer(observation, "focus", "text")
        if focus is None:
            raise SystemExit("the entry is neither focused nor offered Focus")
        reply = adapter.call("act", request=request(observation, focus["handle"], "focus", verify="strict"))
        if reply["act"]["effect"]["verification"]["passed"] is not True:
            raise SystemExit("focusing the entry did not read back: %r" % reply["act"]["effect"])
        time.sleep(0.3)
        observation = adapter.observe()

    for key in ["o", "k"]:
        observation = adapter.observe()
        entry = offer(observation, "key", "text")
        if entry is None:
            raise SystemExit("the focused entry offers no Key action")
        reply = adapter.call("act", request=request(observation, entry["handle"], "key", {"keys": [key]}))
        mechanism = reply["act"]["effect"]["mechanism"]
        if not mechanism.startswith(("wayland:", "xtest:", "uinput:")):
            raise SystemExit("the key was not carried out by the HID actuator: %s" % mechanism)
        time.sleep(0.2)

    observation = adapter.observe()
    values = [a.get("value") for a in observation["actions"] if a["role"] == "text" and a.get("value") is not None]
    adapter.close()
    if not any(value.endswith("ok") for value in values):
        raise SystemExit("the entry does not end with the typed text; values: %r" % values)
    print("adapter_check: typed 'ok' through %s; entry value %r" % (sys.argv[2], values[0]))


if __name__ == "__main__":
    main()
