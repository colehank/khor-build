// Diagnostic only. Compare the installed WebView with a static scrollable
// list in that same target. No app CSS, content, input handlers or clocks
// are edited. The static case runs last, in a separate loopback document.
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {once} from 'node:events';
import {join} from 'node:path';
import {writeFile} from 'node:fs/promises';
import {setTimeout as delay} from 'node:timers/promises';
import {startStyleAudit,styleAuditSnapshot} from './style-audit.mjs';
import {sampleRendererCost,rendererReadingExercise} from './renderer-cost.mjs';
import {stats} from './sampler.mjs';
import {windowsNativeTargetVerifier} from './glisse-windows-native.mjs';
import {openRow} from './reading-matrix.mjs';

const fields=['TaskDuration','ScriptDuration','LayoutDuration','RecalcStyleDuration','LayoutCount','RecalcStyleCount','JSHeapUsedSize','Nodes'];
async function counters(session){
 const {metrics}=await session.send('Performance.getMetrics');
 return Object.fromEntries(metrics.filter(m=>fields.includes(m.name)).map(m=>[m.name,m.value]));
}
async function measure(page,selector,session){
 await startStyleAudit(page);
 try{
  return await measureWithAudit(page,selector,session);
 }finally{
  await styleAuditSnapshot(page,{stop:true}).catch(()=>{});
 }
}
async function measureWithAudit(page,selector,session){
 const view=page.locator(selector).first();
 await view.waitFor();await view.hover();
 await page.mouse.wheel(0,-360);await delay(1500);
 await styleAuditSnapshot(page,{reset:true});
 const start=await view.evaluate(el=>{
  if(Math.min(el.scrollTop,el.scrollHeight-el.clientHeight-el.scrollTop)<180)throw Error('insufficient scroll range');
  const data={frames:[],scrolls:0,wheels:0,peak:0},offset=el.scrollTop;
  let last=0,id;
  function tick(t){if(last)data.frames.push(t-last);last=t;id=requestAnimationFrame(tick);}
  const scroll=()=>{data.scrolls++;data.peak=Math.max(data.peak,Math.abs(el.scrollTop-offset));};
  const wheel=()=>{data.wheels++;};
  el.addEventListener('scroll',scroll);el.addEventListener('wheel',wheel,{passive:true});
  id=requestAnimationFrame(tick);
  window.__rc44ScrollControl=stop=>{
   if(stop){cancelAnimationFrame(id);el.removeEventListener('scroll',scroll);el.removeEventListener('wheel',wheel);delete window.__rc44ScrollControl;}
   const copy={...data,delta:el.scrollTop-offset};data.frames=[];return copy;
  };
  return {width:el.clientWidth,height:el.clientHeight,dpr:devicePixelRatio};
 });
 await delay(10000);
 const idle=await page.evaluate(()=>window.__rc44ScrollControl(false));
 const idleStyle=await styleAuditSnapshot(page,{reset:true});
 const before=await counters(session);
 const deltas=[];
 for(let i=0;i<30;i++){
  const y=await view.evaluate(el=>el.scrollTop);
  for(const direction of [1,-1]){
   for(let step=0;step<3;step++){await page.mouse.wheel(0,direction*50);await delay(100);}
   await delay(250);
   deltas.push((await view.evaluate(el=>el.scrollTop))-y);
  }
 }
 const {frames,...activity}=await page.evaluate(()=>window.__rc44ScrollControl(true));
 const after=await counters(session);
 const activeStyle=await styleAuditSnapshot(page);
 const baseline=stats(idle.frames);
 return {...start,...activity,idleStyle,activeStyle,baseline,active:stats(frames),before,after,
  moved:deltas.filter((d,i)=>i%2===0&&d>=100).length,returned:deltas.filter((d,i)=>i%2===1&&Math.abs(d)<=1).length,
  gaps:frames.filter(t=>t>3*baseline.p50).length};
}

export function staticScrollServer(width,height){
  assert(Number.isSafeInteger(width)&&width>0&&Number.isSafeInteger(height)&&height>0);
  const list=Array.from({length:120},(_,i)=>'<p>Local scroll control '+i+'</p>').join('');
  return createServer((req,res)=>{
   if(req.url!=='/scroll-control.html'||req.method!=='GET'){res.writeHead(404).end();return;}
   res.writeHead(200,{'Content-Type':'text/html; charset=utf-8','Cache-Control':'no-store','Content-Security-Policy':"default-src 'none'; style-src 'unsafe-inline'"});
   res.end('<!doctype html><style>body{margin:0}main{overflow:auto;width:'+width+'px;height:'+height+'px}p{margin:0;padding:16px;border-bottom:1px solid #aaa}</style><main>'+list+'</main>');
  });
}

export async function diagnoseScroll(page,{out,manifest,build,resources,native}){
 const verifier=await windowsNativeTargetVerifier(page,native);
 const {session}=verifier;
 let server;
 const report={};
 try{
  await session.send('Performance.enable');
  await verifier.verify(page);
  const source=manifest.sources.find(item=>item.shape==='short');
  assert(source?.legacyId);
  await openRow(page,source,source.legacyId);
  const selector='[data-chat-scroll]:visible';
  await page.locator(selector).getByText('RC44 short paragraph 15.',{exact:false}).first().waitFor();
  report.application=await measure(page,selector,session);
  await verifier.verify(page);
  const save=()=>writeFile(join(out,'scroll-control.json'),JSON.stringify(report));
  await save();
  // Keep diagnostic observations out of both original 30-round recordings.
  // The app remains on its measured short transcript until we leave for the control.
  await sampleRendererCost(page,{session,verifyNativeTarget:verifier.verify,build,
   isolatedHomeId:manifest.homeId,resources,checkpoint:true,exercise:rendererReadingExercise,
   onRecord:value=>writeFile(join(out,'renderer-cost.json'),JSON.stringify(value))});
  const {width,height}=report.application;
  assert(width>0&&height>0);
  server=staticScrollServer(width,height);
  server.listen(0,'127.0.0.1');await once(server,'listening');
  const origin='http://127.0.0.1:'+server.address().port;
  verifier.allowFixture(origin);
  const response=await page.goto(origin+'/scroll-control.html',{timeout:10000});
  assert.equal(response?.status(),200);await verifier.verify(page);
  await page.locator('main').evaluate((el,width)=>{
   el.style.width=(width+el.offsetWidth-el.clientWidth)+'px';
   el.scrollTop=el.scrollHeight;
  },width);
  report.static=await measure(page,'main',session);
  await verifier.verify(page);await save();
  for(const row of Object.values(report)){
   assert(row.width===width&&row.height===height&&row.dpr===report.application.dpr);
   assert(row.wheels>0&&row.scrolls>0&&row.moved===30&&row.returned===30&&row.baseline.n>0&&row.active.n>0);
  }
 }finally{
  if(server?.listening){server.close();server.closeAllConnections();}
  await verifier.close();
 }
}
