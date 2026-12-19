// Production fetch/error seam with controlled transport only. No app or user data.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';

const source = readFileSync(new URL('../src/api.ts', import.meta.url), 'utf8');
const start = source.indexOf('export class BackendUnavailable');
const end = source.indexOf('if (windowTransport) {', start);
const seam = stripTypeScriptTypes(source.slice(start, end).replaceAll('export ', ''));
const gui = {backend_unreachable:'unreachable', backend_garbled:'garbled', backend_read_timeout:'read timeout', backend_unresponsive:'unresponsive', backend_bridge_failed:'bridge failed'};
let fetcher, caller;const timers=new Map();let timerId=0;
const build = new Function('fetch','gui','unwrap','call','setTimeout','clearTimeout',seam+'\nreturn {post,BackendUnavailable,BackendReadChanged:typeof BackendReadChanged==="undefined"?null:BackendReadChanged,BackendTimeout:typeof BackendTimeout==="undefined"?null:BackendTimeout,BackendBusinessError:typeof BackendBusinessError==="undefined"?null:BackendBusinessError,inspectBackendReadFailure:typeof inspectBackendReadFailure==="undefined"?null:inspectBackendReadFailure};');
const api = build((...args)=>fetcher(...args), gui, x=>x, (...args)=>caller(...args),(fn)=>{const id=++timerId;timers.set(id,fn);return id},id=>timers.delete(id));
const results=[];
async function check(name, run) {await run();results.push({name,pass:true});}

await check('explicit cancellation stays cancellation',async()=>{
  const reason=new DOMException('cancelled','AbortError');fetcher=async()=>{throw reason};
  await assert.rejects(api.post('fixture',{}),error=>error===reason);
  assert.equal(await api.inspectBackendReadFailure(reason),null);
});
await check('caller cancellation with a custom reason stays cancellation',async()=>{
  const stopped=new AbortController();stopped.abort(new Error('fixture closed'));
  fetcher=async()=>{throw new TypeError('request aborted')};
  await assert.rejects(api.post('fixture',{},undefined,stopped.signal),error=>error.name==='AbortError'&&!(error instanceof api.BackendUnavailable));
});
await check('timeout is distinct from unreachable',async()=>{
  fetcher=async()=>{throw new DOMException('timed out','TimeoutError')};
  await assert.rejects(api.post('fixture',{}),error=>error instanceof api.BackendTimeout && !(error instanceof api.BackendUnavailable));
});
for (const status of [401,403,503]) await check('HTTP business status '+status,async()=>{
  fetcher=async()=>new Response('fixture refusal',{status});let probes=0;caller=async()=>{probes++};
  let why;try{await api.post('fixture',{})}catch(error){why=error}
  assert.equal(why.status,status);assert.ok(why instanceof api.BackendBusinessError);
  const failure=await api.inspectBackendReadFailure(why);assert.equal(failure.unavailable,false);assert.equal(probes,0);
});
await check('reachable independent probe identifies broken bridge',async()=>{
  let probes=0;caller=async command=>{assert.equal(command,'backend_probe');probes++};
  const failure=await api.inspectBackendReadFailure(new api.BackendUnavailable('lost'));
  assert.equal(probes,1);assert.equal(failure.kind,'bridge');assert.equal(failure.unavailable,false);
});
await check('failed independent probe confirms local unreachability',async()=>{
  caller=async()=>{throw new api.BackendUnavailable('down')};
  const failure=await api.inspectBackendReadFailure(new api.BackendUnavailable('lost'));
  assert.equal(failure.kind,'unreachable');assert.equal(failure.unavailable,true);
});
await check('probe timeout is unresponsive, not evidence of offline',async()=>{
  caller=async()=>{throw new api.BackendTimeout('slow')};
  const failure=await api.inspectBackendReadFailure(new api.BackendUnavailable('lost'));
  assert.equal(failure.kind,'unresponsive');assert.equal(failure.unavailable,false);
});
await check('read generation change has a stable machine-readable class',async()=>{
  fetcher=async()=>new Response('read-generation-changed: identity changed',{status:400});
  let probes=0;caller=async()=>{probes++};let reason;
  try{await api.post('fixture',{})}catch(error){reason=error}
  assert.ok(reason instanceof api.BackendReadChanged);assert.equal(reason.name,'BackendReadChanged');
  const failure=await api.inspectBackendReadFailure(reason);assert.equal(failure.kind,'identity');assert.equal(failure.message,'identity changed');assert.equal(probes,0);
});
await check('explicit read authority refusal is permission, independent of HTTP envelope status',async()=>{
  fetcher=async()=>new Response('read-authority-denied: access revoked',{status:400});let probes=0;caller=async()=>{probes++};let reason;
  try{await api.post('fixture',{})}catch(error){reason=error}
  assert.ok(reason instanceof api.BackendBusinessError);assert.equal(reason.status,403);assert.equal(reason.message,'access revoked');
  const failure=await api.inspectBackendReadFailure(reason);assert.equal(failure.kind,'permission');assert.equal(probes,0);
});
await check('retired page probe does not report a disconnected machine',async()=>{
  caller=async()=>{throw new DOMException('Page read cancelled','AbortError')};
  const result=await api.inspectBackendReadFailure(new api.BackendUnavailable('lost'));
  assert.equal(result,null);
  assert.equal(timers.size,0);
});
await check('parallel failed reads share one independent probe',async()=>{
  let release,probes=0;caller=()=>{probes++;return new Promise(resolve=>release=resolve)};
  const first=api.inspectBackendReadFailure(new api.BackendUnavailable('lost'));
  const second=api.inspectBackendReadFailure(new api.BackendUnavailable('lost'));
  assert.equal(probes,1);release();await Promise.all([first,second]);assert.equal(timers.size,0);
});
await check('independent probe has a real bound and cancels HTTP work',async()=>{
  let signal;caller=(_command,_args,value)=>{signal=value;return new Promise(()=>{})};
  const pending=api.inspectBackendReadFailure(new api.BackendUnavailable('lost'));
  assert.equal(timers.size,1);[...timers.values()][0]();const failure=await pending;
  assert.equal(signal.aborted,true);assert.equal(failure.kind,'unresponsive');assert.equal(failure.unavailable,false);assert.equal(timers.size,0);
});
await check('native business refusal keeps its actionable reason',async()=>{
  caller=async()=>{};
  const failure=await api.inspectBackendReadFailure('document transfer state busy');
  assert.equal(failure.kind,'business');assert.equal(failure.message,'document transfer state busy');assert.equal(failure.unavailable,false);
});
console.log(JSON.stringify({scope:'synthetic production fetch and probe seam',results},null,2));
