// Controlled geometry regression, not browser/native acceptance or fake clock proof.
import assert from 'node:assert/strict';
import {runInNewContext} from 'node:vm';
import {installRailLayout,railLayoutReady} from './installed-gui/rail-layout.mjs';
import './check-installed-takeover-refusal.mjs';
let at=0,active='private-turn-a',busy=0;
const listeners=new Map(),rows=[0,1].map(index=>({dataset:{historyEntry:'private-row-'+index},textContent:'private synthetic text',top:20+index*100,height:80,
 hasAttribute:()=>false,querySelector:()=>null,getBoundingClientRect(){return{top:this.top,bottom:this.top+this.height,height:this.height};}}));
const view={scrollTop:100,scrollHeight:1000,clientHeight:600,firstElementChild:{},getClientRects:()=>[1],
 getBoundingClientRect:()=>({top:0,bottom:600,height:600,width:640}),closest:()=>({style:{getPropertyValue:()=>''}}),
 querySelectorAll:selector=>selector==='[aria-busy=true]'?Array(busy).fill({}):rows,
 addEventListener:(name,fn)=>listeners.set(name,fn),removeEventListener:name=>listeners.delete(name)};
const rail={getClientRects:()=>[1],querySelector:()=>({dataset:{turnIndexEntry:active}}),querySelectorAll:selector=>selector==='[aria-busy=true]'?[]:[{},{}]};
const window={},document={fonts:{status:'loaded'},querySelector:()=>null,querySelectorAll:selector=>selector==='[data-chat-scroll]'?[view]:[rail]};
class Observer{observe(){}disconnect(){}}
runInNewContext('('+installRailLayout.toString()+')()',{window,document,performance:{now:()=>at},ResizeObserver:Observer,MutationObserver:Observer,requestAnimationFrame:()=>1,cancelAnimationFrame:()=>{}});
const sample=()=>window.__rc44RailLayout.sample();
let prior=sample();at=1500;let current=sample();assert(railLayoutReady(prior,current));
// Same measured anchor, but active-turn identity changes: old anchor-only
// readiness would pass; the actual observer's combined signature must reset.
prior=current;active='private-turn-b';at=1600;current=sample();assert.equal(current.anchorTop,prior.anchorTop);assert(!railLayoutReady(prior,current));
prior=current;at=3100;current=sample();assert(railLayoutReady(prior,current));
prior=current;rows[1].height+=20;at=3200;current=sample();assert.equal(current.anchorTop,prior.anchorTop);assert(!railLayoutReady(prior,current));
busy=1;at=5000;assert.equal(sample().ready,false);busy=0;
rows[1].textContent='';at=5100;current=sample();assert.equal(current.pendingVisibleEmpty,1);assert(!current.ready);rows[1].textContent='synthetic';
view.scrollTop+=30;listeners.get('scroll')();at=5200;current=sample();assert.equal(current.scrollRevision,1);assert.equal(current.scrollTop,130);
at=6800;current=sample();assert(railLayoutReady(sample(),current));
const fixed=window.__rc44RailLayout.fix();assert.equal(fixed.entry,'private-row-0');
rows.shift();at=6900;current=sample();assert.equal(current.anchorPresent,false,'missing fixed row must never choose another anchor');
const report=window.__rc44RailLayout.stop();assert.equal(listeners.size,0);assert.equal(window.__rc44RailLayout,undefined);
assert(!JSON.stringify(report).includes('private'));assert(report.observations.every(row=>Object.values(row).every(value=>Number.isFinite(value)||typeof value==='boolean'||value===null)));
console.log('PASS real readiness signature: current/other-row/pending/scroll, fixed anchor loss, numeric privacy and cleanup');
