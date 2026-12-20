"""Run the installed OpenCode binary against a local, deterministic streaming model."""
import http.server
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import socketserver
import tempfile
import threading
import time

received = []

class Loopback(http.server.ThreadingHTTPServer):
    def server_bind(self):
        # HTTPServer normally does a reverse DNS lookup before it reports
        # readiness. The fixture only accepts numeric loopback addresses.
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]


class Model(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert self.path == "/v1/chat/completions" and data["model"] == "test"
        last_user = next(m for m in reversed(data["messages"]) if m["role"] == "user")
        last = json.dumps(last_user, ensure_ascii=False)
        history = json.dumps(data["messages"], ensure_ascii=False)
        n = int(re.findall(r"test-turn-(\d+)", last)[-1])
        valid = all(x in history for x in ["original goal", "codex-42", "claude-31", "agy-87", "pinned-α"])
        if n:
            valid &= "verified-0" in history and "intervening-56" in history and "codex-42" not in last
        # Exercise the actual tool runner, not just the generated text.
        write = n == 0 and data["messages"][-1]["role"] != "tool"
        if write:
            assert "write" in {tool["function"]["name"] for tool in data["tools"]}
        else:
            received.append(n)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        base = dict(id="chatcmpl-local", object="chat.completion.chunk", created=int(time.time()), model="test")
        if write:
            args = {"path": "activity.txt", "content": "only in this checkout"}
            call = {"index": 0, "type": "function", "id": "call_local",
                    "function": {"name": "write", "arguments": json.dumps(args)}}
            chunks = [({"role": "assistant", "tool_calls": [call]}, None), ({}, "tool_calls")]
        else:
            chunks = [({"role":"assistant","content":"verified-" if valid else "missing-"}, None),
                      ({"content":f"{n} ✓"},None),({}, "stop")]
        for delta, finish in chunks:
            obj = dict(base, choices=[dict(index=0, delta=delta, finish_reason=finish)])
            self.wfile.write(("data: " + json.dumps(obj) + "\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")

def main():
    exe = shutil.which("opencode")
    if not exe:
        sys.exit("Install OpenCode 2 first.")
    result = subprocess.check_output(["cargo","test","--locked","--bin","zee","--no-run","--message-format=json"],text=True)
    binary = next(r["executable"] for r in map(json.loads,result.splitlines()) if r.get("executable") and r["target"]["name"]=="zee")
    with tempfile.TemporaryDirectory() as d, Loopback(("127.0.0.1",0),Model) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        env = {k:os.environ[k] for k in ("PATH","SystemRoot","WINDIR","PATHEXT","LANG","TEMP","TMP") if k in os.environ}
        env.update(HOME=d,USERPROFILE=d,APPDATA=d,LOCALAPPDATA=d,ZEE_FAKE_KEY="loopback",
                   ZEE_TEST_MODEL=f"http://127.0.0.1:{server.server_port}/v1")
        subprocess.run([binary,"--ignored","--exact","tests::native_opencode_loopback","--nocapture"],env=env,check=True,timeout=100)
        assert received == list(range(5)), received
        server.shutdown()

if __name__=="__main__":
    main()
