// Production ChatView, virtual rows and scroll hooks; only the bounded history IO is simulated.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdtempSync,mkdirSync,writeFileSync,rmSync,readFileSync,readdirSync,statSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {join} from 'node:path';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';

const gui=fileURLToPath(new URL('..',import.meta.url));
const evidence=process.env.HISTORY_SCROLL_UI_EVIDENCE??process.env.FILE_HANDOFF_OUT;
assert(evidence,'Provide a private evidence directory');mkdirSync(evidence,{recursive:true});
const engines=(process.env.HISTORY_SCROLL_ENGINES??'chromium,webkit').split(',');
const widths=(process.env.HISTORY_SCROLL_WIDTHS??'1100,390').split(',');
const scenes=(process.env.HISTORY_SCROLL_SCENES??'long,paragraph,complete,latency,scrollbar,deferred,continuity,touch,touch-groups,touch-progress,touch-gap,media').split(',');
const port=Number(process.env.HISTORY_SCROLL_PORT??24916);
assert(engines.every(engine=>['chromium','webkit'].includes(engine)),'Unknown engine');
assert(widths.every(width=>['1100','390'].includes(width)),'Unknown viewport');
assert(scenes.every(scene=>['long','paragraph','complete','latency','scrollbar','deferred','continuity','touch','touch-groups','touch-progress','touch-gap','media','checkpoint','checkpoint-records'].includes(scene)),'Unknown history scene');
const fixture=mkdtempSync(join(gui,'.history-search-check-scroll-'));
const files=directory=>readdirSync(directory).flatMap(name=>{const file=join(directory,name);return statSync(file).isDirectory()?files(file):[file];});
const fingerprint=()=>Object.fromEntries([...files(join(gui,'src')),fileURLToPath(import.meta.url)].map(file=>[file.slice(gui.length+1),createHash('sha256').update(readFileSync(file)).digest('hex')]));
const before=fingerprint();
writeFileSync(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width, initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
writeFileSync(join(fixture,'probe.tsx'),`
import React,{useState} from 'react';import {createRoot} from 'react-dom/client';
import {ChatView} from '/src/views/ChatView';import {TooltipProvider} from '/src/components/ui/tooltip';
import {gui} from '/src/gen/catalog';import '/src/styles/tokens.css';import '/src/styles/app.css';import '/src/styles/glisse-theme.css';
import {band,followScrollEdge} from '/src/lib/scroll-edge';followScrollEdge();
function Probe(){const [height,resize]=useState('100vh'),[shown,mount]=useState(true);window.__resize=resize;window.__mountChat=mount;window.__labels=gui;
return <TooltipProvider><main style={{height,display:'flex',flexDirection:'column',minHeight:0}}>
{['touch','touch-groups','touch-progress','touch-gap','continuity'].includes(new URLSearchParams(location.search).get('scene')||'')&&<div ref={band} data-band className="flex h-14 shrink-0 items-center px-row">会话</div>}
<>{shown&&<ChatView id="observe/scroll" still binding={new URLSearchParams(location.search).get('scene')||'long'}/>}</>
</main></TooltipProvider>;}
createRoot(document.getElementById('root')).render(<Probe/>);
`);
function transport(){
 const encoder=new TextEncoder(),wire=window.__scrollWire={count:2048,calls:[],seeks:[],leases:{},hold:false,held:null,unknown:[],pageFailures:[]};let serial=0;
 const query=new URLSearchParams(location.search);
 if(query.get('scene')==='dense')wire.count=8192;
 if(query.get('scene')?.startsWith('checkpoint'))wire.count=64;
 if(query.has('source-count'))wire.count=Number(query.get('source-count'));
 if(query.has('history-delay'))wire.slow={delay:Number(query.get('history-delay')),blankPages:Number(query.get('history-empty')),requests:[]};
 const invoke=async(cmd,args={})=>{
  if(cmd.startsWith('plugin:event|'))return 0;
  if(cmd==='devices'||cmd==='workspaces')return [];
  if(cmd==='history_begin'){const key='read-'+ ++serial;wire.leases[key]=false;return key;}
  if(cmd==='history_cancel'){delete wire.leases[args.requestKey];return;}
  if(cmd==='history_turns'){
   assertLease(args.requestKey);delete wire.leases[args.requestKey];
   const outlined=args.binding==='outline';
   if(outlined&&args.cursor!==null)throw new Error('The opening outline waited for a transcript cursor');
   return {state:'ready',snapshot:'page:'+wire.count,turns:outlined?[{entry:'1:0',before:'page:2',prompt:'First question'},{entry:'1700:0',before:'page:1701',prompt:'Last question'}]:[],older:null};
  }
  if(cmd==='history_seek'){
   assertLease(args.requestKey);wire.seeks.push(args.fraction);
   await new Promise(resolve=>setTimeout(resolve,90));
   delete wire.leases[args.requestKey];
   return 'page:'+Math.max(64,Math.round((args.fraction*wire.count)));
  }
  if(cmd==='history_record'||cmd==='history_projection'){
   assertLease(args.requestKey);
   wire.detailCalls=(wire.detailCalls??0)+1;
   const start=2029*1000, bytes=encoder.encode('{"kind":"test"}\n'),end=start+bytes.length;
   const record={start,end,cursor:'deferred',item:null,missing_start:false,missing_end:false};
   if(cmd==='history_projection'){
    const entries = args.binding.startsWith('deferred-visible') && args.scaffold ? [{key:'projection:0',record,frame:{kind:'note',update:{update:{
     sessionUpdate:'agent_message_chunk',content:{type:'text',text:'Resolved body '+('Actual public content. '.repeat(270))}
    }}}}] : [];
    return {record,transforms:[],complete:!!args.scaffold,entries};
   }
   if(!wire.rawReleased)await new Promise(resolve=>{wire.releaseRaw=()=>{wire.rawReleased=true;resolve();};});
   delete wire.leases[args.requestKey];
   return {offset:args.from,next:null,data:btoa(String.fromCharCode(...bytes.slice(args.from-start)))};
  }
  if(cmd!=='history_page'){wire.unknown.push(cmd);throw new Error('Unexpected API '+cmd);}
  assertLease(args.requestKey);wire.calls.push({binding:args.binding,cursor:args.cursor,newer:args.newer});
  if(args.binding==='outline'&&args.cursor===null)await new Promise(resolve=>{wire.releaseTail=resolve;});
  const count=args.binding==='short'?1:args.binding.startsWith('deferred-')?2064:wire.count,at=args.cursor===null?count:Number(args.cursor.split(':')[1]);
  const start=args.newer?at:Math.max(0,at-64),end=args.newer?Math.min(count,at+64):at;
  const entries=Array.from({length:end-start},(_,offset)=>start+offset).map(index=>({
   key:index+':0',starts_message:args.binding==='short'||args.binding==='complete'||args.binding==='continuity'||(args.binding!=='paragraph'&&index%7===0),
   record:{start:index*1000,end:(index+1)*1000,item:0,cursor:'row:'+index,missing_start:false,missing_end:false},
   frame:{kind:'note',update:{update:{sessionUpdate:'agent_message_chunk',content:{type:'text',text:args.binding==='short'?'The latest answer.':
    'Message '+index+' — '+('稳定的阅读位置。'.repeat(1+index%2))+'\n\n'}}}}
  }));
  if(args.binding.startsWith('checkpoint')){
   for(const [offset,entry] of entries.entries()){
    entry.starts_message=args.binding==='checkpoint-records'||offset===0;
    entry.frame.update.update.content.text=Array.from({length:args.binding==='checkpoint-records'?6:40},(_,line)=>'Message '+(start+offset)+' paragraph '+line+' — 这是一段用于验证长消息阅读位置的正文。\n\n').join('');
   }
  }
  if(args.binding==='media'){
   const canvas=document.createElement('canvas');canvas.width=800;canvas.height=120;
   const paint=canvas.getContext('2d');paint.fillStyle='green';paint.fillRect(0,0,800,120);
   // Exercise ordinary ACP media, including a very wide intrinsic image.
   entries.splice(0,entries.length,...[...entries.slice(-2)].map((entry,i)=>({...entry,starts_message:true,frame:{kind:'note',update:{update:{sessionUpdate:'agent_message_chunk',content:i?{type:'text',text:'The paragraph after the image.'}:{type:'image',mimeType:'image/png',data:canvas.toDataURL('image/png').split(',')[1]}}}}})));
  }
  if(args.binding==='dense'){
   // ACP streams short tokens. Several physical pages can fit on one screen.
   for(const [offset,entry] of entries.entries()){
    const index=start+offset;
    entry.starts_message=index===0;
    entry.frame.update.update.content.text=index%16===0?'\n\nSection '+index+' ':index%4===0?' **note** ':'字';
   }
  }
  const value={entries,references:[],...(args.binding==='scrollbar'?{source_bytes:count*1000}:{}),older:start?'page:'+start:null,newer:'page:'+end,has_more:args.newer&&end<count,reset:false,encoded_bytes:0};
  if(args.binding==='media')value.older=null;
  if(entries.length&&(args.binding==='touch'||args.binding==='touch-progress')){
   value.entries=entries.filter((_,index)=>index%24===0);
   for(const entry of value.entries){entry.starts_message=true;entry.frame.update.update.content.text+='触屏下正在阅读的同一段文字。'.repeat(24);}
   value.entries[0].frame.update.update={sessionUpdate:'tool_call',toolCallId:'touch-'+start,title:'读取工作区',kind:'execute',status:'completed',content:[]};
  }
  if(entries.length&&(args.binding==='touch-progress'||args.binding==='touch-gap')){
   value.entries=[entries.at(-1)];value.entries[0].starts_message=true;
   const repeats=35*Math.ceil(innerWidth/390);
   value.entries[0].frame.update.update={sessionUpdate:'agent_message_chunk',content:{type:'text',text:'Message '+start+' — '+('阅读中的正文。'.repeat(repeats))}};
  }
  if(args.binding==='touch-groups'){
   value.entries=entries.filter((_,index)=>index%24===0);
   for(const entry of value.entries)entry.frame.update.update={sessionUpdate:'tool_call',toolCallId:'touch-tool-'+entry.key,title:'读取工作区',kind:'execute',status:'completed',content:[]};
   if(args.cursor===null){
    // Keep a page available for the gesture. On a wide viewport the group
    // collapses to one row and initial two-screen fill can exhaust the source.
    const repeats=500*Math.ceil(innerWidth/800);
    const entry=value.entries.at(-1);entry.starts_message=true;
    entry.frame.update.update={sessionUpdate:'agent_message_chunk',content:{type:'text',text:'The reading paragraph. '+('正在阅读的同一段正文。'.repeat(repeats))}};
   }
  }
  if(args.binding.startsWith('deferred-')){
   for(const entry of entries)entry.starts_message=true;
   if(start<=2029&&2029<end){
    const recordStart=2029*1000;
    value.references=[{start:recordStart,end:recordStart+encoder.encode('{"kind":"test"}\n').length,item:null,
     cursor:'deferred',missing_start:false,missing_end:false}];
    if(args.binding.startsWith('deferred-proven')){
     const {start,end}=value.references[0];
     value.hidden=[{start,end}];
    }
    value.entries=entries.filter(entry=>entry.key!=='2029:0');
   }
   const compact=value.entries.find(entry=>entry.key==='2030:0');
   if(compact)compact.frame.update.update={sessionUpdate:'compaction_update',compactionId:'verified-public',status:'completed'};
   if(args.binding.endsWith('-flow')){
    value.entries=value.entries.filter(entry=>Number(entry.key.split(':')[0])>=2026&&Number(entry.key.split(':')[0])<=2033);
    for(const entry of value.entries)if(entry.frame.update.update.content)entry.frame.update.update.content.text+='Long paragraph. '.repeat(330);
    value.older=null;
   }
  }
  if(wire.thinLanding===args.cursor && !args.newer){
   wire.thinLanding=null;
   value.entries=value.entries.slice(-1);
  }
  if(wire.blankSeek && args.binding==='scrollbar' && args.cursor==='page:64'){
   wire.blankSeek.push(args.newer?'newer':'older');
   value.entries=[];
  }
  const slow=wire.slow;
  if(slow&&!args.newer&&args.cursor!==null){
   const view=document.querySelector('[data-chat-scroll]');
   const i=slow.requests.length;
   slow.requests.push({cursor:args.cursor,top:view.scrollTop,viewport:view.clientHeight,at:performance.now()});
   if(i<slow.blankPages)value.entries=i%2===0?[]:[{...entries[0],frame:{kind:'turn',stop:'EndTurn'}}];
   if(slow.blankPages && i===0)await new Promise(resolve=>{slow.release=resolve;});
   await new Promise(resolve=>setTimeout(resolve,slow.delay));
  }
  value.encoded_bytes=encoder.encode(JSON.stringify(value)).length+20;
  if(args.binding==='touch-progress')value.encoded_bytes=512*1024;
  if(args.binding==='touch-gap')value.encoded_bytes=256*1024;
  // Simulate large nonvisual tool payloads so eviction stays covered even
  // when the UI's hot budget grows; every wire page remains independently bounded.
  if(['long','paragraph','complete'].includes(args.binding))value.encoded_bytes=512*1024;
  // The gesture test arms this after initial layout settles.
  const boundary=wire.boundary;
  const atBoundary=boundary&&!args.newer&&args.cursor===boundary.cursor;
  if(atBoundary||(wire.hold&&!args.newer&&args.cursor!==null)||(wire.holdNewer&&args.newer&&entries.length)){
   wire.boundary=null;
   wire.hold=false;wire.holdNewer=false;await new Promise(resolve=>{wire.held=()=>{wire.held=null;resolve();};});
  }
  delete wire.leases[args.requestKey];return value;
 };
 function assertLease(key){if(!(key in wire.leases)||wire.leases[key])throw new Error('Missing or reused lease');wire.leases[key]=true;}
 window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main',windowLabel:'main'}},transformCallback:()=>0,unregisterCallback:()=>{},convertFileSrc:path=>path,invoke:(cmd,args)=>invoke(cmd,args).catch(error=>{if(cmd==='history_page')wire.pageFailures.push({cmd,args,error:String(error)});throw error;})};
 window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
}
const until=async(check,label)=>{const deadline=Date.now()+15000;while(!await check()){assert(Date.now()<deadline,label);await new Promise(resolve=>setTimeout(resolve,30));}};
// These synthetic sessions have agent output and an authoritative empty turn directory.
const emptyTurnIndex=async page=>{
 if(page.viewportSize()?.width===390){assert.equal(await page.locator('[data-chat-turn-index],[data-turn-index-empty]').count(),0,'Narrow conversations have no turn rail or reserved gutter');return;}
 await page.locator('[data-turn-index-empty]').waitFor({state:'attached'});
};
// Prepared IO can be held before reader demand joins it. Geometry assertions
// release the source only once that page belongs to the visible window request.
const heldPageWanted=page=>page.evaluate(()=>!!window.__scrollWire.held
 &&document.querySelector('[data-chat-column]')?.getAttribute('aria-busy')==='true');
// The transcript may be filling a short viewport after its independent
// directory arrived. Arm gesture probes only after initial layout settles.
async function settledTranscript(page){
 let previous='',since=0;
 await until(async()=>{
   // Sample after rendering has had a chance to admit prepared pages. Remote
   // evaluations can otherwise observe a quiet gap before the next layout.
   await frame(page);
   const state=await page.evaluate(()=>{
     const node=document.querySelector('[data-chat-scroll]');
     return !node?.querySelector('[data-history-key]')||window.__scrollWire.held||Object.keys(window.__scrollWire.leases).length
       ? '' : [window.__scrollWire.calls.filter(call=>!call.newer).length,node.scrollHeight,node.scrollTop].join('/');
   });
   if(!state||state!==previous){previous=state;since=Date.now();return false;}
   return Date.now()-since>=200;
 },'Initial transcript layout and automatic viewport fill settle');
}
const frame=page=>page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
async function settleWheel(view){
 await view.evaluate(async el=>{
  // The compositor may keep scrolling for several frames after mouse.wheel
  // resolves. Virtual rows may also finish measuring during that travel.
  let top=el.scrollTop,height=el.scrollHeight;
  const movements=[];
  const start=performance.now();let unchangedSince=start;
  while(performance.now()-start<2000){
   await new Promise(requestAnimationFrame);
   if(el.scrollTop!==top||el.scrollHeight!==height){
    top=el.scrollTop;height=el.scrollHeight;unchangedSince=performance.now();
    movements.push({at:Math.round(unchangedSince-start),top,height,
      calls:window.__scrollWire.calls.length,leases:Object.keys(window.__scrollWire.leases)});
    if(movements.length>24)movements.shift();
   }else if(performance.now()-unchangedSince>=120)return;
  }
  throw new Error('The reader was still moving with history IO held: '+JSON.stringify(movements));
 });
}
// Keep the actual visible row and its text as the oracle, rather than scrollTop,
// which must legitimately change when a page is inserted or trimmed above it.
function point(saved){
 const view=document.querySelector('[data-chat-scroll]'),viewport=view.getBoundingClientRect();
 const paragraphs=view.querySelectorAll('[data-history-key] p');
 const text=[...paragraphs].find(paragraph=>{
  if(saved)return paragraph.closest('[data-history-key]').dataset.historyKey===saved.key&&paragraph.textContent===saved.text;
  const rect=paragraph.getBoundingClientRect();
  return rect.height>0&&rect.bottom>viewport.top+20&&rect.top<viewport.bottom;
 });
 if(!text)throw new Error(saved?'Saved reading text is missing':'Visible reading text is missing');
 return {key:text.closest('[data-history-key]').dataset.historyKey,text:text.textContent,top:text.getBoundingClientRect().top-viewport.top,scrollTop:view.scrollTop,height:view.scrollHeight,viewport:view.clientHeight};
}
let server,browser;const results=[],failures=[];
try{
 server=await createServer({configFile:join(gui,'vite.config.ts'),root:gui,cacheDir:join(evidence,'vite-cache'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port,strictPort:true,hmr:false},clearScreen:false});await server.listen();
 for(const [engine,type] of [['chromium',chromium],['webkit',webkit]]){
  if(!engines.includes(engine))continue;
  browser=await type.launch(engine==='chromium'?{headless:true,channel:(process.env.PLAYWRIGHT_CHROMIUM_CHANNEL??'chrome')||undefined}:{headless:true});
  for(const viewport of [{width:1100,height:800},{width:390,height:844}]){
   if(!widths.includes(String(viewport.width)))continue;
   for(const scene of scenes){
   const context=await browser.newContext({viewport,locale:'zh-CN',colorScheme:'dark',...(scene.startsWith('touch')?{isMobile:true,hasTouch:true,userAgent:'Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1'}:{})}),page=await context.newPage(),errors=[];
   page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push({message:error.message,stack:error.stack?.split('\n').slice(0,8)}));await page.addInitScript(transport);
   const name=engine+'-'+viewport.width+'-'+scene;
   console.log('HISTORY_CASE_BEGIN',JSON.stringify({name,at:Date.now()}));
   try{
    if(scene.startsWith('checkpoint')){
     await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene='+scene);
     const view=page.locator('[data-chat-scroll]');await view.locator('[data-history-key]').first().waitFor();await emptyTurnIndex(page);await settledTranscript(page);
     await page.waitForFunction(last=>document.querySelector('[data-chat-scroll]')?.textContent.includes('Message 63 paragraph '+last),scene==='checkpoint-records'?5:39);
     // This fully loaded message isolates scroll checkpoints from the separate
     // before-commit checkpoint. Remount IO remains free to restore its cursor.
     const box=await view.boundingBox();await page.mouse.move(box.x+box.width/2,box.y+box.height/2);await page.mouse.wheel(0,-600);await frame(page);
     const proof=await page.evaluate(async()=>{
      const port=document.querySelector('[data-chat-scroll]'),walk=document.createTreeWalker.bind(document);let walks=0,scrollWalks=0,inScroll=false;const durations=[],walkSites={};
      document.createTreeWalker=(root,...args)=>{if(root instanceof Element&&root.closest('[data-history-key]')){walks++;if(inScroll)scrollWalks++;const site=String(new Error().stack).split('\n').slice(1,7).join('\n');walkSites[site]=(walkSites[site]??0)+1}return walk(root,...args)};
      const measured=event=>{if(event.target!==port)return;const began=performance.now();inScroll=true;setTimeout(()=>{durations.push(performance.now()-began);inScroll=false},0)};document.addEventListener('scroll',measured,true);
      const frame=()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
      for(let i=0;i<24;i++){port.scrollTop+=i%2?3:-3;await frame();}
      const burstWalks=walks;await new Promise(r=>setTimeout(r,180));await frame();
      const settledWalks=walks-burstWalks;delete document.createTreeWalker;document.removeEventListener('scroll',measured,true);
      durations.sort((a,b)=>a-b);return{updates:24,burstWalks,settledWalks,scrollWalks,walkSites,events:durations.length,scrollTaskMsP95:durations[Math.floor(durations.length*.95)]??0};
     });
     writeFileSync(join(evidence,name+'-checkpoint.json'),JSON.stringify(proof,null,2));
     assert(proof.events>=12,'The proof needs real scroll events');
     assert.equal(proof.scrollWalks,0,'An active reading pan must not traverse the full message text synchronously');
     assert(proof.burstWalks+proof.settledWalks>0&&proof.settledWalks<=8,'Quiet reading keeps a precise text checkpoint without repeated idle work');
     const before=await page.evaluate(point);await page.evaluate(before=>{
      window.__checkpointBefore=before;window.__checkpointWrites=[];
      const native=Object.getOwnPropertyDescriptor(Element.prototype,'scrollTop');
      Object.defineProperty(Element.prototype,'scrollTop',{...native,set(value){native.set.call(this,value);if(this.matches('[data-chat-scroll]'))window.__checkpointWrites.push({value,actual:native.get.call(this),stack:String(new Error().stack)})}});
     },before);await page.evaluate(()=>window.__mountChat(false));await frame(page);await page.evaluate(()=>window.__mountChat(true));
     await view.locator('[data-history-key]').first().waitFor();await until(async()=>{try{return Math.abs((await page.evaluate(point,before)).top-before.top)<=2}catch{return false}},'A remounted reader restores its precise settled paragraph');
     assert.deepEqual(errors,[]);results.push(name+' keeps text traversal out of scroll tasks and restores within2px');continue;
    }
    if(scene.startsWith('touch')){
     await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene='+scene);
     const view=page.locator('[data-chat-scroll]');await view.locator('[data-history-key]').first().waitFor();await emptyTurnIndex(page);await settledTranscript(page);
     // A quiet live tail legitimately returns an empty newer page. Exercise
     // that poll before arming held IO so fixture failures cannot masquerade
     // as a stalled native reading gesture.
     await until(()=>page.evaluate(()=>window.__scrollWire.calls.some(call=>call.newer)),'The quiet live tail is polled before the reading pan');
     await settledTranscript(page);
     assert.deepEqual(await page.evaluate(()=>window.__scrollWire.pageFailures),[],'The history transport accepts an empty live-tail response');
     await page.evaluate(source=>{
      window.__point=(0,eval)('('+source+')');
      const pane=document.querySelector('[data-chat-scroll]');let proto=pane;while(proto&&!Object.getOwnPropertyDescriptor(proto,'scrollTop'))proto=Object.getPrototypeOf(proto);
      const native=Object.getOwnPropertyDescriptor(proto,'scrollTop');window.__touchProbe={held:false,blocked:[],y:400};
      Object.defineProperty(pane,'scrollTop',{get(){return native.get.call(this)},set(value){if(window.__touchProbe.held)window.__touchProbe.blocked.push(value);else native.set.call(this,value)}});
      const scrollTo=pane.scrollTo.bind(pane);
      pane.scrollTo=(...args)=>{if(window.__touchProbe.held)window.__touchProbe.blocked.push(args);else scrollTo(...args)};
      window.__touchProbe.move=async()=>{
       const fire=(type,y)=>{const event=new Event(type,{bubbles:true});Object.defineProperty(event,'touches',{value:type==='touchend'?[]:[{clientY:y}]});pane.dispatchEvent(event)};
       if(!window.__touchProbe.held){window.__touchProbe.held=true;fire('touchstart',400)}
       native.set.call(pane,80);
       // The setup jumps from the tail to the local head. Observe the new
       // rendered frame before choosing a reading paragraph, as a user would.
       let previous='',quiet=0;
       for(let frame=0;frame<60&&quiet<3;frame++){
        await new Promise(requestAnimationFrame);
        const shape=[pane.scrollTop,pane.scrollHeight,...[...pane.querySelectorAll('[data-index]')].map(row=>row.style.transform)].join('/');
        quiet=shape===previous?quiet+1:0;previous=shape;
       }
       window.__touchProbe.y+=80;fire('touchmove',window.__touchProbe.y);return window.__point();
      };
      window.__touchProbe.end=()=>{window.__touchProbe.held=false;const event=new Event('touchend',{bubbles:true});Object.defineProperty(event,'touches',{value:[]});pane.dispatchEvent(event)};
      window.__touchProbe.step=(distance=20)=>{
       native.set.call(pane,Math.max(0,pane.scrollTop-distance));window.__touchProbe.y+=distance;
       const event=new Event('touchmove',{bubbles:true});Object.defineProperty(event,'touches',{value:[{clientY:window.__touchProbe.y}]});pane.dispatchEvent(event);
      };
      window.__touchProbe.begin=()=>{
       window.__touchProbe.held=true;window.__touchProbe.y=120;
       const event=new Event('touchstart',{bubbles:true});Object.defineProperty(event,'touches',{value:[{clientY:120}]});pane.dispatchEvent(event);
      };
     },point.toString());
     if(scene==='touch-gap'){
      await page.evaluate(()=>window.__scrollWire.hold=true);
      // Consume prepared pages before putting the finger down. Otherwise
      // a cached page correctly waits for touchend and no new wire read is due.
      await until(async()=>{
       if(await page.evaluate(()=>!!window.__scrollWire.held))return true;
       await view.evaluate(node=>{node.dispatchEvent(new WheelEvent('wheel',{deltaY:-node.clientHeight,bubbles:true}));node.scrollTop=0;node.dispatchEvent(new Event('scroll'));});
       await frame(page);return false;
      },'The next uncached adjacent page is held before the boundary pan');
      await page.evaluate(()=>window.__touchProbe.move());
      await page.evaluate(()=>window.__touchProbe.step(1100));
      await frame(page);
      const boundary=await view.evaluate(node=>{
       const top=node.getBoundingClientRect().top,rows=[...node.querySelectorAll('[data-history-row]')].filter(row=>row.getBoundingClientRect().height>0);
       return {gap:Math.max(0,Math.min(...rows.map(row=>row.getBoundingClientRect().top))-top),height:node.clientHeight};
      });
      assert(boundary.gap<=boundary.height*.25,'An unloaded edge must keep actual messages in the viewport, not expose an empty screen: '+JSON.stringify(boundary));
      assert.deepEqual(await page.evaluate(()=>window.__touchProbe.blocked),[],'A bounded edge uses native panning without forced scroll writes');
      await page.evaluate(()=>window.__touchProbe.end());await settleWheel(view);
      const retained=await page.evaluate(point);
      await page.evaluate(()=>window.__scrollWire.held());
      await until(()=>page.evaluate(()=>!window.__scrollWire.held&&Object.keys(window.__scrollWire.leases).length===0),'The prepared boundary page settles');
      await settleWheel(view);
      const after=await page.evaluate(point,retained);
      assert(Math.abs(after.top-retained.top)<=2,'A boundary page arriving after release retains visible text: '+JSON.stringify({retained,after}));
      const labels=await page.locator('[data-history-edge-loading]').allTextContents();
      assert(labels.every(label=>label.trim()==='加载中'),'Loading labels stay concise');
      assert.deepEqual(errors,[]);results.push(name+' unloaded history stops at a bounded native edge and preserves text after release');continue;
     }
     if(scene==='touch-progress'){
      const start=await page.evaluate(point);await page.evaluate(()=>window.__touchProbe.begin());
      assert(start.height-start.viewport>=start.viewport,'Readable history is prepared before a native pan');
      // One finger stays down throughout. Ignore programmatic writes, as
      // Safari does while its native pan owns the pane; only reader movement
      // changes the native offset. Newly loaded text must become reachable.
      for(let step=0;step<30;step++){
       await page.evaluate(()=>window.__touchProbe.step());await page.waitForTimeout(55);
      }
      const end=await page.evaluate(point);
      writeFileSync(join(evidence,name+'-progress.json'),JSON.stringify({start,end,reads:await page.evaluate(()=>window.__scrollWire.calls)},null,2));
      assert(Number(end.key.split(':')[0])<Number(start.key.split(':')[0]),
       'Prepared history must let the same held touch reach earlier text: '+JSON.stringify({start,end}));
      assert.equal(end.scrollTop,start.scrollTop-600,'A prepared pan follows native movement without hitting a synthetic edge');
      assert.deepEqual(await page.evaluate(()=>window.__touchProbe.blocked),[],'A touch must progress without forcing a scrollTop write');
      await page.evaluate(()=>window.__touchProbe.end());await settleWheel(view);
      await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=touch-progress&source-count=128');
      await view.locator('[data-history-key]').first().waitFor();await emptyTurnIndex(page);await settledTranscript(page);
      await until(async()=>await view.getAttribute('data-scroll-before')===null,'A short source really reaches its beginning');
      await until(()=>view.locator('[data-history-space]').evaluateAll(nodes=>nodes.every(node=>node.getBoundingClientRect().height<=1)),'No native loading reserve remains at the actual source start');
      assert.deepEqual(errors,[]);results.push(name+' readable prefetch keeps a native pan continuous and real source bounds have no reserve');continue;
     }
     if(scene==='touch-groups'){
      const group=view.locator('[data-chat-activity]').first();
      const groupStart=()=>group.evaluate(el=>Number(el.closest('[data-history-row]').dataset.historyStart));
      const old=await groupStart();
      assert(old>0 && await view.getAttribute('data-scroll-before')!==null,'The gesture needs earlier tool records beyond the initial viewport fill');
      const before=await page.evaluate(()=>window.__touchProbe.move());
      await until(()=>groupStart().then(start=>start<old),'Earlier source positions join the existing activity row');await frame(page);await frame(page);
      assert(Math.abs((await page.evaluate(point,before)).top-before.top)<=2,'Growing a preceding tool group must not replace its virtual anchor');
      await page.evaluate(()=>window.__touchProbe.end());await settleWheel(view);
      assert(Math.abs((await page.evaluate(point,before)).top-before.top)<=2,'The tool group keeps its row identity after touch release');
      results.push(name+' prepended tools reuse the existing group row and preserve the reading paragraph');continue;
     }
     await page.evaluate(()=>window.__scrollWire.hold=true);
     // Automatic prefill may have prepared several sparse pages already.
     // Reach a real pending source read before the finger owns the viewport.
     await until(async()=>{
      if(await page.evaluate(()=>!!window.__scrollWire.held))return true;
      await view.evaluate(node=>{node.dispatchEvent(new WheelEvent('wheel',{deltaY:-node.clientHeight,bubbles:true}));node.scrollTop=0;node.dispatchEvent(new Event('scroll'));});
      await frame(page);return false;
     },'An uncached sparse page is held before the reading pan');
     await settleWheel(view);
     let retained;
     for(let pageNumber=0;pageNumber<2;pageNumber++){
      const before=await page.evaluate(()=>window.__touchProbe.move());
      await until(()=>heldPageWanted(page),'The touch joins the held adjacent read');
      if(pageNumber===1){
       await page.evaluate(saved=>{
        const node=[...document.querySelectorAll('[data-history-key]')].find(node=>node.dataset.historyKey===saved.key);
        const previous=node.closest('[data-index]').previousElementSibling;
        if(!previous)throw Error('An earlier tool row must precede the reading paragraph');
        previous.style.paddingBottom='20px';
       },before);
       await frame(page);await frame(page);
       const resized=await page.evaluate(point,before);
       assert(Math.abs(resized.top-before.top)<=2,'Reading stays anchored while preceding tools resize before the page response: '+JSON.stringify({before,resized}));
      }
      await page.evaluate(hold=>{window.__scrollWire.hold=hold;window.__scrollWire.held();},pageNumber===0);
      // A virtual window can admit older records without adding a mounted
      // node. A short page can also immediately demand the next one without
      // an idle frame. The next held read proves the first reply completed;
      // the final release then waits for the complete readable-page demand.
      if(pageNumber===0)await until(()=>page.evaluate(()=>!!window.__scrollWire.held),'The next adjacent read starts after the sparse reply');
      else await until(()=>page.locator('[data-chat-column]').getAttribute('aria-busy').then(value=>value!=='true'),'The sparse page demand completes during a held touch');
      await frame(page);
      const after=await page.evaluate(point,before);
      assert(Math.abs(after.top-before.top)<=2,'A held touch replaced its reading paragraph on page '+pageNumber+': '+JSON.stringify({before,after,blocked:await page.evaluate(()=>window.__touchProbe.blocked)}));
      retained=after;
      if(pageNumber===0){
       // Finish this pan before starting the second one. Safari applies its
       // queued anchor on release; teleporting back to native offset 80 while
       // that same finger stays down is not a new visit to the logical edge.
       await page.evaluate(()=>window.__touchProbe.end());await settleWheel(view);
       await until(()=>page.evaluate(()=>!!window.__scrollWire.held),'The next adjacent response is held before the second touch');
      }
     }
     await page.evaluate(saved=>{
      const pane=document.querySelector('[data-chat-scroll]');
      const node=[...pane.querySelectorAll('[data-history-key]')].find(node=>node.dataset.historyKey===saved.key);
      const previous=node.closest('[data-index]').previousElementSibling;
      if(!previous)throw Error('The reading paragraph must have a preceding tool row');
      previous.style.paddingBottom='20px';
     },retained);
     await frame(page);await frame(page);
     assert(Math.abs((await page.evaluate(point,retained)).top-retained.top)<=2,'Late measurement of the preceding tool keeps the same reading paragraph');
     await page.evaluate(()=>window.__touchProbe.end());
     await until(()=>view.evaluate(node=>node.scrollTop>100),'The library flushes its held layout when touch momentum ends');await settleWheel(view);
     assert(Math.abs((await page.evaluate(point,retained)).top-retained.top)<=2,'Releasing a held touch keeps the same reading paragraph');
     assert.deepEqual(errors,[]);results.push(name+' sparse pages retain the same visible text during an iPhone touch');continue;
    }
    if(scene==='continuity'){
     const boundaryGeometry=()=>page.evaluate(()=>{
      const view=document.querySelector('[data-chat-scroll]'),pane=view.getBoundingClientRect(),slot=view.querySelector('[data-history-boundary=older]'),list=view.querySelector('[data-virtual-list]'),header=document.querySelector('[data-band]').getBoundingClientRect();
      if(!slot||!list)throw Error('A reserved source-side slot must exist outside the virtual body');
      const bounds=slot.getBoundingClientRect(),body=list.getBoundingClientRect(),status=slot.querySelector('[data-history-edge-loading=older]'),loading=status?.getBoundingClientRect();
      const paragraphs=[...view.querySelectorAll('[data-history-key] p')].map(node=>({node,rect:node.getBoundingClientRect()}));
      const visible=paragraphs.filter(({rect})=>rect.bottom>Math.max(pane.top,header.bottom)&&rect.top<pane.bottom&&rect.height>0);
      const overlap=!!loading&&visible.some(({rect})=>rect.top<loading.bottom&&rect.bottom>loading.top&&rect.left<loading.right&&rect.right>loading.left);
      const sample=visible[0],top=sample&&Math.max(sample.rect.top,pane.top,header.bottom),bottom=sample&&Math.min(sample.rect.bottom,pane.bottom);
      const hit=sample&&document.elementFromPoint((sample.rect.left+sample.rect.right)/2,(top+bottom)/2);
      return{height:view.scrollHeight,scrollTop:view.scrollTop,slotHeight:bounds.height,hitFloor:parseFloat(getComputedStyle(slot).getPropertyValue('--hit')),
       slotOrigin:bounds.top-pane.top+view.scrollTop,bodyOrigin:body.top-pane.top+view.scrollTop,outsideVirtualBody:!slot.closest('[data-virtual-list]'),bodyAfterSlot:body.top>=bounds.bottom-1,
       status:!!status,statusContained:!loading||(loading.top>=bounds.top-1&&loading.bottom<=bounds.bottom+1&&loading.left>=bounds.left-1&&loading.right<=bounds.right+1),
       belowHeader:!loading||loading.top>=header.bottom-1,overlap,visibleParagraphs:visible.length,paragraphHit:!!hit?.closest('[data-history-key]')};
     });
     const fixedSlot=(actual,prior)=>{
      assert(actual.outsideVirtualBody&&actual.bodyAfterSlot,'The reserved feedback slot stays outside and before the virtual reading body');
      assert(Number.isFinite(actual.hitFloor)&&actual.hitFloor>0&&Math.abs(actual.slotHeight-actual.hitFloor)<=1,'The reserved side uses exactly the normal hit height');
      assert(Math.abs(actual.slotHeight-prior.slotHeight)<=1&&Math.abs(actual.bodyOrigin-prior.bodyOrigin)<=1,'Showing/hiding feedback keeps the fixed slot and body origin');
      assert(actual.statusContained&&actual.belowHeader&&!actual.overlap&&actual.visibleParagraphs>0&&actual.paragraphHit,'Feedback is contained below the header and cannot cover or intercept visible reading text');
     };
     await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=continuity');
     const view=page.locator('[data-chat-scroll]');await view.getByText(/^Message 2047/).waitFor();
     await emptyTurnIndex(page);
     await until(()=>page.evaluate(()=>window.__scrollWire.calls.some(call=>call.cursor==='page:1984'&&!call.newer)),
      'The adjacent page starts loading before any reading gesture');
     await settledTranscript(page);
     assert.equal(await view.getByText(/^Message 1920/).count(),0,'Warming leaves the transcript unchanged');
     const box=await view.boundingBox();await page.mouse.move(box.x+box.width/2,box.y+box.height/2);
     await page.evaluate(()=>window.__scrollWire.hold=true);
     // Public replies retain their actual body height. A fixed 2.5-screen
     // pan can now remain several screens above the older-page demand lead.
     // Read toward that edge with native wheel input while leaving one full
     // viewport readable; keep the cache/warming assertions below unchanged.
     const pan=await view.evaluate(node=>({top:node.scrollTop,height:node.scrollHeight,viewport:node.clientHeight}));
     const distance=Math.max(box.height*2.5,pan.top-pan.viewport);
     writeFileSync(join(evidence,name+'-continuity-pan.json'),JSON.stringify({...pan,distance},null,2));
     await page.mouse.wheel(0,-distance);
     await until(()=>page.evaluate(()=>!!window.__scrollWire.held),'The next adjacent page warms after the cached page is admitted');
     assert.equal(await page.evaluate(()=>window.__scrollWire.calls.filter(call=>call.cursor==='page:1984'&&!call.newer).length),1,
      'Consuming the warmed page reuses its source response');
     await settleWheel(view);
     assert.equal(await page.locator('[data-history-edge-loading]').count(),0,'Background IO stays quiet while readable content remains');
     const quiet=await boundaryGeometry();
     await page.mouse.wheel(0,-100000);await settleWheel(view);
     const before=await page.evaluate(point),height=await view.evaluate(node=>node.scrollHeight);
     const loading=page.locator('[data-history-edge-loading="older"]');await loading.waitFor();
     const waiting=await boundaryGeometry();fixedSlot(waiting,quiet);assert(waiting.status);
     const edge=await view.evaluate(node=>parseFloat(getComputedStyle(node.parentElement.querySelector(':scope > .lg-scroll-edge[data-bar]')).height));
     assert(edge>=(await page.locator('[data-band]').boundingBox()).height,'The SDK edge continues to cover the complete header while an unloaded page waits');
     assert.equal(await view.evaluate(node=>node.scrollHeight),height,'Loading feedback never adds a transcript row');
     assert(Math.abs((await page.evaluate(point,before)).top-before.top)<=2,'Showing the loading indicator preserves the reading line');
     await page.screenshot({path:join(evidence,name+'-waiting.png')});
     await page.mouse.wheel(0,100);await loading.waitFor({state:'detached'});await settleWheel(view);
     const away=await boundaryGeometry();fixedSlot(away,waiting);assert(!away.status);
     // The real pan may measure another virtual row. The reserved slot and
     // body origin, rather than that newly measured row's total, stay fixed.
     const awayPoint=await page.evaluate(point,before);
     assert(Math.abs(awayPoint.top+away.scrollTop-before.top-waiting.scrollTop)<=2,'Only the real pan moves the paragraph while status hides');
     assert(await page.evaluate(()=>!!window.__scrollWire.held),'Leaving the edge hides feedback while its IO remains pending');
     await page.mouse.wheel(0,-100000);await settleWheel(view);await loading.waitFor();
     const returned=await boundaryGeometry();fixedSlot(returned,waiting);assert(returned.status);
     assert(Math.abs((await page.evaluate(point,before)).top-before.top)<=2,'Returning to the waiting edge does not move the reading line');
     await page.evaluate(()=>window.__scrollWire.held());
     await loading.waitFor({state:'detached'});await settleWheel(view);
     const admitted=await boundaryGeometry();fixedSlot(admitted,waiting);assert(!admitted.status);
     writeFileSync(join(evidence,name+'-continuity-boundary.json'),JSON.stringify({quiet,waiting,away,returned,admitted},null,2));
     assert(Math.abs((await page.evaluate(point,before)).top-before.top)<=2,'The awaited page joins without moving the settled reading line');
     assert.deepEqual(errors,[]);
     results.push(name+' adjacent cache avoids duplicate reads and slow edges report progress without layout movement');
     continue;
    }
    if(scene==='deferred'){
     for(const kind of ['empty','visible','empty-flow','visible-flow','proven','proven-flow']){
      await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=deferred-'+kind);
      const view=page.locator('[data-chat-scroll]');await view.getByText(kind.endsWith('-flow')?/Message 2033/:/Message 2063/).waitFor();
      const box=await view.boundingBox();await page.mouse.move(box.x+box.width/2,box.y+box.height/2);
      await page.mouse.wheel(0,-box.height*.25);await frame(page);
      const anchor=view.locator('[data-history-key]').filter({hasText:/^Message 2031/}).first();
      for(let i=0;i<10&&!await anchor.count();i++){await page.mouse.wheel(0,-box.height*.35);await frame(page);}
      await anchor.waitFor({state:'attached'});
      // Position the reader through the same wheel input that owns reading
      // intent in the app. Writing scrollTop while a page commits can instead
      // look like layout compensation and retain the previous page anchor.
      await settleWheel(view);
      // Page admission can move the target during the positioning gesture.
      // Re-measure it before each wheel, just as a reader locates that line.
      for(let gesture=0;gesture<8;gesture++){
       const readingDelta=await anchor.evaluate(node=>{
        const pane=node.closest('[data-chat-scroll]');
        return node.getBoundingClientRect().top-pane.getBoundingClientRect().top-12;
       });
       if(Math.abs(readingDelta)<=2)break;
       await page.mouse.wheel(0,readingDelta);await settleWheel(view);
      }
      assert(await anchor.evaluate(node=>{
       const row=node.getBoundingClientRect(),pane=node.closest('[data-chat-scroll]').getBoundingClientRect();
       return row.top>=pane.top-2&&row.top<pane.bottom;
      }),'The deferred reading line is visible before its body resolves');
      if(kind.startsWith('proven')){
       await settleWheel(view);
       assert.equal(await view.locator('[data-history-record-content]').count(),0);
       assert.equal(await view.getByText('上下文已压缩',{exact:true}).count(),1);
       assert.equal(await page.evaluate(()=>window.__scrollWire.detailCalls??0),0,'Known private records never request a body');
       results.push(name+' '+kind+' keeps physical boundaries without scheduling a deferred row');
       continue;
      }
      await until(()=>page.evaluate(()=>!!window.__scrollWire.releaseRaw),'The deferred record starts before reaching the reading line');
      await page.waitForTimeout(250);
      const host=view.locator('[data-history-record-content]');
      assert.equal(await host.getByText('正在读取内容',{exact:true}).count(),0,'Unclassified records cannot create status rows');
      const rect=await host.boundingBox();
      assert(rect&&rect.height<1,'An unseen record must not invent layout height: '+rect?.height);
      assert(await view.evaluate(n=>n.scrollHeight-n.scrollTop-n.clientHeight>30),'The reader is parked in history');
      const top=await anchor.evaluate(n=>n.getBoundingClientRect().top);
      await page.evaluate(()=>window.__scrollWire.releaseRaw());
      if(kind.startsWith('empty'))await until(()=>host.count().then(n=>!n),'Empty source record disappears');
      else await host.getByText(/^Resolved body/).waitFor({state:'attached'});
      await frame(page);await page.waitForTimeout(200);
      assert(Math.abs((await anchor.evaluate(n=>n.getBoundingClientRect().top))-top)<=2,kind+' projection moved a settled line');
      assert.equal(await view.getByText('上下文已压缩',{exact:true}).count(),1,'The actual public compaction remains a single row');
      results.push(name+' '+kind+' deferred record preserves the reading line and public compaction');
     }
     continue;
    }
    if(scene==='media'){
     await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=media');
     const preview=page.locator('[data-chat-media-preview]'),image=preview.locator('img');
     await preview.waitFor();
     const before=await preview.boundingBox();
     assert(Math.abs(before.height/before.width-.75)<.02,'The preview reserves its reading height before decoding');
     await image.evaluate(node=>node.decode());await frame(page);
     const decoded=await preview.boundingBox();
     assert(Math.abs(decoded.height-before.height)<1,'Decode does not resize the conversation');
     await image.dispatchEvent('error');await frame(page);
     const failed=await preview.boundingBox();
     assert(Math.abs(failed.height-before.height)<1,'Failure retains the same preview height');
     assert.equal(await preview.isDisabled(),true);
     assert(await page.getByText('The paragraph after the image.',{exact:true}).isVisible());
     results.push(name+' media decode and failure preserve reading geometry');continue;
    }
    if(scene==='scrollbar'){
     const url='http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=';
     await page.goto(url+'scrollbar');
     const bar=page.getByRole('scrollbar'),thumb=bar.locator('[data-history-thumb]'),scroll=page.locator('[data-chat-scroll]');
     await until(()=>bar.getAttribute('aria-valuenow').then(value=>value==='100'),'The true tail is at 100%');
     await emptyTurnIndex(page);
     const box=await bar.boundingBox(),handle=await thumb.boundingBox();
     assert(handle.height/box.height<.05,'The handle represents the whole source');
     await page.mouse.move(box.x+box.width/2,handle.y+handle.height/2);
     await page.mouse.down();
     const travel=box.height-handle.height,thumbY=fraction=>box.y+handle.height/2+travel*fraction;
     for(const fraction of [.8,.55,.25])await page.mouse.move(box.x+box.width/2,thumbY(fraction),{steps:3});
     assert.deepEqual(await page.evaluate(()=>window.__scrollWire.seeks),[],'Dragging does not issue overlapping reads');
     await page.evaluate(()=>{window.__scrollWire.thinLanding='page:512';});
     await page.mouse.up();
     await until(()=>scroll.evaluate(el=>el.textContent.includes('Message 511')&&el.scrollHeight>=2*el.clientHeight),'A thin destination gains a viewport of reading room');
     assert.equal(await page.evaluate(()=>window.__scrollWire.seeks.length),1);
     await until(async()=>{
      const placed=await thumb.boundingBox(),target=box.y+box.height*.25;
      return placed && placed.y<=target+2 && placed.y+placed.height>=target-2;
     },'The destination is within the thumb representing the visible source range');
     // Hide rows 0–127 for this seek only. A late prefetch from the previous
     // position may still arrive before either side of the page:64 boundary.
     await page.evaluate(()=>{window.__scrollWire.blankSeek=[];});
     await bar.press('Home');
     await until(()=>scroll.evaluate(el=>el.textContent.includes('Message 128 —')&&el.scrollTop<2),'Home crosses two invisible pages without another gesture');
     const hidden=await page.evaluate(()=>{
      const wire=window.__scrollWire,seen=wire.blankSeek;
      wire.blankSeek=null;
      return seen;
     });
     assert.deepEqual(hidden,['older','newer'],'Home traverses both hidden ranges once');
     await bar.press('Home');
     await until(()=>scroll.evaluate(el=>el.textContent.includes('Message 0 —')&&el.scrollTop<2),'Home opens the beginning');
     assert.equal(await bar.getAttribute('aria-valuenow'),'0');
     await bar.press('End');
     await until(()=>scroll.evaluate(el=>el.textContent.includes('Message 2047')&&Math.abs(el.scrollHeight-el.clientHeight-el.scrollTop)<2),'End follows the real latest output');
     await page.mouse.move(box.x-80,box.y+box.height/2);
     const positions=[];
     for(let i=0;i<8;i++){await page.mouse.wheel(0,-box.height/3);await frame(page);positions.push(Number(await bar.getAttribute('aria-valuenow')));}
     assert(positions.at(-1)<100&&positions.at(-1)>94&&positions.every((value,i)=>!i||value<=positions[i-1]),'Ordinary wheel navigation tracks the source, '+positions);
     writeFileSync(join(evidence,name+'-global.json'),JSON.stringify({handle,box,positions,seeks:await page.evaluate(()=>window.__scrollWire.seeks)},null,2));
     await page.goto(url+'complete');
     await until(()=>scroll.evaluate(el=>el.textContent.includes('Message 2047')),'Legacy history is painted');
     assert.equal(await bar.count(),0,'An older peer keeps its native scrollbar');
     results.push(name+' source-wide position, one request per drag, Home/End and legacy fallback');
     continue;
    }
    if(scene==='latency'){
     // Linux WebKit can settle with the reading line in the previous row's bottom padding.
     await page.setContent(`<div data-chat-scroll style="position:fixed;inset:0;overflow:auto">
      <div style="height:12px"></div>
      ${[1984,1985,1986].map(key=>`<div data-history-key="${key}" style="height:36px"><p style="height:24px;margin:0">Message ${key}</p></div>`).join('')}
      <div style="height:100vh"></div>
     </div>`);
     await page.locator('[data-chat-scroll]').evaluate(view=>{view.scrollTop=57;});
     const gapAnchor=await page.evaluate(point);
     assert.equal(gapAnchor.key,'1986','Measure the next paragraph when the reading line falls in row padding');
     assert.equal((await page.evaluate(point,gapAnchor)).top,gapAnchor.top);
     const open=async(blankPages,delay)=>{
      await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=complete&history-delay='+delay+'&history-empty='+blankPages);
      await emptyTurnIndex(page);
      const view=page.locator('[data-chat-scroll]');
      await until(()=>view.evaluate(el=>el.textContent.includes('Message 2047')),'Initial tail arrives before its adjacent page');
      await until(()=>view.evaluate(el=>el.scrollHeight-el.clientHeight-el.scrollTop<2),'Initial tail settles');
      await settleWheel(view);
      const box=await view.boundingBox();
      await page.mouse.move(box.x+box.width/2,box.y+box.height/2);
      return view;
     };
     const scroll=await open(0,450),box=await scroll.boundingBox();
     const gestureStarted=await page.evaluate(()=>performance.now());
     const samples=[];
     for(let gesture=0;gesture<28;gesture++){
      await page.mouse.wheel(0,-box.height/7);
      await page.waitForTimeout(45);
      samples.push(await scroll.evaluate(el=>({top:el.scrollTop,at:performance.now()})));
     }
     await until(()=>page.evaluate(()=>window.__scrollWire.slow.requests.length>0),'Continuous scrolling requests the older window');
     const requests=await page.evaluate(()=>window.__scrollWire.slow.requests);
     const first=requests[0];
     const beforeResponse=samples.filter(sample=>sample.at>=first.at&&sample.at<first.at+450);
     writeFileSync(join(evidence,name+'-network.json'),JSON.stringify({requests,samples},null,2));
     results.push(name+' up-scroll prefetch started with '+Math.round(first.top)+' px in reserve');
     const sparse=await open(2,100);
     await page.mouse.wheel(0,-100000); // one wheel input reaches the temporary top
     await until(()=>page.evaluate(()=>!!window.__scrollWire.slow.release),'One gesture requests the first sparse page');
     await settleWheel(sparse);
     const before=await page.evaluate(point);
     await page.evaluate(()=>window.__scrollWire.slow.release());
     await page.waitForTimeout(1400);
     const reads=await page.evaluate(()=>window.__scrollWire.slow.requests);
     const after=await page.evaluate(point,before);
     writeFileSync(join(evidence,name+'-sparse.json'),JSON.stringify({before,after,reads},null,2));
     assert(first.at<gestureStarted||first.top>=first.viewport,'LATE_PAGE: only '+first.top+' px left in a '+first.viewport+' px viewport');
     // A prepared response may finish between the first wheel event and
     // its first sampled paint. That frame must still have readable room.
     const observed=beforeResponse.length?beforeResponse:samples.slice(0,1);
     assert(observed.length>0&&observed.every(frame=>frame.top>1),
      'REACHED_TEMPORARY_TOP before an older page arrived');
     assert.equal(reads.length,4,'SPARSE_EDGE: cross two empty pages, admit one readable page, and warm its neighbour');
     assert(Math.abs(after.top-before.top)<=2,'Sparse history moved the reading line');
     assert.equal(await sparse.locator('[data-history-key]').count()>0,true);
     results.push(name+' one gesture crosses empty windows and keeps the same line when released');
     continue;
    }
    await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=short');
    const scroll=page.locator('[data-chat-scroll]');await page.getByText('The latest answer.',{exact:true}).waitFor();await frame(page);
    const shortGap=await scroll.evaluate(node=>{const last=node.querySelector('[data-history-key]').getBoundingClientRect();const style=getComputedStyle(node);return node.getBoundingClientRect().bottom-parseFloat(style.paddingBottom)-last.bottom;});
    const shortGeometry=await scroll.evaluate(node=>{
      const list=node.querySelector('[data-virtual-list]'),boundary=node.querySelector('[data-history-boundary=newer]');
      return{viewportHeight:node.clientHeight,paddingBottom:getComputedStyle(node).paddingBottom,
        listBottomMargin:list?getComputedStyle(list).marginBlockEnd:null,
        boundaryHeight:boundary?.getBoundingClientRect().height??null,
        boundaryTopMargin:boundary?getComputedStyle(boundary).marginBlockStart:null};
    });
    writeFileSync(join(evidence,name+'-short-geometry.json'),JSON.stringify({gap:shortGap,...shortGeometry},null,2));
    assert(shortGap<=32,'SHORT_TAIL_GAP: latest answer is '+shortGap+'px above the visible bottom');
    await page.evaluate(()=>window.__resize('60vh'));await frame(page);
    const resizedGap=await scroll.evaluate(node=>node.getBoundingClientRect().bottom-parseFloat(getComputedStyle(node).paddingBottom)-node.querySelector('[data-history-key]').getBoundingClientRect().bottom);
    assert(resizedGap<=32,'Short answers follow the available viewport when it shrinks');
    await page.screenshot({path:join(evidence,name+'-short.png')});
    results.push(name+' short answers stay above the footer during viewport resize');

    if(scene===scenes[0]){
     await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=outline');
     if(viewport.width===390){
      await until(()=>page.evaluate(()=>!!window.__scrollWire.releaseTail),'The opening transcript is held');
      assert.equal(await page.locator('[data-chat-turn-index],[data-turn-index-empty]').count(),0,'Narrow conversations omit the turn directory');
     }else{
      await page.getByRole('button',{name:'First question',exact:true}).waitFor();
      assert.equal(await scroll.locator('[data-history-key]').count(),0,'All turn markers arrive while the opening transcript is held');
      assert.equal(await page.getByRole('button',{name:'Last question',exact:true}).count(),1);
     }
     await page.evaluate(()=>window.__scrollWire.releaseTail());
     results.push(name+(viewport.width===390?' narrow conversations omit the turn directory':' the full turn directory opens ahead of a held transcript'));
     await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=dense');
     await until(()=>scroll.evaluate(el=>el.textContent.includes('Section '+(window.__scrollWire.count-16))),'Dense tail arrives');
     await emptyTurnIndex(page);
     await settledTranscript(page);
     await settleWheel(scroll);
     const box=await scroll.boundingBox();
     await page.mouse.move(box.x+box.width*.45,box.y+box.height*.45);
     await page.evaluate(()=>window.__scrollWire.hold=true);
     await page.mouse.wheel(0,-box.height);
     await until(()=>page.evaluate(()=>!!window.__scrollWire.held),'A swipe admits an older page');
     const mark=await page.evaluate(()=>window.__scrollWire.calls.length);
     await settleWheel(scroll);await page.evaluate(()=>window.__scrollWire.held());await page.waitForTimeout(450);
     const prepared=await page.evaluate(mark=>window.__scrollWire.calls.slice(mark).filter(call=>!call.newer),mark);
     assert(prepared.length<=1,'A settled gesture can prepare at most one adjacent page');
     if(prepared.length)assert(!await scroll.evaluate((el,cursor)=>el.textContent.includes('Section '+(Number(cursor.split(':')[1])-64)+' '),prepared[0].cursor),
      'The next prepared page cannot replace readable text after the gesture settles');
     results.push(name+' dense stream stops paging when the gesture stops');
    }
    await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene='+scene);
    await until(()=>scroll.evaluate(node=>node.textContent.includes('Message 2047')),'Latest message arrives');
    await until(()=>scroll.evaluate(node=>Math.abs(node.scrollHeight-node.clientHeight-node.scrollTop)<2),'Initial tail settles');
    const words=await page.evaluate(()=>({older:window.__labels.history_older,newer:window.__labels.history_newer}));
    assert.equal(await page.getByRole('button',{name:words.older,exact:true}).count(),0,'Normal conversation has no earlier-page button');
    assert.equal(await page.getByRole('button',{name:words.newer,exact:true}).count(),0,'Normal conversation has no later-page button');
    const bounds=await scroll.boundingBox();await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);
    // Repeated gestures move through more than the retained window, exercising
    // prepend, row measurement and actual newer-tail eviction together.
    // The first eviction prepends the missing beginning of the first row in
    // the long scene. In the complete scene, each record is its own message.
    const boundary=scene==='paragraph'?null:{
     cursor:'page:1536', key:scene==='long'?'1540:0:0':'1537:0:0',
    };
    if(boundary){
     await emptyTurnIndex(page);
     await page.evaluate(value=>{window.__scrollWire.boundary=value;},boundary);
    }
    for(let round=0;round<(boundary?96:40);round++){
     if(boundary&&await heldPageWanted(page))break;
     await page.mouse.wheel(0,-bounds.height);await page.waitForTimeout(120);
     await until(()=>page.evaluate(()=>!!window.__scrollWire.held||!Object.keys(window.__scrollWire.leases).length),'Page IO settles');
    }
    assert((await page.evaluate(()=>window.__scrollWire.calls.filter(call=>call.cursor!==null&&!call.newer).length))>=8,'Upward reading automatically crosses the retained page window');
    if(!boundary)await page.evaluate(()=>window.__scrollWire.hold=true);
    // Paragraph height and native wheel travel vary across fonts/engines.
    // Continue the real gesture until the reader joins prepared IO, with
    // the same bounded navigation budget used for the other direction.
    for(let attempt=0;attempt<96&&!await heldPageWanted(page);attempt++){
     await page.mouse.wheel(0,-bounds.height*.8);await page.waitForTimeout(60);
    }
    await until(()=>heldPageWanted(page),'Approaching the top joins the held older page');
    await settleWheel(scroll);
    if(scene==='long'){
     // The first visible message starts in the previous wrapper's bottom
     // padding. Its reading line must survive even a delayed WebKit write.
     // A wheel may still be coasting in WebKit when the fixture freezes IO.
     // Finish positioning the fixture before measuring any production response.
     await until(()=>scroll.evaluate((el,key)=>{
      el.scrollTop=0;
      return !!el.querySelector('[data-history-key="'+key+'"]');
     },boundary.key),'The held boundary is mounted for the anchor measurement');
     await frame(page);
     await until(async()=>{
      await page.evaluate(key=>{
       const view=document.querySelector('[data-chat-scroll]'),row=view.querySelector('[data-history-key="'+key+'"]');
       view.scrollTop+=row.getBoundingClientRect().top-view.getBoundingClientRect().top-2;
      },boundary.key);
      await frame(page);await settleWheel(scroll);
      return scroll.evaluate((view,key)=>Math.abs(view.querySelector('[data-history-key="'+key+'"]')?.getBoundingClientRect().top-view.getBoundingClientRect().top-2)<=1,boundary.key);
     },'The held fixture finishes positioning its boundary before IO release');
    }
    const before=await page.evaluate(point);
    if(scene==='long')assert.equal(before.key,boundary.key,'The retained boundary message is visible');
    const earlierReads=await page.evaluate(()=>window.__scrollWire.calls.filter(call=>!call.newer).length);
    await page.evaluate(()=>window.__scrollWire.held());
    const samples=[];
    for(let i=0;i<8;i++){await frame(page);samples.push(await page.evaluate(point,before));}
    const calls=await page.evaluate(()=>window.__scrollWire.calls);
    writeFileSync(join(evidence,name+'-anchor.json'),JSON.stringify({before,samples,calls},null,2));
    for(const actual of samples){assert.equal(actual.text,before.text);assert(Math.abs(actual.top-before.top)<=2,'PAGING_JITTER: '+JSON.stringify({before:{key:before.key,top:before.top},after:{key:actual.key,top:actual.top}}));}
    if(scene==='long')assert.equal(calls.filter(call=>!call.newer).length,earlierReads+1,
      'After the visible boundary arrives, only its next adjacent page warms');
    results.push(name+' automatic history paging preserves the visible row across measurement and eviction');

    const appended=await page.evaluate(()=>{const wire=window.__scrollWire;wire.count+=4;return wire.count-1;});
    await page.waitForTimeout(800);const reading=await page.evaluate(point,before);assert(Math.abs(reading.top-before.top)<=2,'New output does not pull a historical reader');
    await page.evaluate(()=>window.__scrollWire.holdNewer=true);
    for(let attempt=0;attempt<96&&!await heldPageWanted(page);attempt++){
     await page.mouse.wheel(0,bounds.height);await page.waitForTimeout(80);
    }
    await until(()=>heldPageWanted(page),'Downward reading joins the held newer page');
    // IO remains held while WebKit finishes the initiating wheel. The oracle
    // describes the line at commit time, exactly as the production reader does.
    await settleWheel(scroll);
    const newerPoint=await page.evaluate(point);await page.evaluate(()=>window.__scrollWire.held());
    const newerSamples=[];
    for(let i=0;i<8;i++){await frame(page);newerSamples.push(await page.evaluate(point,newerPoint));}
    writeFileSync(join(evidence,name+'-newer-anchor.json'),JSON.stringify({before:newerPoint,samples:newerSamples},null,2));
    for(const actual of newerSamples)
     assert(Math.abs(actual.top-newerPoint.top)<=2,`NEWER_PAGE_JUMP: reading line moved from ${newerPoint.top} to ${actual.top}`);
    results.push(name+' automatic newer paging preserves reading position');
    // The newer page can land within the return control's reveal distance.
    // Leave the live tail with a real gesture before exercising that action;
    // page arrival itself does not promise a visible return button.
    await page.mouse.wheel(0,-bounds.height);await settleWheel(scroll);
    await page.locator('[data-chat-bottom]:not([aria-hidden=true])').click();
    await until(()=>scroll.evaluate((node,index)=>node.textContent.includes('Message '+index)&&Math.abs(node.scrollHeight-node.clientHeight-node.scrollTop)<2,appended),'Jump returns to the actual live tail');
    await page.evaluate(()=>window.__resize('60vh'));await frame(page);
    await until(()=>scroll.evaluate(node=>Math.abs(node.scrollHeight-node.clientHeight-node.scrollTop)<2),'Tail stays pinned after viewport shrink');
    for(let i=0;i<3;i++){
     const last=await page.evaluate(()=>++window.__scrollWire.count-1);
     await until(()=>scroll.evaluate((node,index)=>node.textContent.includes('Message '+index)&&Math.abs(node.scrollHeight-node.clientHeight-node.scrollTop)<2,last),'Streaming growth follows only the actual live tail');
    }
    assert.deepEqual(errors,[]);assert.deepEqual(await page.evaluate(()=>window.__scrollWire.unknown),[]);
    results.push(name+' history reading is independent of live output and return-to-latest follows viewport resize');
    await page.screenshot({path:join(evidence,name+'.png')});
   }catch(error){failures.push({name,error:String(error)});await page.screenshot({path:join(evidence,name+'-failure.png')});writeFileSync(join(evidence,name+'-failure.json'),JSON.stringify(await page.evaluate(()=>({checkpointBefore:window.__checkpointBefore,checkpointWrites:window.__checkpointWrites,calls:window.__scrollWire?.calls,leases:window.__scrollWire?.leases,rows:[...document.querySelectorAll('[data-history-key]')].map(node=>({key:node.dataset.historyKey,top:node.getBoundingClientRect().top})),scroll:(()=>{const node=document.querySelector('[data-chat-scroll]');return{top:node.scrollTop,height:node.scrollHeight,viewport:node.clientHeight};})()})),null,2));throw error;}
   finally{
    await context.close();
    console.log('HISTORY_CASE_END',JSON.stringify({name,at:Date.now()}));
    writeFileSync(join(evidence,'progress.json'),JSON.stringify({engine,last:name,results,failures,at:Date.now()},null,2));
   }
   }
  }
  await browser.close();browser=null;
 }
 console.log(results.map(result=>'PASS '+result).join('\n'));
}finally{
 await browser?.close();await server?.close();rmSync(fixture,{recursive:true,force:true});
 const stable=JSON.stringify(before)===JSON.stringify(fingerprint());
 writeFileSync(join(evidence,'results.json'),JSON.stringify({results,failures,stable,scope:'Production ChatView and scroll hooks; bounded IO fixture and browser viewport resize, no native keyboard/touch acceptance.'},null,2));
 assert(stable,'Product source changed during browser verification');
}
