// Controlled production hook execution: transport, React scheduling and timers
// are boundaries. No native app, user data, compiler or browser is started.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { stripTypeScriptTypes } from 'node:module';
import { pollQueue } from '../src/lib/poll-queue.ts';

const legacy = process.argv.includes('--legacy');
const base = '48b46374e';
const sourceRef=process.argv.find(arg=>arg.startsWith('--source-ref='))?.slice('--source-ref='.length);
let source = sourceRef?execFileSync('git',['show',sourceRef+':apps/gui/src/hooks/use-shell-readings.ts'],{encoding:'utf8'}):readFileSync(new URL('../src/hooks/use-shell-readings.ts', import.meta.url), 'utf8');
if (legacy) {
  // Execute the original App effects and refresh without maintaining a mock of
  // their policy. Fixed baseline is the RC43 B worktree's starting commit.
  const app = execFileSync('git', ['show', base + ':apps/gui/src/App.tsx'], { encoding: 'utf8' }).replace(/\r\n/g,'\n');
  const constants = app.slice(app.indexOf('const POLL_MS'), app.indexOf('/** How long the quit waits'));
  const effects = app.slice(app.indexOf('  // **Telling the resident'), app.indexOf('  // Also covers tab switching'));
  const refresh = app.slice(app.indexOf('  const refresh = useCallback(async () => {'), app.indexOf('\n\n\n', app.indexOf('  const refresh = useCallback(async () => {')));
  source = `${constants}\nexport function useShellReadings({arrangeBy,hidden,woken,locked,watchDevices,onSessions}) {
    const [rawRows,setRows]=useState([]),[devices,setDevices]=useState([]);
    const [rowsRead,setRowsRead]=useState(false),[devicesRead,setDevicesRead]=useState(false),[sessionReadError,setSessionReadError]=useState(null);
    const sessionRequest=useRef(0),sessionApplied=useRef(0);
    const pollSessions=useMemo(pollQueue,[arrangeBy]),pollDevices=useMemo(pollQueue,[]);
    const lock={locked},landing=watchDevices?'devices':'sessions',announceFinished=onSessions;
    ${effects}\n${refresh}\nreturn {rawRows,devices,rowsRead,devicesRead,sessionReadError,refresh};
  }`;
}
if(process.argv.includes('--crlf'))source=source.replace(/\r?\n/g,'\r\n');
source=source.replace(/\r\n/g,'\n');
source = stripTypeScriptTypes(source.replace(/^import .*;\n/gm, ''));
const reactNames = 'useState,useRef,useEffect,useLayoutEffect,useMemo,useCallback';
const apiNames = 'fetchSessions,fetchDevices,faceHere,syncNow,syncSessionDrafts,BackendUnavailable,inspectBackendReadFailure';
source = `const {readPerformance,readPerformanceRequest}=globalThis.__shellPerformance;const {${reactNames}}=globalThis.__shellHooks;const {${apiNames}}=globalThis.__shellApi;const {pollQueue}=globalThis.__shellReal;const HIDDEN_MS=10000;\n` + source;
const deferred=()=>{let resolve,reject;const promise=new Promise((yes,no)=>{resolve=yes;reject=no;});return {promise,resolve,reject};};
let active;
globalThis.__shellHooks={
  useState(initial){const h=active,i=h.cursor++;h.slots[i]??={value:typeof initial==='function'?initial():initial};return [h.slots[i].value,value=>{if(h.closed){h.lateSets++;return;}h.slots[i].value=typeof value==='function'?value(h.slots[i].value):value;}];},
  useRef(initial){const h=active,i=h.cursor++;return h.slots[i]??={current:initial};},
  useMemo(run,deps){const h=active,i=h.cursor++;if(!h.slots[i]||deps.some((d,j)=>!Object.is(d,h.slots[i].deps[j])))h.slots[i]={value:run(),deps};return h.slots[i].value;},
  useCallback(run,deps){return globalThis.__shellHooks.useMemo(()=>run,deps);},
  useEffect(run,deps){const h=active,i=h.cursor++;if(!h.slots[i]||deps.some((d,j)=>!Object.is(d,h.slots[i].deps[j])))h.effects.push(()=>{h.slots[i]?.cleanup?.();h.slots[i]={deps,cleanup:run()};});},
  useLayoutEffect(run,deps){return globalThis.__shellHooks.useEffect(run,deps);},
};
class BackendUnavailable extends Error {}
const transport={};
globalThis.__shellApi=Object.fromEntries(apiNames.split(',').map(name=>[name,name==='BackendUnavailable'?BackendUnavailable:(...args)=>transport[name](...args)]));
globalThis.__shellReal={pollQueue};
globalThis.__shellPerformance={readPerformanceRequest(){return window.__sampling?++window.__perfSerial:0},readPerformance(stage,facts,request){window.__perfRecords.push({stage,facts,request})}};
const {useShellReadings}=await import('data:text/javascript;base64,'+Buffer.from(source).toString('base64'));
const originals={window:globalThis.window,setInterval:globalThis.setInterval,clearInterval:globalThis.clearInterval,setTimeout:globalThis.setTimeout,clearTimeout:globalThis.clearTimeout};
const turns=async()=>{for(let i=0;i<30;i++)await Promise.resolve();};
let timerId=0;
function mount(overrides={}){
  const timers=new Map(),frames=new Map(),events=new Map(),dispatched=[],sessions=[],devices=[],faces=[],announced=[],syncs=[];
  globalThis.window={__sampling:overrides.sampling===true,__perfSerial:0,__perfRecords:[],requestAnimationFrame(fn){const id=++timerId;frames.set(id,fn);return id},cancelAnimationFrame(id){frames.delete(id)},addEventListener(name,fn){let handlers=events.get(name);if(!handlers){handlers=new Set();events.set(name,handlers)}handlers.add(fn)},removeEventListener(name,fn){events.get(name)?.delete(fn);if(events.get(name)?.size===0)events.delete(name)},dispatchEvent(event){dispatched.push(event.type);for(const fn of [...events.get(event.type)??[]])fn(event);return true},setInterval(fn,ms){const id=++timerId;timers.set(id,{fn,ms,interval:true});return id;},clearInterval(id){timers.delete(id);},setTimeout(fn,ms){const id=++timerId;timers.set(id,{fn,ms});return id;},clearTimeout(id){timers.delete(id);}};
  globalThis.setInterval=window.setInterval;globalThis.clearInterval=window.clearInterval;globalThis.setTimeout=window.setTimeout;globalThis.clearTimeout=window.clearTimeout;
  transport.fetchSessions=(order,signal)=>{const d=deferred();sessions.push({...d,order,signal});return d.promise;};
  transport.fetchDevices=()=>{const d=deferred();devices.push(d);return d.promise;};
  transport.inspectBackendReadFailure=async error=>error?.name==='AbortError'?null:{message:error instanceof Error?error.message:String(error),unavailable:error instanceof BackendUnavailable,kind:error instanceof BackendUnavailable?'unreachable':'business'};
  transport.faceHere=async value=>{faces.push(value);};transport.syncNow=async()=>{syncs.push(true);};transport.syncSessionDrafts=()=>{};
  const h={slots:[],cursor:0,effects:[],closed:false,lateSets:0,options:{arrangeBy:'recent',hidden:false,woken:0,locked:false,watchDevices:false,onSessions:rows=>announced.push(rows),...overrides},
    render(change={}){Object.assign(h.options,change);h.cursor=0;h.effects=[];active=h;h.value=useShellReadings(h.options);active=null;for(const effect of h.effects)effect();return h.value;},
    close(){h.closed=true;for(const slot of h.slots)slot?.cleanup?.();},
    async flush(){await turns();if(!h.closed)h.render();},
    beat(ms){for(const t of [...timers.values()])if(t.interval&&t.ms===ms)t.fn();},
  };
  h.render();return Object.assign(h,{sessions,devices,faces,announced,timers,syncs,events,dispatched,frames,paint(){for(const [id,fn]of [...frames]){frames.delete(id);fn(performance.now())}}});
}
const results=[];
const reported=[];const reportError=console.error;console.error=(...args)=>reported.push(args);
async function check(name,run){let f;try{await run(value=>f=value);if(f){f.close();assert.equal(f.timers.size,0,'owner must release every timer');}results.push({name,pass:true});}catch(error){results.push({name,pass:false,error:String(error)});}finally{f?.close();}}
try {
  await check('stale effect failure cannot overwrite current diagnostics',async own=>{
    const f=mount();own(f);await f.flush();const first=f.sessions[0];f.render({arrangeBy:'name'});await f.flush();
    f.sessions.at(-1).resolve([{id:'current'}]);await f.flush();first.reject(new BackendUnavailable('obsolete'));await f.flush();
    assert.equal(window.__sessionReadError,undefined);assert.equal(f.value.sessionReadError,null);assert.equal(f.value.rawRows[0].id,'current');
  });
  await check('refresh cannot commit after lock',async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([]);f.devices[0].resolve([]);await f.flush();
    const refresh=f.value.refresh();await f.flush();const sessions=f.sessions.at(-1),devices=f.devices.at(-1);
    f.render({locked:true});sessions.resolve([{id:'private'}]);devices.resolve([{id:'private'}]);await refresh;await f.flush();
    assert.deepEqual(f.value.rawRows,[]);assert.deepEqual(f.value.devices,[]);
  });
  await check('refresh cannot commit after rearrangement or unmount',async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([]);f.devices[0].resolve([]);await f.flush();
    const refresh=f.value.refresh();await f.flush();const old=f.sessions.at(-1),oldDevices=f.devices.at(-1);
    f.render({arrangeBy:'name'});await f.flush();old.resolve([{id:'old-order'}]);oldDevices.resolve([]);await refresh;await f.flush();assert.deepEqual(f.value.rawRows,[]);
    const pending=f.value.refresh();await f.flush();const late=f.sessions.at(-1),lateDevices=f.devices.at(-1);f.close();late.resolve([]);lateDevices.resolve([]);await pending;assert.equal(f.lateSets,0);
  });
  for (const departure of ['lock','sort','unmount']) await check('delayed old refresh starts only in current committed policy: '+departure,async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([]);f.devices[0].resolve([]);await f.flush();
    const oldRefresh=f.value.refresh;
    if(departure==='unmount')f.close();else f.render(departure==='lock'?{locked:true}:{arrangeBy:'name'});
    await f.flush();
    // Settle the valid new-order poll before the old pinSession.then callback
    // runs, so any further transport belongs to that delayed invocation.
    if(departure==='sort'){f.sessions.at(-1).resolve([]);await f.flush();}
    const sessionsBefore=f.sessions.length,devicesBefore=f.devices.length;
    const work=oldRefresh();await f.flush();
    for(const request of f.sessions.slice(sessionsBefore))request.resolve([{id:'delayed'}]);
    for(const request of f.devices.slice(devicesBefore))request.resolve([{id:'delayed'}]);
    await work;await f.flush();
    if(departure==='sort'){
      assert.equal(f.sessions.at(-1).order,'name','delayed callback must use current committed arrangement');
      assert.equal(f.value.refresh,oldRefresh,'refresh is a stable current-policy command');
      assert.equal(f.value.rawRows[0].id,'delayed');
    }else{
      assert.equal(f.syncs.length,0,'locked or unmounted callback must not start sync');
      assert.equal(f.sessions.length,sessionsBefore);assert.equal(f.devices.length,devicesBefore);
      assert.deepEqual(f.value.rawRows,[]);assert.deepEqual(f.value.devices,[]);assert.equal(f.lateSets,0);
    }
  });
  if (source.includes('const refreshDevices')) {
  await check('machine mutation refresh is immediate and ordered with device polling',async own=>{
    const f=mount({watchDevices:true});own(f);await f.flush();f.sessions[0].resolve([]);f.devices[0].resolve([]);await f.flush();
    const old=f.value.refreshDevices();await f.flush();assert.equal(f.syncs.length,0,'machine list must not wait for peer sync');
    const first=f.devices.at(-1);f.beat(2000);await f.flush();const current=f.devices.at(-1);assert.notEqual(first,current);
    current.resolve([{id:'current'}]);first.resolve([{id:'old'}]);await old;await f.flush();assert.equal(f.value.devices[0].id,'current');
  });
  for (const departure of ['lock','unmount']) await check('old machine refresh cannot start after '+departure,async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([]);f.devices[0].resolve([]);await f.flush();
    const old=f.value.refreshDevices;if(departure==='lock')f.render({locked:true});else f.close();await f.flush();
    const before=f.devices.length;await old();await f.flush();assert.equal(f.devices.length,before);assert.deepEqual(f.value.devices,[]);assert.equal(f.lateSets,0);
  });
  }
  await check('finish announcement uses current focus policy without a new read',async own=>{
    const calls=[];const f=mount({onSessions:()=>calls.push('old')});own(f);await f.flush();
    f.render({onSessions:()=>calls.push('current')});assert.equal(f.sessions.length,1);f.sessions[0].resolve([]);await f.flush();assert.deepEqual(calls,['current']);
  });
  await check('read pacing, follow-up and cleanup remain bounded',async own=>{
    const f=mount();own(f);await f.flush();assert.equal(f.sessions.length,1);assert.equal(f.devices.length,1);
    f.beat(2000);f.beat(2000);await f.flush();assert.equal(f.sessions.length,1);
    f.render({woken:1});f.render({woken:2});await f.flush();assert.equal(f.sessions.length,1);
    f.sessions[0].resolve([{id:'stale'}]);f.devices[0].resolve([]);await f.flush();assert.equal(f.sessions.length,2);assert.deepEqual(f.value.rawRows,[]);
    f.sessions[1].resolve([{id:'fresh'}]);f.devices.at(-1).resolve([]);await f.flush();assert.equal(f.value.rawRows[0].id,'fresh');
    const deviceCount=f.devices.length;f.render({arrangeBy:'name'});f.beat(10000);await f.flush();assert.equal(f.devices.length,deviceCount+1,'arrangement change must not strand the device reader');
    f.render({hidden:true});await f.flush();assert.equal([...f.timers.values()].filter(t=>t.interval).length,2);assert.equal(f.faces.at(-1),false);
    f.close();assert.equal(f.timers.size,0);
  });
  await check('busy retains rows, distinguishes backend failure and clears on success',async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([{id:'kept'}]);f.devices[0].resolve([]);await f.flush();
    f.beat(2000);await f.flush();f.sessions.at(-1).reject(Error('document transfer state busy'));await f.flush();assert.equal(f.value.sessionReadError,null,'a single transient read failure must not flash');
    f.beat(2000);await f.flush();f.sessions.at(-1).reject(Error('document transfer state busy'));await f.flush();assert.equal(f.value.sessionReadError.unavailable,false);assert.equal(f.value.rawRows[0].id,'kept');
    f.beat(2000);await f.flush();f.sessions.at(-1).reject(new BackendUnavailable('disconnected'));await f.flush();assert.equal(f.value.sessionReadError.unavailable,true);
    f.beat(2000);await f.flush();f.sessions.at(-1).resolve([{id:'recovered'}]);await f.flush();assert.equal(f.value.sessionReadError,null);assert.equal(window.__sessionReadError,undefined);
  });
  await check('cancelled list read is silent and leaving aborts transport',async own=>{
    const f=mount();own(f);await f.flush();const request=f.sessions[0];
    request.reject(new DOMException('cancelled','AbortError'));await f.flush();assert.equal(f.value.sessionReadError,null);
    f.beat(2000);await f.flush();const pending=f.sessions.at(-1);assert.equal(pending.signal.aborted,false);
    f.render({locked:true});assert.equal(pending.signal.aborted,true);pending.resolve([{id:'late'}]);await f.flush();assert.deepEqual(f.value.rawRows,[]);
  });
  await check('persistent failure reports one episode and ordinary polling recovers',async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([{id:'kept'}]);f.devices[0].resolve([]);await f.flush();const before=reported.length;
    for(let i=0;i<3;i++){f.beat(2000);await f.flush();f.sessions.at(-1).reject(Error('document transfer state busy'));await f.flush();}
    assert.equal(reported.length,before+1);assert.equal(f.value.rawRows[0].id,'kept');assert.equal(f.value.sessionReadError.unavailable,false);
    const same=f.value.sessionReadError;f.beat(2000);await f.flush();f.sessions.at(-1).reject(Error('document transfer state busy'));await f.flush();assert.equal(f.value.sessionReadError,same);
    f.beat(2000);await f.flush();f.sessions.at(-1).resolve([{id:'fresh'}]);await f.flush();assert.equal(f.value.sessionReadError,null);assert.equal(f.value.rawRows[0].id,'fresh');
  });
  await check('a delayed liveness probe cannot overwrite a newer refresh',async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([{id:'old'}]);f.devices[0].resolve([]);await f.flush();
    const probe=deferred();transport.inspectBackendReadFailure=()=>probe.promise;
    f.beat(2000);await f.flush();f.sessions.at(-1).reject(new BackendUnavailable('old failure'));await f.flush();
    const fresh=f.value.refresh();await f.flush();f.sessions.at(-1).resolve([{id:'fresh'}]);f.devices.at(-1).resolve([]);await fresh;await f.flush();
    probe.resolve({message:'old failure',unavailable:true,kind:'unreachable'});await f.flush();assert.equal(f.value.sessionReadError,null);assert.equal(window.__sessionReadError,undefined);assert.equal(f.value.rawRows[0].id,'fresh');
  });
  for(const kind of ['identity','permission']) await check(kind+' change clears previous identity and restarts once',async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([{id:'old-person'}]);f.devices[0].resolve([{id:'old-machine'}]);await f.flush();
    f.beat(10000);await f.flush();const oldDevices=f.devices.at(-1);
    transport.inspectBackendReadFailure=async()=>({message:'read access changed',unavailable:false,kind});
    f.beat(2000);await f.flush();f.sessions.at(-1).reject(Error('changed'));await f.flush();await f.flush();
    assert.deepEqual(f.value.rawRows,[]);assert.deepEqual(f.value.devices,[]);assert.equal(f.value.rowsRead,false);assert.equal(f.value.devicesRead,false);
    const after=f.sessions.length;assert.equal(after,3,'one new committed identity should immediately read again');
    f.sessions.at(-1).reject(Error('changed'));await f.flush();await f.flush();assert.equal(f.sessions.length,after,'persistent identity error must retain the ordinary bounded beat');
    oldDevices.resolve([{id:'old-machine-late'}]);await f.flush();assert.deepEqual(f.value.devices,[]);
    f.beat(2000);await f.flush();f.sessions.at(-1).resolve([{id:'new-person'}]);f.devices.at(-1).resolve([{id:'new-machine'}]);await f.flush();
    assert.equal(f.value.rawRows[0].id,'new-person');assert.equal(f.value.devices[0].id,'new-machine');assert.equal(f.value.sessionReadError,null);
  });
  await check('history authority event clears old rows and refreshes only after new commit',async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([{id:'old'}]);f.devices[0].resolve([]);await f.flush();
    window.dispatchEvent(new Event('khor:read-authority-changed'));window.dispatchEvent(new Event('khor:read-authority-changed'));await f.flush();await f.flush();
    assert.deepEqual(f.value.rawRows,[]);assert.equal(f.sessions.length,2);assert.equal(f.dispatched.filter(name=>name==='khor:read-authority-refreshed').length,0);
    f.sessions.at(-1).resolve([{id:'new',content_locator:'new-locator'}]);f.devices.at(-1).resolve([]);await turns();
    assert.equal(f.dispatched.filter(name=>name==='khor:read-authority-refreshed').length,0,'fetch resolution alone is not the new row commit');
    f.render();assert.equal(f.value.rawRows[0].id,'new');assert.equal(f.dispatched.filter(name=>name==='khor:read-authority-refreshed').length,1);
    f.close();assert.equal(f.events.size,0);
  });
  if (source.includes('beginReadSample')) {
  await check('disabled session sampling adds no frame or performance record',async own=>{
    const f=mount();own(f);await f.flush();f.sessions[0].resolve([{id:'row'}]);await f.flush();
    assert.equal(f.frames.size,0);assert.deepEqual(window.__perfRecords,[]);
  });
  await check('session sample ends only after list commit and its next frame',async own=>{
    const f=mount({sampling:true});own(f);await f.flush();
    const begin=window.__perfRecords[0];assert.equal(begin.stage,'sessions.read');assert.equal(begin.request,1);
    f.sessions[0].resolve([{id:'one'},{id:'two'}]);await turns();
    assert.equal(window.__perfRecords.length,1,'transport resolution is not a React commit');assert.equal(f.frames.size,0);
    f.render();assert.equal(f.frames.size,1);assert.equal(window.__perfRecords.length,1);
    f.paint();const end=window.__perfRecords.at(-1);assert.equal(end.stage,'sessions.commit');assert.equal(end.request,begin.request);
    assert.equal(end.facts.count,2);assert.equal(end.facts.result,'ready');assert.ok(end.facts.duration>=0);
    const before=f.sessions.length;f.render();assert.equal(f.sessions.length,before);assert.equal(f.frames.size,0);
  });
  for(const departure of ['lock','sort','hidden','authority','unmount']) await check('session paint sample cancels on '+departure,async own=>{
    const f=mount({sampling:true});own(f);await f.flush();f.sessions[0].resolve([{id:'row'}]);await f.flush();
    assert.equal(f.frames.size,1);
    if(departure==='unmount')f.close();else if(departure==='authority')window.dispatchEvent(new Event('khor:read-authority-changed'));else f.render(departure==='lock'?{locked:true}:departure==='sort'?{arrangeBy:'name'}:{hidden:true});
    await f.flush();f.paint();assert.ok(!window.__perfRecords.some(r=>r.stage==='sessions.commit'&&r.request===1));
    assert.equal(window.__perfRecords.find(r=>r.request===1&&r.facts.result)?.facts.result,'cancelled');
  });
  await check('manual refresh and hidden reads respect anonymous sampling scope',async own=>{
    const f=mount({sampling:true});own(f);await f.flush();f.sessions[0].resolve([]);f.devices[0].resolve([]);await f.flush();f.paint();
    const before=window.__perfRecords.length;const refresh=f.value.refresh();await f.flush();
    const begin=window.__perfRecords[before];assert.equal(begin.stage,'sessions.read');
    f.sessions.at(-1).resolve([{id:'fresh'}]);f.devices.at(-1).resolve([]);await refresh;await f.flush();f.paint();
    const end=window.__perfRecords.at(-1);assert.equal(end.stage,'sessions.commit');assert.equal(end.request,begin.request);assert.equal(end.facts.count,1);
    f.render({hidden:true});await f.flush();const hiddenCount=window.__perfRecords.length;f.sessions.at(-1).resolve([]);await f.flush();f.paint();assert.equal(window.__perfRecords.length,hiddenCount);
  });
  }
  await check('device refresh cannot replace a newer device poll',async own=>{
    const f=mount({watchDevices:true});own(f);await f.flush();f.sessions[0].resolve([]);f.devices[0].resolve([]);await f.flush();
    const refresh=f.value.refresh();await f.flush();const old=f.devices.at(-1),session=f.sessions.at(-1);
    f.beat(2000);await f.flush();const latest=f.devices.at(-1);assert.notEqual(old,latest);latest.resolve([{id:'latest'}]);session.resolve([]);old.resolve([{id:'old'}]);await refresh;await f.flush();assert.equal(f.value.devices[0].id,'latest');
  });
} finally {
  globalThis.window=originals.window;globalThis.setInterval=originals.setInterval;globalThis.clearInterval=originals.clearInterval;globalThis.setTimeout=originals.setTimeout;globalThis.clearTimeout=originals.clearTimeout;
}
console.error=reportError;
console.log(JSON.stringify({mode:legacy?'legacy '+base:sourceRef?'production source '+sourceRef:process.argv.includes('--crlf')?'production CRLF fixture':'production',results},null,2));
if(results.some(r=>!r.pass))process.exitCode=1;
