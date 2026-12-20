"""Time both Codex protocols against the same paced, local Responses SSE stream."""
import json, os, re, shutil, subprocess, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

class Model(BaseHTTPRequestHandler):
    def do_POST(self):
        raw=self.rfile.read(int(self.headers['Content-Length']))
        assert self.path.endswith('/responses') and b'test-chat-284' in raw
        self.send_response(200)
        self.send_header('Content-Type','text/event-stream')
        self.end_headers()
        def event(kind,**kw):
            data=json.dumps(dict(type=kind,**kw))
            self.wfile.write(f"event: {kind}\ndata: {data}\n\n".encode())
            self.wfile.flush()
        message=dict(id="msg_1",type="message",role="assistant",content=[],status="in_progress")
        response=dict(id="resp_1",object="response",status="in_progress",output=[])
        event("response.created",response=response)
        event("response.output_item.added",output_index=0,item=message)
        loc=dict(output_index=0,item_id="msg_1",content_index=0)
        event("response.content_part.added",**loc,part={"type":"output_text","text":"","annotations":[]})
        for part in ['First ', 'token ✓']:
            event("response.output_text.delta",**loc,delta=part)
            time.sleep(.5)
        text="First token ✓"
        event("response.output_text.done",**loc,text=text)
        message.update(status="completed",content=[{"type":"output_text","text":text,"annotations":[]}])
        event("response.output_item.done",output_index=0,item=message)
        response.update(status="completed",output=[message])
        event("response.completed",response=response)

if __name__ == '__main__':
    assert shutil.which("codex")
    out=subprocess.check_output(['cargo','test','--locked','--bin','zee','--no-run','--message-format=json'],text=True)
    test=next(r["executable"] for r in map(json.loads,out.splitlines()) if r.get('executable'))
    with ThreadingHTTPServer(("127.0.0.1",0),Model) as server, tempfile.TemporaryDirectory(dir=Path.cwd().parent) as temp:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        env={k:v for k,v in os.environ.items() if k in ['PATH','SystemRoot','TMP','TEMP','LD_LIBRARY_PATH']}
        env.update(HOME=temp,CODEX_HOME=temp,ZEE_DATA=temp,NO_PROXY='127.0.0.1,localhost')
        Path(temp,'config.toml').write_text(f'''model_provider = "fixture"
model = "gpt-5.4"
# No instruction files in this synthetic repo. Keep host documents out of the benchmark.
project_doc_max_bytes = 0
[sandbox_workspace_write]
network_access = true
[features]
apps = false
[model_providers.fixture]
name = "Fixture"
base_url = "http://127.0.0.1:{server.server_port}/v1"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
''')
        for mode in ['exec','app-server']:
            if mode=='exec':env['ZEE_CODEX_EXEC']='1'
            else:env.pop('ZEE_CODEX_EXEC')
            result=subprocess.run([test,'local_codex_stream','--ignored','--nocapture'],env=env,stdout=subprocess.PIPE,text=True,timeout=24)
            print(mode,result.stdout)
            result.check_returncode()
            first,total=map(int,re.search(r"FIRST_MS=(\d+) TOTAL_MS=(\d+)",result.stdout).groups())
            if mode=='app-server':
                assert total-first>=800, "Missed streaming response"
        server.shutdown()
