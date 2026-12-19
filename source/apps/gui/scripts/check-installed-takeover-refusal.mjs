// Controlled browser-transport regression, not installed/native evidence.
import assert from 'node:assert/strict';
import vm from 'node:vm';
import {inspectTakeoverRefusal} from './installed-gui/takeover-refusal.mjs';
const secret='PRIVATE_RESPONSE_TOKEN_PATH_MUST_NOT_CROSS';
const args={home:'isolated-home',agent:'isolated-agent',native_id:'isolated-source',token:'isolated-token',timeout:1000};
const known='The source cannot confirm a writable import';
const run=async({status=400,value=known,native=false,error,jsonError=false}={})=>{
 let invoked=0;
 const context=vm.createContext({URL,AbortSignal,args,status,value,native,error,jsonError,secret,known,mark:()=>invoked++});
 vm.runInContext(`window=native?{__TAURI_INTERNALS__:{invoke:async(name,args)=>{mark();if(name!=='session_import'||args.action.intent!=='import')throw Error('bad operation');if(error==='type')throw new TypeError(known);if(error==='abort')throw Object.assign(Error(secret),{name:'AbortError'});if(error==='error')throw Error(value);if(error==='success')return secret;throw value;}}}:{__KHOR_WINDOW_TRANSPORT__:{url:'http://127.0.0.1:43210',token:secret}};
 fetch=async(url,options)=>{mark();if(url!=='http://127.0.0.1:43210/session_import')throw Error('bad route');if(JSON.parse(options.body).action.intent!=='import')throw Error('bad intent');if(error==='type')throw TypeError(secret);if(error==='abort')throw Object.assign(Error(secret),{name:'AbortError'});return{status,ok:status>=200&&status<300,json:async()=>{if(jsonError)throw SyntaxError(secret);return value;}}};`,context);
 const result=JSON.parse(JSON.stringify(await vm.runInContext(`(${inspectTakeoverRefusal.toString()})(args)`,context)));
 assert.equal(invoked,1);assert(Object.values(result).every(Number.isFinite));assert(!JSON.stringify(result).includes(secret));assert(!JSON.stringify(result).includes(known));return result;
};
assert.deepEqual(await run(),{transportCode:1,status:400,outcomeCode:1,reasonCode:1,errorKindCode:0,diagnosticCode:0,wrapperCode:0});
assert.equal((await run({value:'\r\n'+known+'\r\n'})).outcomeCode,1,'business text CRLF is handled before Playwright can add a proxy prefix/stack');
assert.equal((await run({native:true,value:known})).outcomeCode,1);
assert.equal((await run({native:true,error:'error',value:known+'\r\n'})).outcomeCode,1);
assert.equal((await run({value:'Session import is unavailable: restore_unsupported'})).reasonCode,6);
for(const status of [200,401,403,404,409,422,500,503])assert.notEqual((await run({status})).outcomeCode,1,'matching words alone never turn a transport status into a business refusal');
for(const value of ['writable connection failed','authentication required by unavailable transport','restore timeout','Session import is unavailable: unknown_reason',known+' and network failed','prefix '+known,'page.evaluate: Error: "'+known+'"\r\n at synthetic',secret,{message:known},null])assert.notEqual((await run({value})).outcomeCode,1);
for(const error of ['type','abort']){assert.equal((await run({error})).outcomeCode,3);assert.equal((await run({native:true,error})).outcomeCode,3);}
assert.equal((await run({jsonError:true})).outcomeCode,5);
assert.equal((await run({native:true,error:'success'})).outcomeCode,2);
for(const [value,diagnosticCode,wrapperCode]of [
 ['Invalid session import action',1,0],['Refresh the source after restoring its working directory',6,0],
 ['This source is already refreshing its catalog',10,0],['The agent refused or disconnected during the history request',20,0],
 ['This session connection is already changing',21,0],['Error: '+JSON.stringify('This session connection is already changing'),21,3],
 [JSON.stringify(known),101,1],['read-generation-changed: '+secret,90,0],['read-authority-denied: '+secret,91,0],
 ]){const result=await run({value});assert.equal(result.diagnosticCode,diagnosticCode);assert.equal(result.wrapperCode,wrapperCode);assert.equal(result.outcomeCode,4,'attribution must not admit an operational failure as expected policy refusal');}
console.log('PASS browser refusal: exact terms/status, CRLF before proxy wrapping, native/HTTP, no response leakage, unexpected success and transport failures');
