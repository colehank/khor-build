// Source-only replay of the pinned SDK's actual rehearsal scheduler. No build,
// DOM, screenshots, user data or claims about native frame performance.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {stripTypeScriptTypes} from 'node:module';
const sdk=readFileSync(process.argv[2]??new URL('../node_modules/glisse/dist/index.js',import.meta.url),'utf8');
const config=readFileSync(new URL('../vite.config.ts',import.meta.url),'utf8');
const declaration=name=>{
 const start=config.indexOf('function '+name+'(');
 return start<0?'':config.slice(start,config.indexOf('\n}',start)+2);
};
const pluginStart=config.indexOf('const contextMenuGesture:');
const pluginCode=config.slice(pluginStart,config.indexOf('\n};',pluginStart)+3);
const plugin=Function('createHash',stripTypeScriptTypes(declaration('scopeGlisseSelectors')+'\n'+declaration('deferGlisseRehearsal')+'\n'+pluginCode,{mode:'strip'})+';return contextMenuGesture;')(createHash);
const transform=(code,id='/fixture/node_modules/glisse/dist/index.js')=>plugin.transform.call({error(message){throw Error(message);}},code,id);
const candidate=transform(sdk);
assert.equal(transform(sdk,'/fixture/glisse/dist/index.js?raw'),null);
assert.equal(transform(sdk,'/fixture/glisse/dist/index.cjs'),null);
assert.equal(transform(sdk,'/fixture/other/dist/index.js'),null);
assert.equal(transform(sdk,'/fixture/glisse/dist/index.js?v=abc123'),candidate);
assert.throws(()=>transform(sdk+'\n'),/Recheck the Glisse/,'changed SDK is still rejected by its complete entry digest');
const start=candidate.indexOf('const line = [];'),end=candidate.indexOf('// src/internal/press.ts',start);
assert(start>0&&end>start,'actual SDK scheduler boundary exists');
const scheduler=candidate.slice(start,end);
let checks=0;
function harness({observer=true}={}){
 let serial=0,reads=0,attempts=0,draws=0,ends=0,now=0;
 const idle=new Map(),timers=new Map(),observers=[],pending=new Set(),listeners=new Map(),signals={backdrop:new Set(),theme:new Set(),press:new Set()};
 const subscribe=kind=>fn=>{signals[kind].add(fn);return()=>signals[kind].delete(fn);};
 const whenCalm=fn=>{idle.set(++serial,fn);const id=serial;return()=>idle.delete(id);};
 const document={hidden:false,addEventListener(type,fn){if(!listeners.has(type))listeners.set(type,new Set());listeners.get(type).add(fn);},removeEventListener(type,fn){listeners.get(type)?.delete(fn);}};
 class ResizeObserver {constructor(fn){this.fn=fn;this.connected=false;observers.push(this);}observe(control){this.control=control;this.connected=true;}disconnect(){this.connected=false;}}
 const rehearsing=Function('whenCalm','unseen','ResizeObserver','document','window','clearTimeout','performance','onBackdropChange','onThemeChange','onPress',scheduler+';return rehearsing;')(
  whenCalm,control=>{reads++;return!control.visible;},observer?ResizeObserver:undefined,document,
  {setTimeout(fn,delay){timers.set(++serial,{fn,at:now+delay});return serial;}},id=>timers.delete(id),{now:()=>now},subscribe('backdrop'),subscribe('theme'),subscribe('press'));
 const mount=(control={visible:true},kind='kind-a')=>{
  let done=null;
  control.isConnected=true;
  const readKind=()=>{
   assert(control.isConnected,'kind must not read a detached ref');
   return kind;
  };
  const stop=rehearsing(finish=>{attempts++;if(!control.visible||control.disabled||control.quiet)return finish();draws++;done=finish;pending.add(control);},()=>{ends++;done=null;pending.delete(control);},readKind,control);
  return {stop,control,observer:observers.at(-1),finish(drew=true){assert(done,'a real rehearsal is under way');const complete=done;done=null;pending.delete(control);complete(drew);}};
 };
 const flushIdle=()=>{for(const [id,fn]of [...idle]){idle.delete(id);fn();}};
 const flushTimers=()=>{now+=10000;for(const [id,{fn}]of [...timers]){timers.delete(id);fn();}};
 const emit=name=>{for(const fn of signals[name])fn();};
 const visibility=()=>{for(const fn of listeners.get('visibilitychange')??[])fn();};
 return {mount,flushIdle,flushTimers,emit,visibility,document,idle,timers,pending,signals,observers,get reads(){return reads;},get draws(){return draws;},get attempts(){return attempts;},get ends(){return ends;}};
}
{
 const h=harness(),a=h.mount();h.flushIdle();assert.equal(h.draws,1,'initial drawing does not wait for the first observer delivery');a.finish();
 a.observer.fn();a.stop.retry();assert.equal(h.idle.size,0,'first delivery after a completed first lift cannot repeat it');a.stop();checks+=2;
}
{
 const h=harness(),a=h.mount();
 assert.equal(h.reads,0,'mount must not force a synchronous layout before the first observer delivery');checks++;
 a.observer.fn();a.stop.retry();assert.equal(h.idle.size,1,'first visible delivery deduplicates initial queued work');
 h.flushIdle();assert.equal(h.draws,1);a.observer.fn();a.stop.retry();assert.equal(h.idle.size,0,'no duplicate while running');
 a.finish();a.observer.fn();a.stop.retry();assert.equal(h.idle.size,0,'completed kind is not repeated');
 const b=h.mount();h.flushIdle();b.observer.fn();assert.equal(h.draws,1,'another mounted control shares the completed kind');
 a.stop();b.stop();const c=h.mount();h.flushIdle();assert.equal(h.draws,2,'last owner cleanup releases the completed kind');c.finish();c.stop();checks+=6;
}
{
 const h=harness(),a=h.mount({visible:false});h.flushIdle();assert.equal(h.draws,0);a.observer.fn();assert.equal(h.idle.size,0);
 a.control.visible=true;a.observer.fn();a.observer.fn();assert.equal(h.idle.size,1,'hidden to visible queues exactly once');h.flushIdle();assert.equal(h.draws,1);a.finish();
 a.control.visible=false;a.observer.fn();a.control.visible=true;a.observer.fn();assert.equal(h.idle.size,0,'completed kind stays deduplicated after hide/show');a.stop();checks+=5;
}
for(const gate of ['disabled','quiet']){
 const h=harness(),a=h.mount({visible:true,[gate]:true});h.flushIdle();assert.equal(h.draws,0);
 a.observer.fn();h.flushIdle();assert.equal(h.draws,0,'first observer delivery cannot bypass '+gate);
 a.control[gate]=false;a.stop.retry();a.stop.retry();assert.equal(h.idle.size,1,'existing enable/retry path remains deduplicated');h.flushIdle();assert.equal(h.draws,1);a.finish();a.stop();checks+=4;
}
{
 const h=harness(),a=h.mount(),b=h.mount({visible:true},'kind-b');a.observer.fn();b.observer.fn();b.stop.retry();assert.equal(h.idle.size,1);
 h.flushIdle();assert.equal(h.draws,1);a.finish();assert.equal(h.idle.size,1);h.flushIdle();assert.equal(h.draws,2,'different kinds retain serialized first lifts');b.finish();a.stop();b.stop();checks+=4;
}
{
 const h=harness(),a=h.mount();h.flushIdle();a.finish();h.emit('theme');h.emit('backdrop');a.observer.fn();a.stop.retry();assert.equal(h.timers.size,1,'existing settle timer survives first observer delivery');assert.equal(h.idle.size,0);
 h.flushTimers();h.flushIdle();assert.equal(h.draws,2,'theme/backdrop invalidation still rehearses');h.emit('press');assert.equal(h.pending.size,0,'press cancels the active first lift');h.flushIdle();assert.equal(h.draws,3);a.finish();
 h.document.hidden=true;h.visibility();assert.equal(h.timers.size,0,'hiding the document does not rehearse');
 h.document.hidden=false;h.visibility();assert.equal(h.timers.size,1,'showing the document retains the settle/rehearsal path');h.flushTimers();h.flushIdle();assert.equal(h.draws,4);a.finish();
 h.emit('theme');a.stop();assert.equal(h.idle.size,0);assert.equal(h.timers.size,0);assert.equal(h.pending.size,0);assert.equal(a.observer.connected,false);
 a.observer.fn();a.stop.retry();assert.equal(h.idle.size,0,'late observer/retry after cleanup cannot restart');for(const values of Object.values(h.signals))assert.equal(values.size,0);checks+=13;
}
{
 const h=harness(),a=h.mount();a.stop();h.flushIdle();assert.equal(h.draws,0,'unmount before idle cancels initial work');a.observer.fn();h.flushIdle();assert.equal(h.draws,0);checks+=2;
 const noObserver=harness({observer:false}),b=noObserver.mount();noObserver.flushIdle();assert.equal(noObserver.draws,1,'initial drawing does not depend on ResizeObserver support');b.finish();b.stop();checks++;
 const active=harness(),c=active.mount();active.flushIdle();c.stop();assert.equal(active.pending.size,0,'unmount cancels the running first lift too');checks++;
}
{
 // React clears refs and removes the node before the passive effect is cleaned up.
 const h=harness(),removed=h.mount(),next=h.mount();
 removed.control.isConnected=false;
 h.flushIdle();
 assert.equal(h.attempts,0,'disconnected control cannot start drawing');
 assert.equal(h.idle.size,1,'the next control still gets its turn');
 removed.stop();
 h.flushIdle();
 assert.equal(h.draws,1,'the next control can draw the same kind');
 next.finish();next.stop();assert.equal(h.idle.size,0);checks+=4;
}
const before='\t\tlet was = !unseen(control);',after='\t\tlet was = false;';
const lookup='const of = kind();',guard='if (!control?.isConnected) return pass(go);\n\t\t\t'+lookup;
assert.equal(sdk.split(lookup).length,2,'one upstream idle kind lookup');
assert.equal(scheduler,sdk.slice(sdk.indexOf('const line = [];'),sdk.indexOf('// src/internal/press.ts',sdk.indexOf('const line = [];'))).replace(before,after).replace(lookup,guard));
const scope=Function(stripTypeScriptTypes(declaration('scopeGlisseSelectors'),{mode:'strip'})+';return scopeGlisseSelectors;')();
const oldTransformed=scope(sdk).replace('pressed.current = document.activeElement;','if (event.isPrimary) held.current = -Infinity;\n\t\t\tpressed.current = document.activeElement;');
assert.equal(sdk.split(before).length,2,'one upstream rehearsal initializer');
assert.equal(candidate,oldTransformed.replace(before,after).replace(lookup,guard),'every byte outside both rehearsal edits retains existing transformations and animation code');
console.log(JSON.stringify({checks,initialLayoutReads:0,passed:true}));
