#!/usr/bin/env python3
"""Disposable Codex stdio protocol agent for isolated desktop tests."""
import json
import os
from pathlib import Path
import sys
import time

root=Path(os.environ["ZEE_FIXTURE"])
home=Path(os.environ["CODEX_HOME"])
with (root/"homes").open("a") as f:
    print(home,file=f)
if home!=root/"original":
    assert str(home)==os.environ["CODEX_SQLITE_HOME"]==os.environ["CODEX_LOG_DIR"]
if sys.argv[1:]==['login','status']:
    if (root/'fail-check').exists():
        (root/'fail-check').unlink()
        time.sleep(1)
        sys.exit(2)
    if (root/'slow-check').exists():
        (root/'slow-check').unlink()
        time.sleep(1)
    if not (home/'fixture-login').exists():
        print("Not logged in", file=sys.stderr)
        sys.exit(1)
    sys.exit(0)
if sys.argv[1:]==['login']:
    (home/'fixture-login').touch()
    sys.exit(0)
assert sys.argv[1:]==['app-server'] and Path('.git').is_file()
def send(**data):
    print(json.dumps(data),flush=True)
def event(name,**params):
    send(method=name,params=dict(threadId="private-thread",turnId="t1",**params))
def get(name):
    msg=json.loads(input())
    assert msg["method"]==name,msg
    return msg["params"]
get("initialize")
send(id=1,result={"userAgent":"Zee-test"})
get("initialized")
params=get("thread/start")
(root/"selected-model").write_text(params.get("model", "default"))
restricted = params["sandbox"] == "read-only"
full = params["approvalPolicy"] == "on-request"
assert params["ephemeral"] and not (restricted and full)
assert params["sandbox"] in ("workspace-write", "read-only")
assert params["approvalPolicy"] in ("never", "on-request")
assert Path(params["cwd"]).resolve()==Path.cwd()
send(id=2,result={"thread":{"id":"private-thread"}, "approvalPolicy":params["approvalPolicy"],
                  "approvalsReviewer":params.get("approvalsReviewer", "auto_review"),
                  "sandbox":{"type":"readOnly" if restricted else "workspaceWrite"}})
p=get("turn/start")
assert p["threadId"]=="private-thread"
text=p["input"][0]["text"]
assert text.startswith("Restricted:" if restricted else "Full Access:" if full else "Default:")
(root/"received").write_text(text)
send(id=3,result={"turn":{"id":"t1","status":"inProgress"}})
if full:
    send(method="item/commandExecution/requestApproval",id=4,params=dict(
        threadId="private-thread",turnId="t1",command="cargo test",cwd=str(Path.cwd())))
    assert json.loads(input()) == {"id":4,"result":{"decision":"decline"}}
    (root/"declined").touch()
if (root/"quota-next").exists():
    (root/"quota-next").unlink()
    event("turn/completed",turn={"id":"t1","status":"failed","error":{
        "codexErrorInfo":"usageLimitExceeded","message":"No quota left for this model."}})
    sys.exit(0)
if (root/"stall-next").exists():
    (root/"stall-next").unlink()
    event("item/agentMessage/delta",itemId="partial",delta="incomplete fragment")
    (root/"streaming").touch()
    time.sleep(30)
    raise RuntimeError("missed cancellation")
event("item/started",item={"type":"reasoning","summary":["private"]})
event("thread/tokenUsage/updated",tokenUsage={
    "last":{"totalTokens":5312,"outputTokens":186},"modelContextWindow":32000})
send(method="account/rateLimits/updated",params={"rateLimits":{"primary":{"usedPercent":28}}})
if (root/"burst-next").exists():
    (root/"burst-next").unlink()
    (root/"thinking").touch()
    time.sleep(1)
    (root/"burst").touch()
    for _ in range(2000):
        event("item/agentMessage/delta",itemId="msg",delta="x")
        time.sleep(.001)
    event("item/completed",item={"type":"agentMessage","id":"msg","text":"x"*2000+" done"})
    event("turn/completed",turn={"id":"t1","status":"completed"})
    sys.exit(0)
send(method="item/agentMessage/delta",params=dict(threadId="unrelated",turnId="t1",delta="private"))
for cmd in ["rg main","cat src/main.rs","cargo test"]:
    event("item/started",item={"type":"commandExecution","command":cmd})
    if os.getenv("ZEE_VISUAL_FIXTURE"):time.sleep(.24)
    event("item/completed",item={"type":"commandExecution","exitCode":0,"aggregatedOutput":"private"})
text="I found the entry point in src/main.rs. The program currently prints a greeting."
if os.getenv("ZEE_VISUAL_FIXTURE"):
    text="The server starts in `src/main.rs`. It loads the router and passes each request to the matching handler.\n\n## Run the project\n```sh\ncargo run --release\n```\n\nAll **12 tests passed**. The working tree is clean."
for part in [text[:15],text[15:]]:
    event("item/agentMessage/delta",itemId="msg",delta=part)
    if os.getenv("ZEE_VISUAL_FIXTURE"):time.sleep(1.3)
event("item/completed",item={"type":"agentMessage","id":"msg","text":text})
event("turn/completed",turn={"id":"t1","status":"completed"})
