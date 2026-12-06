import base64
import hashlib
import http.server
import json
import os
import urllib.parse


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == "/fixture/counts":
            self.reply(200, {
                "valid": int(self.server.valid),
                "revokes": self.server.revokes,
                "probes": self.server.probes,
            })
        elif self.path == "/fixture/registrations":
            self.reply(200, self.server.registrations)
        elif self.path == "/fixture/threads":
            self.reply(200, {
                "launches": self.server.launches,
                "interrupts": self.server.interrupts,
            })
        elif self.path == "/fixture/ready":
            self.reply(200 if self.server.initialized else 503, {})
        elif self.path.startswith("/v1/runner/queue?"):
            self.reply(200, {"count": 0, "version": "fixture"})
        else:
            self.reply(404, {})

    def reply(self, status, value, session=False):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        if session:
            self.send_header("Mcp-Session-Id", "fake-mcp-session")
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        fault = os.environ.get("HBOARD_TEST_T3_FAULT")
        if self.path == "/oauth/mcp/register":
            self.server.registrations += 1
            self.reply(201, {"client_id": "fake-client"})
        elif self.path == "/oauth/mcp/decision":
            body = json.loads(raw)
            auth = body["authorization"]
            decision = body["decision"]
            client_id = (
                "fixture-existing-client-canary"
                if fault in {"reuse", "refuse-client-token"} else "fake-client"
            )
            if (auth["client_id"] != client_id or fault == "refuse-client"
                    or auth["code_challenge_method"] != "S256"):
                self.reply(400, {"error": "invalid_client", "detail": auth["client_id"]})
                return
            self.server.client_id = client_id
            if self.server.used or decision["code"] != os.environ["HBOARD_TEST_T3_PAIRING"]:
                self.reply(403, {"redacted_by_client": decision["code"]})
                return
            self.server.used = True
            self.server.challenge = auth["code_challenge"]
            self.server.scope = (
                "orchestration:read orchestration:operate"
                if decision["access"] == "approval-required" else "orchestration:read"
            )
            query = urllib.parse.urlencode(dict(
                code="fake-auth-code", state="bad" if fault == "state" else auth["state"],
            ))
            self.reply(200, {"redirectTo": auth["redirect_uri"] + "?" + query})
        elif self.path == "/oauth/mcp/token":
            form = urllib.parse.parse_qs(raw.decode())
            verifier = form["code_verifier"][0]
            digest = hashlib.sha256(verifier.encode()).digest()
            challenge = base64.urlsafe_b64encode(digest).decode().rstrip("=")
            if fault == "refuse-client-token":
                self.reply(401, {"error": "invalid_client", "detail": form.get("client_id")})
            elif (challenge != self.server.challenge or self.server.refuse
                    or form.get("client_id") != [self.server.client_id]):
                self.reply(401, {"redacted_by_client": verifier})
            else:
                self.server.valid = True
                self.reply(200, {
                    "access_token": "fake-oauth-bearer", "token_type": "Bearer",
                    "scope": "orchestration:read" if fault == "scope" else self.server.scope,
                    "expires_in": 1 if fault == "deadline" else 60,
                })
        elif self.path == "/oauth/mcp/revoke":
            self.server.revokes += 1
            if urllib.parse.parse_qs(raw.decode()) != {
                "token": ["fake-oauth-bearer"], "token_type_hint": ["access_token"],
            }:
                self.reply(400, {})
            elif fault == "revoke-error":
                self.reply(500, {"error": "fake-oauth-bearer"})
            else:
                if fault != "ignore-revoke":
                    self.server.valid = False
                self.reply(200, {})
        elif self.path == "/mcp":
            body = json.loads(raw)
            same_bearer = self.headers.get("Authorization") == "Bearer fake-oauth-bearer"
            if self.server.revokes and same_bearer and body["method"] == "initialize":
                self.server.probes += 1
            if not self.server.valid or fault == "bearer" or not same_bearer:
                self.reply(401, {})
            elif fault == "init-transport" and not self.server.revokes:
                self.close_connection = True
            elif body["method"] == "initialize":
                result = {
                    "jsonrpc": "2.0", "id": body["id"], "result": {
                        "protocolVersion": "bad" if fault == "protocol" else "2025-06-18",
                        "serverInfo": {
                            "version": {
                                "build": "pl112-server-build-canary",
                                "build-v": "v0.1.14-nightly.20261205.5748",
                                "build-vv": "vv0.1.14-nightly.20261205.5748",
                                "build-date": "0.1.14-nightly.20261206.5748",
                                "build-number": "0.1.14-nightly.20261205.5749",
                                "build-empty": "",
                            }.get(fault, "0.1.14-nightly.20261205.5748"),
                        },
                    },
                }
                if fault == "sse":
                    event = ("event: message\r\ndata: " + json.dumps(result) + "\r\n\r\n").encode()
                    self.send_response(200)
                    self.send_header("Content-Type", "text/event-stream; charset=utf-8")
                    self.send_header("Content-Length", str(len(event)))
                    self.end_headers()
                    self.wfile.write(event)
                else:
                    self.reply(200, result, session=True)
            elif body["method"] == "notifications/initialized":
                self.server.initialized = True
                self.reply(202, {})
            elif body["method"] == "tools/call" and body["params"]["name"] == "t3_thread_launch":
                args = body["params"]["arguments"]
                if (args["runtimeMode"] != "approval-required"
                        or os.environ["HBOARD_TEST_T3_PAIRING"] in json.dumps(args)
                        or "fake-oauth-bearer" in json.dumps(args)):
                    self.reply(400, {})
                    return
                self.server.launches += 1
                self.server.launched = f"mcp:launch:{self.server.launches:064x}"
                self.reply(200, {"jsonrpc": "2.0", "id": body["id"], "result": {
                    "structuredContent": {"threadId": os.environ["HBOARD_TEST_T3_PAIRING"] if fault == "bad-reference"
                                          else self.server.launched},
                }})
            elif body["method"] == "tools/call" and body["params"]["name"] == "t3_thread_read":
                if fault == "restart":
                    self.server.launched = False
                    self.reply(404, {})
                    return
                if body["params"]["arguments"]["threadId"] != self.server.launched:
                    self.reply(400, {})
                    return
                self.reply(200, {"jsonrpc": "2.0", "id": body["id"], "result": {
                    "structuredContent": {"thread": {"status": fault.removeprefix("status-")
                                                     if fault.startswith("status-")
                                                     else "waiting" if fault == "approval" else "running"}},
                }})
            elif body["method"] == "tools/call" and body["params"]["name"] == "t3_thread_interrupt":
                self.server.interrupts += 1
                if fault == "lost" and not self.server.lost_once:
                    self.server.lost_once = True
                    self.reply(404, {})
                else:
                    thread = body["params"]["arguments"]["threadId"]
                    known = thread in {"fake-thread", self.server.launched}
                    self.reply(200, {"jsonrpc": "2.0", "id": body["id"], "result": {
                        "isError": not known,
                        "content": [{"type": "text", "text": "ack" if known
                                     else "thread_not_found"}],
                    }})
            else:
                self.reply(400, {})
        else:
            self.reply(404, {})


with http.server.HTTPServer(("127.0.0.1", 0), Handler) as server:
    server.registrations = 0
    server.launches = 0
    server.interrupts = 0
    server.refuse = os.environ.get("HBOARD_TEST_T3_REFUSE") == "yes"
    server.used = False
    server.lost_once = False
    server.launched = False
    server.initialized = False
    server.valid = False
    server.revokes = 0
    server.probes = 0
    print(server.server_port, flush=True)
    server.serve_forever()
