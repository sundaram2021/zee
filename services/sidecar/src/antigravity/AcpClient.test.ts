import test from "node:test";
import assert from "node:assert/strict";
import { AcpClient } from "./AcpClient.js";

test("ACP handles string-id permission requests and authorization messages on stdout", async (t) => {
  let authLine = "";
  const client = new AcpClient({
    command: process.execPath, cwd: process.cwd(), env: process.env,
    args: ["-e", `const rl=require('node:readline').createInterface({input:process.stdin});
      rl.on('line',line=>{const m=JSON.parse(line);
        if(m.method==='initialize') {
          console.log('Open the following link to authenticate the ACP server: example');
          console.log(JSON.stringify({jsonrpc:'2.0',id:'permission-1',method:'session/request_permission',params:{options:[{optionId:'allow',kind:'allow_once'}]}}));
          global.requestId=m.id;
        } else if(m.id==='permission-1') console.log(JSON.stringify({jsonrpc:'2.0',id:global.requestId,result:m.result}));
      });`],
  }, {
    onStderrLine: (line) => { authLine = line; },
    onRequest: async (request) => { assert.equal(request.method, "session/request_permission"); return { approved: true }; },
  });
  t.after(() => client.close());
  assert.deepEqual(await client.request("initialize", {}, 5000), { approved: true });
  assert.match(authLine, /authenticate the ACP server/);
});

test("ACP requests have a bounded timeout and closing rejects pending work", async (t) => {
  const client = new AcpClient({ command: process.execPath, cwd: process.cwd(), env: process.env, args: ["-e", "process.stdin.resume()"] });
  t.after(() => client.close());
  await assert.rejects(client.request("initialize", {}, 50), /timed out/);
  const pending = client.request("authenticate", {});
  client.close();
  await assert.rejects(pending, /closed/);
});
