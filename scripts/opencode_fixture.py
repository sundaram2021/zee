#!/usr/bin/env python3
"""Disposable OpenCode v2 test double. Only used by tests in temporary projects."""
import base64
import http.server
import json
import os
from pathlib import Path
import queue
import sys
import socketserver
import threading
import time

root = Path(os.environ.get("ZEE_FIXTURE", Path(__file__).parent))
if sys.argv[1:] == ["auth", "list", "--format", "json", "--standalone"]:
    print('[{"id":"fixture"}]')
    sys.exit(0)
if sys.argv[1:] == ["--version"]:
    (root / "checked-opencode").touch()
    print("opencode v2.6.6")
    sys.exit(0)

assert sys.argv[1:] == ["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"]
assert Path(".git").is_file()
password = os.environ["OPENCODE_PASSWORD"]
assert len(password) >= 32
assert not any(os.getenv(k) for k in ("OPENAI_API_KEY","GH_TOKEN","GITHUB_TOKEN","ANTHROPIC_API_KEY","GEMINI_API_KEY"))
authorization = "Basic " + base64.b64encode(("opencode:" + password).encode()).decode()
pid = root / "native.pid"
pid.write_text(str(os.getpid()))
events = queue.Queue()
saved = root / "session.json"
sid = "ses_local"
endpoint = "/api/session/" + sid

class Loopback(http.server.ThreadingHTTPServer):
    def server_bind(self):
        # HTTPServer normally does a reverse DNS lookup before it reports
        # readiness. The fixture only accepts numeric loopback addresses.
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]


class Api(http.server.BaseHTTPRequestHandler):
    def send_json(self, data):
        raw = json.dumps({"data": data}).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def event(self, kind, **props):
        obj = dict(type=kind, data={"sessionID":sid, **props})
        self.wfile.write(b"data: " + json.dumps(obj, ensure_ascii=False).encode() + b"\n\n")
        self.wfile.flush()

    def do_GET(self):
        assert self.headers["Authorization"] == authorization
        if self.path == endpoint:
            if saved.exists():
                self.send_json(json.loads(saved.read_text()))
            else:
                self.send_error(404)
            return
        assert self.path.startswith("/api/event?types=")
        assert "types=session.reasoning.started" in self.path
        assert "types=session.step.ended" in self.path
        assert "types=session.tool.input.started" in self.path
        assert not any(x in self.path for x in ("reasoning.delta","tool.success","tool.input.delta","tool.called"))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.event("server.connected")
        text = events.get(timeout=8).strip()
        self.event("session.execution.started")
        self.event("session.text.delta", sessionID="ses_other", delta="unrelated")
        self.event("session.tool.input.started", sessionID="ses_other", name="write")
        self.event("session.reasoning.started")
        self.event("session.reasoning.delta", delta="private")
        self.event("session.tool.input.started",name="read")
        self.event("session.tool.input.started",name="read")
        if text.endswith("live activity"):
            time.sleep(1)
            self.event("session.reasoning.started")
            time.sleep(1)
        if text.endswith("stall"):
            self.event("session.text.delta", delta="unfinished")
            time.sleep(45)
            return
        if text.endswith("drop"):
            self.event("session.text.delta", delta="partial")
            return
        if text.endswith("fail"):
            self.event("session.execution.failed", error={"message":"sk-proj-must-stay-private"})
            return
        if text.endswith("bad"):
            self.wfile.write(b"data: invalid\n\n")
            return
        if text.endswith("approve"):
            self.event("permission.asked", id="per_123", action="edit", resources=["file.rs"])
            assert events.get(timeout=10) == "once"
        self.event("session.text.delta", delta="OpenCode ")
        self.event("session.text.delta", delta="received ✓")
        self.event("session.text.ended", text="OpenCode received ✓")
        self.event("session.step.ended", sessionID="ses_other", tokens={"output":999})
        self.event("session.step.ended", tokens={"input":485, "output":19, "reasoning":0})
        self.event("session.execution.succeeded")

    def do_POST(self):
        assert self.headers["Authorization"] == authorization
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/api/session":
            assert Path(body["location"]["directory"]).resolve() == Path.cwd()
            body["id"] = sid
            saved.write_text(json.dumps(body))
            self.send_json(body)
        elif self.path == endpoint + "/permission/per_123/reply":
            events.put(body["decision"])
            self.send_response(204)
            self.end_headers()
        else:
            assert self.path == endpoint + "/prompt"
            (root / "native-prompt").write_text(body["text"])
            self.send_json(dict(sessionID=sid))
            events.put(body["text"])

with Loopback(("127.0.0.1", 0), Api) as server:
    ready = json.dumps({"url": f"http://127.0.0.1:{server.server_port}"})
    os.write(sys.stdout.fileno(), (ready + "\n").encode())
    threading.Thread(target=server.serve_forever, daemon=True).start()
    sys.stdin.buffer.read()
    pid.unlink()
