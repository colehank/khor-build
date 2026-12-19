// Numeric sampling shared by native installed reading and motion runners.
import assert from 'node:assert/strict';
export const safeName=name=>{assert(/^[a-z0-9][a-z0-9_-]*$/i.test(name),'use a static evidence name');return name;};
export const percentile=(values,q)=>values.length?[...values].sort((a,b)=>a-b)[Math.max(0,Math.ceil(values.length*q)-1)]:null;
export const stats=values=>({n:values.length,p50:percentile(values,.5),p95:percentile(values,.95),max:values.length?Math.max(...values):null});
export async function installedPage(page,build){
 assert(build?.sha&&build?.version&&build?.installer,'record installed SHA/version/artifact');
 const context=await page.evaluate(()=>({transport:window.__KHOR_WINDOW_TRANSPORT__?'window-http':window.__TAURI_INTERNALS__?'tauri':null,sampler:!!window.__khorPerformance,dpr:devicePixelRatio,width:innerWidth,height:innerHeight}));
 assert(context.transport&&context.sampler,'connect the installed native WebView with its production sampler');return context;
}
export async function assertIsolatedHome(page,homeId){
 assert(typeof homeId==='string'&&homeId.length>=16,'supply the prepared isolated home identity');
 const actual=await page.evaluate(async()=>{const bridge=window.__KHOR_WINDOW_TRANSPORT__;let rows;if(bridge){const response=await fetch(bridge.url+'/devices',{method:'POST',headers:{'content-type':'application/json','X-Khor-Window-Token':bridge.token},body:'{}'});if(!response.ok)throw Error('isolated identity probe failed');rows=await response.json();}else rows=await window.__TAURI_INTERNALS__.invoke('devices',{});return rows.find(row=>row.me)?.id;});
 assert(actual===homeId,'native App is bound to a different home; refusing this scenario');
}
export async function memorySnapshot(page,processMemory){
 const renderer=await page.evaluate(()=>({heapUsedBytes:performance.memory?.usedJSHeapSize??null,heapLimitBytes:performance.memory?.jsHeapSizeLimit??null,domNodes:document.getElementsByTagName('*').length}));
 const process=processMemory?await processMemory():null;
 if(process)for(const [name,value]of Object.entries(process))assert(['rssBytes','workingSetBytes','privateBytes'].includes(name)&&Number.isFinite(value)&&value>=0,'process memory must contain numeric byte counters only');
 return{renderer,process,support:{rendererHeap:renderer.heapUsedBytes!==null,process:!!process}};
}
export async function startCapture(page,{signal}={}){
 signal?.throwIfAborted();
 const initial=await page.evaluate(()=>window.__khorPerformance.start()),samples=new Map();let failure,pending=null,cursor,collections=0;
 signal?.throwIfAborted();
 const merge=value=>{assert.equal(value.schema,1);assert.equal(value.units,'ms');assert.equal(value.timeOrigin,initial.timeOrigin,'the native document changed during one capture');assert.equal(value.dropped??0,0,'numeric trace ring overflowed between exports');if(Number.isSafeInteger(value.cursor)){if(cursor!==undefined)assert(value.cursor>=cursor&&value.cursor-cursor<=value.samples.length,'numeric trace ring overflowed between exports');cursor=value.cursor;}for(const sample of value.samples)samples.set(sample.request+':'+sample.stage+':'+sample.at,sample);return value;};
 merge(initial);
 const collect=()=>pending??=(async()=>{try{collections++;return merge(await page.evaluate(after=>window.__khorPerformance.snapshot(after),cursor));}catch(error){failure??=error;throw error;}finally{pending=null;}})();
 const timer=setInterval(()=>{void collect().catch(error=>{failure??=error;});},1000);
 const cancel=()=>clearInterval(timer);signal?.addEventListener('abort',cancel,{once:true});
 return{collect,get collections(){return collections},async stop(){cancel();signal?.removeEventListener('abort',cancel);await pending?.catch(()=>{});const last=merge(await page.evaluate(()=>window.__khorPerformance.stop()));if(failure)throw failure;return{...last,samples:[...samples.values()].sort((a,b)=>a.at-b.at)};}};
}
export const rendererNow=page=>page.evaluate(()=>performance.now());
export function anonymousStages(summary){
 if(!summary)return null;
 const keys=['count','errors','total_us','max_us','p50_us','p95_us','total_bytes','byte_events'];
 return{schema:summary.schema,stages:summary.stages.map(item=>{assert(/^[a-z_.-]+$/.test(item.stage));return{stage:item.stage,...Object.fromEntries(keys.filter(key=>typeof item[key]==='number').map(key=>[key,item[key]]))};})};
}
