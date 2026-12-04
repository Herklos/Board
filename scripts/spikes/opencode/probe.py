#!/usr/bin/env python3
"""Exercise OpenCode against a loopback-only scripted provider and temporary HBoard."""
import argparse
import base64
import contextlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import socket
import subprocess
import tempfile
import threading
import time
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode
from urllib.request import Request, urlopen

REPO = Path(__file__).resolve().parents[3]
MODEL = {"providerID": "fixture", "modelID": "spike"}
TOOL_ARGS = {
    "join": {"harness": "opencode", "model": "claude-sonnet-4", "team": "implementation", "role": "builder"},
}


def http(base, method, path, headers=None, body=None, timeout=120):
    headers = dict(headers or {})
    payload = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        payload = json.dumps(body).encode()
    return urlopen(Request(base + path, payload, headers, method=method), timeout=timeout)


def data(response):
    with response:
        payload = response.read()
        return json.loads(payload) if payload else None


def wait_for(get, seconds=120):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        result = get()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError("condition did not occur before deadline")


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        messages = body["messages"]
        names = [entry["function"]["name"] for entry in body.get("tools", [])]
        self.server.names.update(names)
        latest_user = next(message["content"] for message in reversed(messages) if message["role"] == "user")
        latest_user = json.dumps(latest_user)
        if "PL87_HOLD" in latest_user:
            self.server.holding.set()
            self.server.release.wait(120)
        result = {"content": "Fixture complete"}
        finish = "stop"
        if "PL87_MCP" in latest_user:
            replies = [m["content"] for m in messages if m["role"] == "tool"]
            suffix = "join" if not replies else "claim_next"
            if len(replies) == 2:
                self.server.claim_returned_step = bool(re.search(r'"step_id"\s*:\s*"[^"]+"', replies[-1]))
            if len(replies) < 2:
                name = next((name for name in names if name == f"hboard_{suffix}"), None)
                if name:
                    args = TOOL_ARGS["join"] if not replies else {"session_id": self.session_id(replies[-1])}
                    result = {"tool_calls": [{"index": 0, "id": f"pl87_{suffix}", "type": "function",
                                             "function": {"name": name, "arguments": json.dumps(args)}}]}
                    finish = "tool_calls"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        frames = [
            {"choices": [{"index": 0, "delta": {"role": "assistant", **result}, "finish_reason": None}]},
            {"choices": [{"index": 0, "delta": {}, "finish_reason": finish}],
             "usage": {"prompt_tokens": 10, "completion_tokens": 2, "total_tokens": 12}},
        ]
        with contextlib.suppress(BrokenPipeError, ConnectionResetError):
            for frame in frames:
                chunk = {"id": "pl87-fixture", "object": "chat.completion.chunk", "created": 1,
                         "model": "spike", **frame}
                self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
            self.wfile.write(b"data: [DONE]\n\n")

    @staticmethod
    def session_id(reply):
        match = re.search(r'"session_id"\s*:\s*"([^"]+)"', reply)
        return match.group(1) if match else "missing-fixture-session"


class Events:
    def __init__(self, server):
        self.items = []
        self.end = None
        self.response = server.request("GET", "/event", timeout=15)
        self.thread = threading.Thread(target=self.read, daemon=True)
        self.thread.start()

    def read(self):
        try:
            for line in self.response:
                if line.startswith(b"data:"):
                    self.items.append(json.loads(line[5:]))
            self.end = "EOF"
        except (OSError, ValueError) as error:
            self.end = type(error).__name__
        finally:
            self.response.close()

    def seen(self, typ, session=None):
        return any(e.get("type") == typ and
                   (session is None or e.get("properties", {}).get("sessionID") == session)
                   for e in self.items)


def stop(proc, sig=signal.SIGTERM):
    # The server and MCP/plugin children are isolated in their own process group.
    with contextlib.suppress(ProcessLookupError):
        os.killpg(proc.pid, sig)
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGKILL)
        proc.wait()
    with contextlib.suppress(ProcessLookupError):
        os.killpg(proc.pid, signal.SIGKILL)


class Server:
    def __init__(self, root, exe, provider, board=None, token=None):
        self.root, self.exe = root, exe
        self.project = root / "project"
        self.project.mkdir(parents=True)
        self.password = secrets.token_hex(24)
        self.port = port()
        self.base = f"http://127.0.0.1:{self.port}"
        basic = base64.b64encode(f"opencode:{self.password}".encode()).decode()
        self.headers = {"Authorization": f"Basic {basic}"}
        self.env = {**os.environ, "HOME": str(root), "XDG_DATA_HOME": str(root / "data"),
                    "XDG_CONFIG_HOME": str(root / "config"), "XDG_CACHE_HOME": str(root / "cache"),
                    "XDG_STATE_HOME": str(root / "state"), "OPENCODE_SERVER_PASSWORD": self.password,
                    "OPENCODE_DISABLE_AUTOUPDATE": "true", "OPENCODE_DISABLE_DEFAULT_PLUGINS": "true",
                    "OPENCODE_DISABLE_LSP_DOWNLOAD": "true", "OPENCODE_DISABLE_MODELS_FETCH": "true"}
        for name in ("OPENAI_API_KEY", "ANTHROPIC_API_KEY", "HBOARD_TOKEN", "HBOARD_URL"):
            self.env.pop(name, None)
        config = {
            "model": "fixture/spike", "small_model": "fixture/spike",
            "provider": {"fixture": {"npm": "@ai-sdk/openai-compatible", "name": "PL87 fixture",
                                     "options": {"baseURL": provider, "apiKey": "fixture"},
                                     "models": {"spike": {"name": "Fixture", "tool_call": True}}}},
            "permission": {"*": "deny", "hboard_*": "allow"},
        }
        if board:
            self.env.update(HBOARD_TOKEN=token or board.token, HBOARD_URL=board.base)
            config["mcp"] = {"hboard": {"type": "local", "command": [str(board.exe), "mcp"],
                                      "environment": {"HBOARD_TOKEN": "{env:HBOARD_TOKEN}"},
                                      "enabled": True}}
        (self.project / "opencode.json").write_text(json.dumps(config))
        self.proc = None

    def start(self):
        with (self.root / "serve.log").open("ab") as log:
            self.proc = subprocess.Popen([self.exe, "serve", "--port", str(self.port),
                                          "--hostname", "127.0.0.1"], cwd=self.project, env=self.env,
                                         stdout=log, stderr=log, start_new_session=True)
        def healthy():
            if self.proc.poll() is not None:
                raise RuntimeError(f"OpenCode exited {self.proc.returncode}")
            try:
                return data(http(self.base, "GET", "/global/health", self.headers, timeout=2))
            except (OSError, URLError):
                return None
        return wait_for(healthy)

    def close(self):
        if self.proc is not None:
            stop(self.proc)
            self.proc = None

    def request(self, method, path, body=None, timeout=120):
        separator = "&" if "?" in path else "?"
        return http(self.base, method, path + separator + urlencode({"directory": self.project}),
                    self.headers, body, timeout)

    def json(self, method, path, body=None):
        return data(self.request(method, path, body))

    def session(self):
        return self.json("POST", "/session", {"title": "PL87 temporary session"})["id"]

    def prompt(self, sid, content):
        with self.request("POST", f"/session/{sid}/prompt_async",
                          {"model": MODEL, "parts": [{"type": "text", "text": content}]}) as response:
            print(f"prompt_async HTTP {response.status}", flush=True)

    def rss(self):
        return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(self.proc.pid)]))


class Board:
    def __init__(self, root, exe):
        self.exe = exe
        self.root = root
        self.project = root / "project"
        self.data = root / ".hboard"
        self.data.mkdir(parents=True)
        shutil.copytree(REPO / "examples/hboard", self.project / ".hboard")
        self.port = port()
        self.base = f"http://127.0.0.1:{self.port}"
        (self.data / "daemon.yaml").write_text(
            f"listen: 127.0.0.1:{self.port}\nprojects:\n"
            f"  - name: default\n    repo_path: {self.project}\n    trunk: main\n"
            f"    adapter: sqlite\n    db_path: {self.data / 'board.db'}\n")
        self.env = {**os.environ, "HOME": str(root), "HBOARD_URL": self.base}
        self.log = root / "daemon.log"
        self.proc = None

    def start(self):
        with self.log.open("wb") as log:
            self.proc = subprocess.Popen([self.exe, "daemon"], env=self.env, cwd=self.project,
                                         stdout=log, stderr=log, start_new_session=True)
        wait_for(lambda: self.data.joinpath("ui-secret").exists() and
                 "listening on " in self.log.read_text(errors="replace") or self.proc.poll() is not None)
        if self.proc.poll() is not None:
            raise RuntimeError(f"HBoard daemon exited {self.proc.returncode}")
        self.token = self.enroll("builder")
        self.cli("file", "--title", "PL-87 fixture", "--criterion", "[test] seeded task",
                 "--workflow", "coding-task", "--source", "default#fixture")

    def enroll(self, role):
        output = self.cli("enroll", role, "--machine", f"pl87-{role}", "--project", "default", "--json")
        return json.loads(output)["token"]

    def cli(self, *args):
        result = subprocess.run([self.exe, *args], env=self.env, cwd=self.project,
                                capture_output=True, timeout=30)
        if result.returncode:
            raise RuntimeError(f"HBoard {args[0]} exited {result.returncode}")
        return result.stdout

    def close(self):
        if self.proc is not None:
            stop(self.proc)
            self.proc = None


def mcp(root, args, provider):
    with contextlib.ExitStack() as stack:
        board = Board(root / "board", args.hboard)
        stack.callback(board.close)
        board.start()
        server = Server(root / "opencode", args.opencode, provider, board)
        stack.callback(server.close)
        print("health", server.start(), flush=True)
        try:
            with http(server.base, "GET", "/global/health", timeout=5) as response:
                print("unauthenticated health HTTP", response.status, flush=True)
        except HTTPError as error:
            print("unauthenticated health HTTP", error.code, flush=True)
        print("MCP status", {name: info["status"] for name, info in server.json("GET", "/mcp").items()}, flush=True)
        stream = Events(server)
        sid = server.session()
        server.prompt(sid, "PL87_MCP join and claim the fixture.")
        wait_for(lambda: stream.seen("session.idle", sid))
        print("tools listed to provider", sorted(n for n in args.provider.names if n.startswith("hboard_")), flush=True)
        print("claim returned a step:", args.provider.claim_returned_step, flush=True)
        secret = (board.data / "ui-secret").read_text().strip()
        agents = data(http(board.base, "GET", "/v1/agents", {"Cookie": f"hboard_ui={secret}"}))
        print("agents usage", [entry.get("usage") for entry in agents.get("identities", [])], flush=True)
        for line in board.log.read_text().splitlines():
            if '"msg":"tool_call"' in line and ('"join"' in line or '"claim_next"' in line):
                print("daemon", line.replace(board.token, "<redacted>"), flush=True)
        needle = board.token.encode()
        processes = subprocess.check_output(["ps", "-axww", "-o", "command="])
        for label, paths in (("project files", [server.project, board.project]),
                             ("OpenCode files/logs", [server.root])):
            files = [p for d in paths for p in d.rglob("*") if p.is_file() and not p.is_symlink()]
            print(f"token matches in {label}:", sum(needle in p.read_bytes() for p in files), flush=True)
        print("token in ps command column:", needle in processes, flush=True)
        if os.uname().sysname == "Darwin":
            environment_view = subprocess.check_output(
                ["ps", "eww", "-p", str(server.proc.pid), "-o", "command="])
            print("token in ps environment view:", needle in environment_view, flush=True)
        staged = subprocess.check_output(["git", "diff", "--cached", "--binary"], cwd=REPO)
        if any(value in staged for value in (needle, server.password.encode(), secret.encode())):
            raise RuntimeError("credential found in staged diff")


def crash(root, args, provider):
    server = Server(root, args.opencode, provider)
    try:
        print("health", server.start(), flush=True)
        stream = Events(server)
        sid = server.session()
        server.prompt(sid, "PL87_HOLD wait in the provider.")
        assert args.provider.holding.wait(60), "provider never received the held request"
        started = time.monotonic()
        stop(server.proc, signal.SIGKILL)
        server.proc = None
        wait_for(lambda: stream.end, 20)
        print(f"event stream after SIGKILL: {stream.end} in {time.monotonic() - started:.3f}s", flush=True)
        args.provider.release.set()
        print("restarted", server.start(), flush=True)
        print("old session listed", any(item["id"] == sid for item in server.json("GET", "/session")), flush=True)
        stream = Events(server)
        server.prompt(sid, "PL87_RESUME continue the same session.")
        wait_for(lambda: stream.seen("session.idle", sid))
        messages = server.json("GET", f"/session/{sid}/message")
        print("resumed session idle, message roles", [m["info"]["role"] for m in messages], flush=True)
    finally:
        args.provider.release.set()
        server.close()


def memory(root, args, provider):
    with contextlib.ExitStack() as stack:
        board = Board(root / "board", args.hboard)
        stack.callback(board.close)
        board.start()
        servers = []
        for role in ("builder", "reviewer", "planner"):
            token = board.token if role == "builder" else board.enroll(role)
            server = Server(root / role, args.opencode, provider, board, token)
            # Register cleanup before starting the process.
            stack.callback(server.close)
            server.start()
            status = server.json("GET", "/mcp").get("hboard", {}).get("status")
            if status != "connected":
                raise RuntimeError(f"MCP is {status} for {role}")
            servers.append((role, server, Events(server), server.session()))
        time.sleep(2)
        idle = {role: server.rss() for role, server, _, _ in servers}
        for _, server, _, sid in servers:
            server.prompt(sid, "PL87_MEMORY one short run.")
        for _, _, stream, sid in servers:
            wait_for(lambda: stream.seen("session.idle", sid))
        for role, server, _, _ in servers:
            print(f"{role} pid={server.proc.pid} port={server.port} idle_kib={idle[role]} after_run_kib={server.rss()}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("question", choices=("mcp", "crash", "memory"))
    parser.add_argument("--opencode", type=Path, required=True)
    parser.add_argument("--hboard", type=Path, default=REPO / "target/debug/hboard")
    args = parser.parse_args()
    args.opencode, args.hboard = args.opencode.resolve(), args.hboard.resolve()
    with tempfile.TemporaryDirectory(prefix="pl87-") as directory, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider:
        provider.names = set()
        provider.claim_returned_step = False
        provider.holding = threading.Event()
        provider.release = threading.Event()
        args.provider = provider
        thread = threading.Thread(target=provider.serve_forever, daemon=True)
        thread.start()
        try:
            run = {"mcp": mcp, "crash": crash, "memory": memory}[args.question]
            run(Path(directory), args, f"http://127.0.0.1:{provider.server_port}/v1")
        finally:
            provider.release.set()
            provider.shutdown()
            thread.join()


if __name__ == "__main__":
    main()
