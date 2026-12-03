import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:net';
import path from 'node:path';
const app = path.resolve(import.meta.dirname, '../..');
const root = path.resolve(app, '../..');
const reserve = createServer();
reserve.listen(0, '127.0.0.1');
await once(reserve, 'listening');
const port = reserve.address().port;
await new Promise(resolve => reserve.close(resolve));
const server = spawn(process.execPath, ['--require',path.join(import.meta.dirname,'rooms-next-stub.cjs'),'server.js'], {
  cwd:root,windowsHide:true, stdio:['ignore','pipe','pipe'],
  env:{...process.env, PORT:String(port),HOSTNAME:'127.0.0.1',WATCH_ROOM_ENABLED:'true',
    WATCH_ROOM_SERVER_TYPE:'internal',WATCH_ROOM_EXTERNAL_SERVER_AUTH:'', NEXT_PUBLIC_STORAGE_TYPE:'localstorage',
    MOONTV_LITE:'false',NODE_ENV:'test'},
});
try {
  await new Promise((resolve,reject)=>{
    const timeout=setTimeout(()=>reject(new Error('isolated Socket.IO startup timed out')),10000);
    server.stdout.on('data', data=>{if(data.toString().includes('Socket.IO ready')){clearTimeout(timeout);resolve();}});
    server.once('exit', code=>{clearTimeout(timeout);reject(new Error(`server exited: ${code}`));});
    server.stderr.on('data', data=>process.stderr.write(data));
  });
  const runner=spawn('cargo',['test','--offline','--test','rooms_contract','--','--nocapture'],{
    cwd:app,windowsHide:true,stdio:'inherit',env:{...process.env,MOONTV_ROOM_FIXTURE:`http://127.0.0.1:${port}`},
  });
  const [code] = await once(runner,'exit');
  process.exitCode=code ?? 1;
} finally { server.kill(); }
