// Diagnostic only: real owned HTTP + browser, no product build or intercepted
// requests. A replacement-request server barrier decides the experiment boundary.
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {writeFile} from 'node:fs/promises';
import {isAbsolute} from 'node:path';
import {webkit,chromium} from 'playwright-core';

const engine=process.env.KHOR_PROBE_ENGINE??'webkit';
assert(['webkit','chromium'].includes(engine));
const out=process.env.KHOR_PROBE_OUT;assert(out&&isAbsolute(out),'pass absolute KHOR_PROBE_OUT');
const html=`<!doctype html><meta charset="utf-8"><title>owned transport fixture</title><script>
const events=[],controller=new AbortController();let serial=0;
const mark=(kind,facts={})=>events.push({kind,at:performance.now(),...facts});
for(const kind of ['beforeunload','pagehide','pageshow','visibilitychange'])addEventListener(kind,event=>{mark(kind,{hidden:document.hidden,persisted:!!event.persisted});if(new URL(location.href).searchParams.get('cancel')===kind)controller.abort();});
addEventListener('unhandledrejection',event=>mark('unhandledrejection',{name:event.reason?.name??typeof event.reason}));
window.probe={events,async send(){return Promise.all([1,2,3].map(async index=>{
 const id=++serial;mark('fetch-enter',{id,index,aborted:controller.signal.aborted});
 try{const response=await fetch('/api/'+index,{method:'POST',body:'{}',signal:controller.signal});await response.text();mark('fetch-resolved',{id,status:response.status});return{id,status:response.status};}
 catch(error){mark('fetch-caught',{id,name:error.name});return{id,name:error.name};}
}));}};
</script>`;
const report={schema:1,engine,cells:[],scope:'isolated actual browser transport; cancellation arms are diagnostic only, not a proposed product lifecycle'};
let sequence=0,ledger=[],replacement,release,armed=false;
const server=createServer((request,response)=>{
 const path=new URL(request.url,'http://owned.invalid').pathname,id=++sequence,alias=path==='/old'?'old':path==='/replacement'?'replacement':/^\/api\/[123]$/.test(path)?path.slice(1):'other';
 ledger.push({kind:'server-start',id,alias});request.resume();
 response.once('finish',()=>ledger.push({kind:'server-finish',id,alias,status:response.statusCode}));
 const send=()=>{response.setHeader('content-type',alias.startsWith('api/')?'application/json':'text/html');response.end(alias.startsWith('api/')?'{}':html);};
 if(alias==='replacement'&&armed){release=send;replacement();}else send();
});
await new Promise((resolve,reject)=>server.once('error',reject).listen(0,'127.0.0.1',resolve));
const base='http://127.0.0.1:'+server.address().port;
let browser;
try{
 browser=await({webkit,chromium}[engine]).launch({headless:true});
 const run=async(cancel,navigate)=>{
  const context=await browser.newContext(),page=await context.newPage(),errors=[],consoleErrors=[];
  const clean=text=>String(text??'').replaceAll(base,'http://owned.invalid');
  page.on('pageerror',error=>errors.push({name:clean(error.name),message:clean(error.message),stack:clean(error.stack)}));
  page.on('console',message=>{if(message.type()==='error')consoleErrors.push(clean(message.text()));});
  await page.goto(base+'/old?cancel='+cancel);const handle=await page.evaluateHandle(()=>window.probe),start=ledger.length;
  let navigation,rows,observation,operationError;
  try{
   if(navigate){const began=new Promise(resolve=>replacement=resolve);armed=true;navigation=page.goto(base+'/replacement').then(()=>({completed:true}),error=>({completed:false,name:error.name}));await began;}
   let timer;
   try{
    // Chromium may leave fetches pending while replacement is held. A bound
    // releases that case honestly; it does not decide the navigation boundary.
    const timeout=new Promise((_,reject)=>timer=setTimeout(()=>reject(Error('replacement-phase reads remained pending')),5000));
    rows=await Promise.race([handle.evaluate(probe=>probe.send()),timeout]);
   }catch(error){operationError={name:error.name,message:clean(error.message)};}
   finally{clearTimeout(timer);observation=await handle.evaluate(probe=>probe.events).catch(()=>undefined);}
  }finally{armed=false;release?.();release=undefined;}
  const completed=navigation?await navigation:null;
  const cell={cancel,navigate,rows,events:observation,pageErrors:errors,consoleErrors,operationError,navigation:completed,server:ledger.slice(start)};
  await context.close();return cell;
 };
 const control=await run('none',false);report.cells.push(control);
 assert(control.rows?.length===3&&control.rows.every(row=>row.status===200)&&control.pageErrors.length===0&&!control.operationError,'no-navigation control invalid');
 report.controlValid=true;
 for(const cancel of ['none','beforeunload','pagehide'])report.cells.push(await run(cancel,true));
 const actual=report.cells[1];report.outcome=actual.rows?.every(row=>row.name==='TypeError')&&actual.pageErrors.length===3&&actual.pageErrors.every(error=>error.message.includes('due to access control checks'))&&!actual.server.some(event=>event.alias.startsWith('api/'))?'engine-mechanism-reproduced':'target-not-reproduced';
 report.beforeunloadObserved=actual.events?.some(event=>event.kind==='beforeunload')??false;
 report.unhandledRejections=report.cells.reduce((sum,cell)=>sum+(cell.events?.filter(event=>event.kind==='unhandledrejection').length??0),0);
}catch(error){report.invalid={name:error.name,message:String(error.message).replaceAll(base,'http://owned.invalid')};process.exitCode=1;}
finally{release?.();await browser?.close();server.closeAllConnections();await new Promise(resolve=>server.close(resolve));await writeFile(out,JSON.stringify(report,null,2));}
console.log(JSON.stringify({scope:report.scope,controlValid:report.controlValid,outcome:report.outcome,beforeunloadObserved:report.beforeunloadObserved,unhandledRejections:report.unhandledRejections,invalid:report.invalid},null,2));
