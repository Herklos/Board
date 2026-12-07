#!/usr/bin/env python3
"""Loopback-only OpenCode fixture, launched by Rust tests in a disposable cwd."""

import base64
import errno
import hashlib
import json
import os
import pathlib
import queue
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Lock

if sys.platform.startswith("linux"):
    # On Linux the kernel reports the interpreter as the process name for a
    # script run through a shebang line. The runner identifies OpenCode by that
    # name, so present the fixture under the name of the script that was run,
    # as macOS does.
    try:
        import ctypes

        ctypes.CDLL(None).prctl(15, os.path.basename(sys.argv[0]).encode()[:15], 0, 0, 0)
    except (OSError, AttributeError):
        pass


if sys.argv[1:] == ["--version"]:
    print("1.19.6")
    sys.exit(0)
assert sys.argv[1:4] == ["serve", "--hostname", "127.0.0.1"]
assert sys.argv[4] == "--port"
root = pathlib.Path.cwd()
case = json.loads((root / "case.json").read_text())
if case.get("exclusive_fixture"):
    import fcntl
    server_lock = (root / "server.lock").open("a")
    fcntl.flock(server_lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
token = os.environ["HBOARD_TOKEN"]
assert hashlib.sha256(token.encode()).hexdigest() == case["digest"]
assert token not in " ".join(sys.argv)
assert os.environ["HBOARD_URL"] == "http://127.0.0.1:1"
password = os.environ["OPENCODE_SERVER_PASSWORD"]
assert len(bytes.fromhex(password)) == 32
assert password not in " ".join(sys.argv)
config = json.loads(pathlib.Path(os.environ["OPENCODE_CONFIG"]).read_text())
permission = config["permission"]
assert list(permission)[0] == "*" and permission["*"] == "deny"
assert "hboard_*" not in permission and "ask" not in permission.values()
assert permission["hboard_join"] == "allow" and permission["hboard_claim_next"] == "allow"
expected_env = {
    "HBOARD_TOKEN": "{env:HBOARD_TOKEN}", "HBOARD_URL": "{env:HBOARD_URL}"
}
assert os.environ.get("HBOARD_DOMAINS") == case.get("domains")
if "domains" in case:
    expected_env["HBOARD_DOMAINS"] = "{env:HBOARD_DOMAINS}"
assert config["mcp"]["hboard"]["environment"] == expected_env
assert token not in json.dumps(config) and password not in json.dumps(config)
auth = "Basic " + base64.b64encode(f"opencode:{password}".encode()).decode()
events = []
events_lock = Lock()
stored = root / "session.json"
session = {"title": "HBoard runner session", "id": "ses_fake"}
pending = []
first_health = True


def record(label):
    with (root / "requests").open("a") as out:
        print(label, file=out)


def publish(event):
    with events_lock:
        for subscriber in events:
            subscriber.put(event)


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def result(self, value=None, status=200):
        body = b"" if value is None else json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def authorized(self):
        if self.headers.get("Authorization") == auth:
            return True
        self.result(status=401)
        return False

    def do_GET(self):
        global first_health
        if self.path == "/global/health":
            with events_lock:
                if first_health:
                    launch_marker("start-health", time.time_ns())
                    first_health = False
        if self.path == "/global/health" and self.headers.get("Authorization") is None:
            if case.get("check_state"):
                body = (root / ".hboard/runner/opencode.instance.alpha.builder.json").read_text()
                assert password not in body and token not in body
            self.result(status=200 if case.get("no_health_auth") else 401)
            return
        if not self.authorized():
            return
        record(self.path)
        if self.path == "/global/health":
            self.result({"healthy": True, "version": case.get("version", "1.19.6")})
        elif self.path == "/config":
            self.result({})
        elif self.path == "/mcp":
            self.result({"hboard": {"status": case.get("mcp", "connected")}})
        elif self.path == "/session":
            self.result([session] if stored.exists() else [])
        elif self.path == "/session/status":
            self.result({"ses_fake": {"type": "busy"}} if case.get("busy") else {})
        elif self.path == "/session/ses_fake":
            self.result(session)
        elif self.path == "/session/ses_fake/message":
            info = (
                {"role": "user"} if case.get("unfinished")
                else {"role": "assistant", "time": {"completed": 1}}
            )
            parts = []
            if case.get("tokens"):
                info.update(id="msg_fake", tokens={"input": 3, "output": 1})
                parts.append({"type": "step-finish", "tokens": {"input": 3, "output": 1},
                              "cost": 1000000})
                if (root / "second-step").exists():
                    parts.append({"type": "step-finish",
                                  "tokens": {"input": 3, "output": 1, "reasoning": 1,
                                             "cache": {"read": 1}},
                                  "cost": 0.25})
            self.result([{"info": info, "parts": parts}])
        elif self.path == "/permission":
            if case.get("slow_observation"):
                time.sleep(5)
            self.result(list(pending))
        elif self.path == "/event":
            subscriber = queue.Queue()
            with events_lock:
                events.append(subscriber)
            try:
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                self.emit("server.connected", {})
                while True:
                    event = subscriber.get(timeout=10)
                    if event == "eof":
                        break
                    self.emit(event, {"sessionID": "ses_fake"})
            except (BrokenPipeError, ConnectionResetError, queue.Empty):
                pass
            finally:
                with events_lock:
                    events.remove(subscriber)
        else:
            self.result(status=404)

    def emit(self, name, properties):
        event = json.dumps({"type": name, "properties": properties})
        self.wfile.write(f"data: {event}\r\n\r\n".encode())
        self.wfile.flush()

    def do_POST(self):
        if not self.authorized():
            return
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        record(self.path)
        if self.path == "/session":
            assert json.loads(body)["title"] == session["title"]
            assert not stored.exists(), "must not create a duplicate"
            record("create_session")
            stored.write_text(json.dumps(session))
            self.result(session)
        elif self.path == "/session/ses_fake/prompt_async":
            assert json.loads(body) == {
                "parts": [{"type": "text", "text": "Join and work the queue."}]
            }
            assert token.encode() not in body
            mode = case.get("events", "session.idle")
            if mode == "permission.asked":
                pending.append({"id": "per_fake"})
            if mode != "silent":
                publish(mode)
            self.result(status=case.get("prompt_status", 204))
        elif self.path == "/permission/per_fake/reply":
            assert json.loads(body) == {"reply": "reject"}
            pending.clear()
            publish("session.idle")
            self.result(True)
        elif self.path == "/session/ses_fake/abort":
            publish("session.idle")
            self.result(True)
        else:
            self.result(status=404)


def launch_marker(name, value):
    try:
        (root / name).write_text(str(value))
    except OSError:
        pass  # Diagnostics must not change the fixture's response or exit status.


def bind_server(port):
    # Receiving a port proves the parent's reservation succeeded on a fresh launch.
    launch_marker("start-port", port)
    try:
        return ThreadingHTTPServer(("127.0.0.1", port), Fixture)
    except OSError as error:
        category = "AddrInUse" if error.errno == errno.EADDRINUSE else "Other"
        # The launcher discards stderr. Capture only this fixed-size message.
        try:
            with (root / "start-bind-stderr").open("w") as stderr:
                print(category, file=stderr)
        except OSError:
            pass
        print(category, file=sys.stderr)
        raise


bind_server(int(sys.argv[5])).serve_forever()
