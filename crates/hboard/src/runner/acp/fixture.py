#!/usr/bin/env python3
"""Hermetic ACP v1 peer. Speaks JSON-RPC on stdio and does not use the network."""

import json
import os
import subprocess
import sys

ENV_OUT = None
MENTION = None
HANG = False
USAGE = []
WAIT_CANCEL = False
GRANDCHILD = None
SESSION_OUT = None
FORBIDDEN_FILE = None
args = sys.argv[1:]
while args:
    item = args.pop(0)
    if item == "--env-out" and args:
        ENV_OUT = args.pop(0)
    elif item == "--mention" and args:
        MENTION = args.pop(0)
    elif item == "--hang":
        HANG = True
    elif item == "--wait-cancel":
        WAIT_CANCEL = True
    elif item == "--grandchild" and args:
        GRANDCHILD = args.pop(0)
    elif item == "--session-out" and args:
        SESSION_OUT = args.pop(0)
    elif item == "--forbidden-file" and args:
        FORBIDDEN_FILE = args.pop(0)
    elif item == "--usage" and args:
        USAGE.append(int(args.pop(0)))
    else:
        sys.exit(2)

if GRANDCHILD:
    child = subprocess.Popen(["/bin/sleep", "60"])
    with open(GRANDCHILD, "w", encoding="utf-8") as handle:
        handle.write(f"{os.getpid()}\n{child.pid}\n")

if ENV_OUT:
    names = set(os.environ)
    if MENTION:
        names.add(MENTION)
    with open(ENV_OUT, "w", encoding="utf-8") as handle:
        handle.write("\n".join(sorted(names)) + "\n")

if FORBIDDEN_FILE:
    with open(FORBIDDEN_FILE, encoding="utf-8") as handle:
        forbidden = handle.read()
    hit = forbidden != "" and any(forbidden in value for value in os.environ.values())
    with open(FORBIDDEN_FILE + ".hit", "w", encoding="utf-8") as handle:
        handle.write("1\n" if hit else "0\n")


def send(value):
    sys.stdout.write(json.dumps(value) + "\n")
    sys.stdout.flush()


session = None
prompt_id = None
permitted = False
for raw in sys.stdin:
    message = json.loads(raw)
    method = message.get("method")
    ident = message.get("id")
    if method == "initialize":
        offered = message.get("params", {}).get("protocolVersion")
        chosen = 1 if offered == 1 else 1
        if HANG:
            sys.stdin.read()
            sys.exit(0)
        send(
            {
                "jsonrpc": "2.0",
                "id": ident,
                "result": {
                    "protocolVersion": chosen,
                    "agentCapabilities": {},
                    "agentInfo": {"name": "fixture", "version": "0"},
                },
            }
        )
    elif method == "session/new":
        servers = message["params"]["mcpServers"]
        entry = servers[0] if servers else {}
        mcp_args = entry.get("args")
        mcp_ok = (
            entry.get("name") == "hboard"
            and entry.get("command") == "hboard"
            and entry.get("env") == []
            and (
                mcp_args == ["mcp"]
                or (
                    isinstance(mcp_args, list)
                    and len(mcp_args) == 3
                    and mcp_args[0] == "mcp"
                    and mcp_args[1] == "--env-file"
                    and isinstance(mcp_args[2], str)
                    and mcp_args[2].startswith("/")
                )
            )
        )
        if SESSION_OUT:
            with open(SESSION_OUT, "w", encoding="utf-8") as handle:
                handle.write(json.dumps(message))
        if not mcp_ok:
            send(
                {
                    "jsonrpc": "2.0",
                    "id": ident,
                    "error": {"code": -32602, "message": "bad mcp"},
                }
            )
            continue
        session = "fixture-session"
        send({"jsonrpc": "2.0", "id": ident, "result": {"sessionId": session}})
        send(
            {
                "jsonrpc": "2.0",
                "id": "perm-1",
                "method": "session/request_permission",
                "params": {
                    "sessionId": session,
                    "options": [
                        {"optionId": "allow_once", "kind": "allow_once"},
                        {"optionId": "reject_once", "kind": "reject_once"},
                    ],
                },
            }
        )
    elif method == "session/prompt":
        prompt_id = ident
        for used in USAGE:
            send(
                {
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": session,
                        "update": {"sessionUpdate": "usage_update", "used": used},
                    },
                }
            )
        send(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": session,
                    "update": {"sessionUpdate": "agent_message_chunk"},
                },
            }
        )
        if permitted and not WAIT_CANCEL:
            send(
                {
                    "jsonrpc": "2.0",
                    "id": prompt_id,
                    "result": {"stopReason": "end_turn"},
                }
            )
            prompt_id = None
    elif method == "session/cancel":
        if prompt_id is not None:
            send(
                {
                    "jsonrpc": "2.0",
                    "id": prompt_id,
                    "result": {"stopReason": "cancelled"},
                }
            )
            prompt_id = None
    elif ident == "perm-1" or (
        message.get("result") is not None and ident == "perm-1"
    ):
        outcome = message.get("result", {}).get("outcome", {})
        if outcome.get("optionId") != "reject_once":
            sys.exit(3)
        permitted = True
        if prompt_id is not None and not WAIT_CANCEL:
            send(
                {
                    "jsonrpc": "2.0",
                    "id": prompt_id,
                    "result": {"stopReason": "end_turn"},
                }
            )
            prompt_id = None
    elif ident is not None and method:
        send(
            {
                "jsonrpc": "2.0",
                "id": ident,
                "error": {"code": -32601, "message": "method not found"},
            }
        )
