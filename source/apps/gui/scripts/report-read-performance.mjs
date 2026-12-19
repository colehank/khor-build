// Numeric-only exported window.__khorPerformance snapshot; no connection needed.
import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';
const trace=JSON.parse(readFileSync(process.argv[2],'utf8'));
assert.equal(trace.schema,1);assert.equal(trace.units,'ms');
const events=trace.samples,frames=events.filter(e=>e.stage==='frame'),inputs=events.filter(e=>e.stage==='input.down'||e.stage==='input.key');
const percentile=(values,q)=>values.length?[...values].sort((a,b)=>a-b)[Math.max(0,Math.ceil(values.length*q)-1)]:null;
const stats=values=>({n:values.length,p50:percentile(values,.5),p95:percentile(values,.95),max:values.length?Math.max(...values):null});
const idle=frames.filter(e=>!inputs.length||e.at<inputs[0].at).map(e=>e.duration);
const T=percentile(idle,.5),actions=inputs.map((input,index)=>{
 const end=Math.min(inputs[index+1]?.at??Infinity,input.at+1200),range=events.filter(e=>e.at>=input.at&&e.at<end);
 const up=range.find(e=>e.stage==='input.up'),reference=input.stage==='input.key'?input.at:up?.at,commit=range.find(e=>(e.stage==='selection.commit'||e.stage==='selection.dom')&&(reference===undefined||e.at>=reference));
 const firstFrame=commit&&range.find(e=>e.stage==='frame'&&e.at>=commit.at);
 const lens=range.filter(e=>e.stage==='lens.position').map(e=>({x:e.x,at:e.at}));
 const released=up&&[...lens].reverse().find(e=>e.at<=up.at),last=lens.at(-1),after=up?lens.filter(e=>e.at>=up.at).map(e=>e.x):[];
 const backtrack=released&&last&&after.length?last.x>=released.x?Math.max(0,released.x-Math.min(...after)):Math.max(0,Math.max(...after)-released.x):null;
 return {input:input.request,confirmation_ms:reference!==undefined&&commit?commit.at-reference:null,confirmed_frame_ms:reference!==undefined&&firstFrame?firstFrame.at-reference:null,backtrack_px:backtrack,frames:stats(range.filter(e=>e.stage==='frame').map(e=>e.duration)),resizes:range.filter(e=>e.stage==='control.resize').length,mounts:range.filter(e=>e.stage==='control.mount').length,unmounts:range.filter(e=>e.stage==='control.unmount').length};
});
const active=frames.filter(frame=>inputs.some(input=>frame.at>=input.at&&frame.at<input.at+1200)).map(e=>e.duration);
const stages=Object.fromEntries([...new Set(events.map(e=>e.stage))].map(stage=>[stage,stats(events.filter(e=>e.stage===stage&&typeof e.duration==='number').map(e=>e.duration))]));
console.log(JSON.stringify({schema:1,scope:'measured browser callback/inline lens writes; screen recording and installed-platform identity remain separate',baseline_frame_ms:T,animation_frames:stats(active),animation_gaps_over_3T:T?active.filter(value=>value>3*T).length:null,actions,stages},null,2));
