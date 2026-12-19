// Actual API dispatch with real AbortSignals and lifecycle events. No browser,
// product build, user data, fake success, or error-message allowlist.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {stripTypeScriptTypes} from 'node:module';
const source=await readFile(process.env.KHOR_API_SOURCE??new URL('../src/api.ts',import.meta.url),'utf8');
let createPageReadLifetime;
try{const raw=await readFile(new URL('../src/lib/page-read-lifetime.ts',import.meta.url),'utf8');createPageReadLifetime=new Function(stripTypeScriptTypes(raw).replaceAll('export ','')+';return createPageReadLifetime;')();}
catch(error){if(error.code!=='ENOENT')throw error;createPageReadLifetime=()=>({request:(_command,signal,send)=>send(signal)});}
const start=source.indexOf('async function call<T>('),end=source.indexOf('\n/** Every workspace',start);assert(start>0&&end>start);
const dispatch=stripTypeScriptTypes(source.slice(start,end));
const host=new EventTarget(),pageReads=createPageReadLifetime(host),calls=[];
let send=async(_url,_headers,_args,signal)=>{calls.push({signal});return 'observed';};
const build=new Function('pageReads','post','bridge','bridgeHeaders','webKey','inApp','windowTransport','desktopCommands',dispatch+';return call;');
const api=build(pageReads,(...args)=>send(...args),null,()=>({}),null,false,undefined,new Set());
const bridgeApi=build(pageReads,(...args)=>send(...args),'http://owned.invalid',()=>({}),null,false,undefined,new Set());
await api('sessions');const initial=calls.at(-1).signal;
assert(initial instanceof AbortSignal,'page reads must belong to a page lifecycle');
host.dispatchEvent(new Event('visibilitychange'));await api('devices');assert(!calls.at(-1).signal.aborted,'ordinary hidden/background polling stays usable');
let readSignal,release;
send=async(_url,_headers,_args,signal)=>{readSignal=signal;await new Promise(resolve=>release=resolve);return 'received';};
const pending=api('sessions');host.dispatchEvent(new Event('pagehide'));
assert.equal(readSignal.aborted,true,'pagehide cancels active reads before hidden effects can reissue');release();await assert.rejects(pending,error=>error.name==='AbortError');
for(const command of ['usage','sessions','devices','session_drafts','day_strips','face_here','backend_probe','history_page']){
 let entered=false;send=async()=>{entered=true;return 'unexpected';};
 await assert.rejects(api(command),error=>error.name==='AbortError');assert(!entered,'departed document entered transport: '+command);
 await assert.rejects(bridgeApi(command),error=>error.name==='AbortError');assert(!entered);
}
const caller=new AbortController();let writeSignal;
send=async(_url,_headers,_args,signal)=>{writeSignal=signal;return 'real receipt';};
for(const command of ['write_text','session_draft_edit','chat_say','session_import','history_cancel','dirs_leave','future_unknown_command']){
 assert.equal(await api(command,{fixture:true},caller.signal),'real receipt');assert.equal(writeSignal,caller.signal,'pagehide must not silently cancel writes, cleanup, or unknown commands');
}
host.dispatchEvent(new Event('pageshow'));await api('sessions');const restored=writeSignal;assert(restored instanceof AbortSignal&&!restored.aborted&&restored!==initial,'bfcache restore needs a new live read generation');
const stopped=new AbortController();stopped.abort(new Error('caller left'));let entered=false;send=async()=>{entered=true;};
await assert.rejects(api('sessions',undefined,stopped.signal),error=>error.name==='AbortError');assert(!entered);
const timeout=new AbortController();timeout.abort(new DOMException('timeout','TimeoutError'));await assert.rejects(api('sessions',undefined,timeout.signal),error=>error.name==='TimeoutError');
host.dispatchEvent(new Event('pagehide'));host.dispatchEvent(new Event('pageshow'));send=async(_url,_headers,_args,signal)=>{assert(!signal.aborted);return 'fresh';};assert.equal(await bridgeApi('sessions'),'fresh');
let finishWrite;send=async(_url,_headers,_args,signal)=>{writeSignal=signal;return new Promise(resolve=>finishWrite=resolve);};
const writing=api('write_text',{fixture:true},caller.signal);host.dispatchEvent(new Event('pagehide'));assert.equal(writeSignal,caller.signal);assert(!writeSignal.aborted);finishWrite('confirmed disk receipt');assert.equal(await writing,'confirmed disk receipt','active save must not be silently retired with reads');
host.dispatchEvent(new Event('pageshow'));let finishOld;send=async()=>new Promise(resolve=>finishOld=resolve);const old=api('devices');host.dispatchEvent(new Event('pagehide'));host.dispatchEvent(new Event('pageshow'));finishOld('stale');await assert.rejects(old,error=>error.name==='AbortError','restoring a page must not revive its previous generation');
console.log('PASS pagehide blocks only page reads, visibility stays live, bfcache restores, caller cancellation/timeouts and real write receipts survive');
