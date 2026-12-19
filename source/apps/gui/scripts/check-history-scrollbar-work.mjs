// Controlled hook lifecycle: counts source reads, subscriptions and pending
// callbacks. This does not claim browser layout or native frame performance.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
const source=readFileSync(new URL('../src/components/history/HistoryScrollbar.tsx',import.meta.url),'utf8');
const body=stripTypeScriptTypes(source.slice(source.indexOf('  const track ='),source.indexOf('\n  const position = preview')),{mode:'strip'});
let serial=0,frameQueue=new Map(),reads=0,styles=0,subscriptions=0,disconnects=0;
const raf=fn=>{frameQueue.set(++serial,fn);return serial;};
const cancel=id=>frameQueue.delete(id);
const tasks=new Map();
const defer=fn=>{tasks.set(++serial,fn);return serial;};
const drain=queue=>{const callbacks=[...queue.values()];queue.clear();for(const fn of callbacks)fn();};
const flush=()=>{drain(frameQueue);drain(tasks);};
const viewportSource=readFileSync(new URL('../src/lib/history-viewport.ts',import.meta.url),'utf8');
const frameSource=stripTypeScriptTypes(viewportSource.slice(viewportSource.indexOf('type Entries =')),{mode:'strip'}).replaceAll('export ','');
const sample=(view,latest,entries)=>{reads++;return {...view.sample,tail:latest&&view.tail,entry:entries[0]};};
const frame=Function('requestAnimationFrame','cancelAnimationFrame','historyViewport','setTimeout','clearTimeout',frameSource+';return historyViewportFrame;')(raf,cancel,sample,defer,id=>tasks.delete(id));
const observers=[];
class Observer {constructor(fn){this.fn=fn;observers.push(this);subscriptions++;}observe(){}unobserve(){}disconnect(){disconnects++;}}
const pane={scrollTop:60,tail:false,firstElementChild:{},sample:{from:20,to:40},listeners:new Set(),
 addEventListener(type,fn){if(type==='scroll')this.listeners.add(fn);},removeEventListener(type,fn){this.listeners.delete(fn);}};
const rail={clientHeight:200};
let hooks=[],index=0,effects=[];
const useRef=value=>hooks[index++]??=( {current:value} );
const useState=value=>{const i=index++;if(!hooks[i])hooks[i]={value};return[hooks[i].value,next=>{hooks[i].value=typeof next==='function'?next(hooks[i].value):next;}];};
const useLayoutEffect=(fn,deps)=>{const i=index++,old=hooks[i];if(!old||!deps||deps.some((value,j)=>!Object.is(value,old.deps?.[j]))){effects.push(()=>{old?.cleanup?.();hooks[i]={deps,cleanup:fn()};});}};
const renderBody=Function('useRef','useState','useLayoutEffect','historyViewport','historyViewportFrame','ResizeObserver','getComputedStyle','clamp','scroller','history','entries','total',body+';return {track,thumb,bar};');
let props={scroller:{current:pane},history:{latest:false,older:'cursor-a',pages:[]},entries:['entry-a'],total:100};
const render=(commit=true)=>{index=0;const result=renderBody(useRef,useState,useLayoutEffect,sample,frame,Observer,()=>{styles++;return{minHeight:'10'};},v=>Math.min(1,Math.max(0,v)),props.scroller,props.history,props.entries,props.total);if(!commit){effects.length=0;return;}result.track.current=rail;result.thumb.current={};for(const effect of effects.splice(0))effect();return result;};
render();flush();
const initial={reads,styles,subscriptions};
for(let i=0;i<30;i++){props={...props,history:{...props.history,pages:[i],older:'opaque-'+i}};render();}
assert.equal(reads,initial.reads,'opaque cursor/page metadata changes alone cannot force a viewport layout read');
assert.equal(subscriptions,initial.subscriptions,'same mounted pane keeps one observer and scroll listener');
// Several source commits before one paint must read the latest DOM once.
for(let i=0;i<30;i++){props={...props,entries:['entry-'+i],total:100+i};render();}
assert.equal(reads,initial.reads,'source commits schedule a shared read instead of forcing layout inside each commit');
const peer=frame(pane,read=>read(props.history.latest,props.entries));peer.schedule();flush();
assert.equal(reads,initial.reads+1,'turn rail and scrollbar share the same latest source sample');
let state=render().bar;assert.equal(state.position,20/(129-20));assert.equal(state.height,200*20/129);
// A concurrent render that is discarded cannot change the active scroll listener.
const committed=props;
props={...props,total:1000,entries:['not-committed']};
render(false);
props=committed;
// Native scroll, resize and edge updates retain live geometry and bounds.
pane.sample={from:40,to:80};for(const listener of pane.listeners)listener();flush();state=render().bar;assert.equal(state.position,40/(129-40));
rail.clientHeight=300;observers.at(-1).fn();flush();state=render().bar;assert.equal(state.height,300*40/129);
props={...props,history:{...props.history,older:null}};pane.scrollTop=0;render();flush();assert.equal(render().bar.position,0);
props={...props,history:{...props.history,latest:true}};pane.tail=true;render();flush();assert.equal(render().bar.position,1);
const beforeCleanup=reads;for(const listener of pane.listeners)listener();assert(frameQueue.size>0);drain(frameQueue);assert.equal(tasks.size,1);
for(const hook of hooks)hook?.cleanup?.();assert.equal(tasks.size,0);flush();assert.equal(reads,beforeCleanup);assert.equal(pane.listeners.size,0);assert.equal(disconnects,1);
console.log(JSON.stringify({metadataCommits:30,sourceCommits:30,sourceReads:1,subscriptions,disconnects,styles,passed:true}));
