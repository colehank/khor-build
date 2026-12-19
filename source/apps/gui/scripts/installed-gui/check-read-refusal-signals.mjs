// Pure static-refusal/privacy tests. No browser, native API or product process.
import assert from 'node:assert/strict';
import {classifyReadRefusal, readRefusalSignal} from './read-stability.mjs';
const secret='/private/customer/token=SECRET';
for(const [message,code] of [
 ['read-generation-changed: '+secret,1],['read-authority-denied: '+secret,2],
 ['configuration changed or is incomplete during read-only snapshot',3],
 ['document transfer state busy',4],['transfer metadata must be owner-only without hard links',5],
 ['Storage is busy. Try again shortly.',6],['Permission denied (os error 13)',7],
 [secret,0],['unknown '+secret,0],['read-generation-changed-but-no-prefix',0],
 ['prefix read-authority-denied: '+secret,0],
]) {
 assert.equal(classifyReadRefusal(message),code);
 assert.equal(classifyReadRefusal(JSON.stringify(message)),code);
}
assert.equal(classifyReadRefusal(JSON.stringify({error:'read-generation-changed: '+secret})),0);
assert.equal(classifyReadRefusal(JSON.stringify(['document transfer state busy'])),0);
const answer=(body,status=400,header=String(Buffer.byteLength(body)))=>({status:()=>status,headerValue:async()=>header,body:async()=>Buffer.from(body)});
const good=await readRefusalSignal(answer(JSON.stringify('read-generation-changed: '+secret)));
assert.equal(good.error_signal_code,1);assert(good.error_body_bytes>0);
assert(!JSON.stringify(good).includes('SECRET'));
for(const [status,code] of [[401,8],[403,9]]){
 const reply=answer(secret,status);reply.headerValue=()=>{throw Error('must not read authorization body');};
 assert.equal((await readRefusalSignal(reply)).error_signal_code,code);
}
for(const [header,code] of [[null,10],['bad',10],['-1',10],['1, 1',10],['65537',11]]){
 const reply=answer(secret,400,header);reply.body=()=>{throw Error('unbounded body read');};
 assert.equal((await readRefusalSignal(reply)).error_signal_code,code);
}
const unreadable=answer(secret);unreadable.body=async()=>{throw Object.assign(new Error(secret),{name:'TypeError'});};
assert.deepEqual(await readRefusalSignal(unreadable),{error_signal_code:12,error_body_bytes:-1,error_inspect_type_code:3});
assert.equal((await readRefusalSignal(answer('a',400,'2'))).error_signal_code,13);
const invalid=answer('a');invalid.body=async()=>Buffer.from([255]);
assert.equal((await readRefusalSignal(invalid)).error_signal_code,14);
const boundary=answer('x'.repeat(65536));assert.equal((await readRefusalSignal(boundary)).error_body_bytes,65536);
assert.equal((await readRefusalSignal(answer(''))).error_signal_code,0);
console.log('Static read refusal codes, bounded inspection and privacy regressions passed; no app launched');
