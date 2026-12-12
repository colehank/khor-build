// Production ChatView, virtual rows and scroll hooks; only the bounded history IO is simulated.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdtempSync,mkdirSync,writeFileSync,rmSync,readFileSync,readdirSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {join} from 'node:path';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';

const gui=fileURLToPath(new URL('..',import.meta.url));
const evidence=process.env.HISTORY_SCROLL_UI_EVIDENCE??process.env.FILE_HANDOFF_OUT;
assert(evidence,'Provide a private evidence directory');mkdirSync(evidence,{recursive:true});
const engines=(process.env.HISTORY_SCROLL_ENGINES??'chromium,webkit').split(',');
const widths=(process.env.HISTORY_SCROLL_WIDTHS??'1100,390').split(',');
const scenes=(process.env.HISTORY_SCROLL_SCENES??'long,paragraph,complete,latency,scrollbar').split(',');
const port=Number(process.env.HISTORY_SCROLL_PORT??24916);
assert(engines.every(engine=>['chromium','webkit'].includes(engine)),'Unknown engine');
assert(widths.every(width=>['1100','390'].includes(width)),'Unknown viewport');
assert(scenes.every(scene=>['long','paragraph','complete','latency','scrollbar'].includes(scene)),'Unknown history scene');
const fixture=mkdtempSync(join(gui,'.history-search-check-scroll-'));
const files=directory=>readdirSync(directory,{withFileTypes:true}).flatMap(item=>item.isDirectory()?files(join(directory,item.name)):[join(directory,item.name)]);
const fingerprint=()=>Object.fromEntries([...files(join(gui,'src')),fileURLToPath(import.meta.url)].map(file=>[file.slice(gui.length+1),createHash('sha256').update(readFileSync(file)).digest('hex')]));
const before=fingerprint();
writeFileSync(join(fixture,'index.html'),'<div id="root"></div><script type="module" src="./probe.tsx"></script>');
writeFileSync(join(fixture,'probe.tsx'),`
import React,{useState} from 'react';import {createRoot} from 'react-dom/client';
import {ChatView} from '/src/views/ChatView';import {TooltipProvider} from '/src/components/ui/tooltip';
import {gui} from '/src/gen/catalog';import '/src/styles/tokens.css';import '/src/styles/app.css';
function Probe(){const [height,resize]=useState('100vh');window.__resize=resize;window.__labels=gui;
return <TooltipProvider><main style={{height,display:'flex',flexDirection:'column',minHeight:0}}>
<ChatView id="observe/scroll" still binding={new URLSearchParams(location.search).get('scene')||'long'}/>
</main></TooltipProvider>;}
createRoot(document.getElementById('root')).render(<Probe/>);
`);
function transport(){
 const encoder=new TextEncoder(),wire=window.__scrollWire={count:2048,calls:[],seeks:[],leases:{},hold:false,held:null,unknown:[]};let serial=0;
 const invoke=async(cmd,args={})=>{
  if(cmd.startsWith('plugin:event|'))return 0;
  if(cmd==='devices'||cmd==='workspaces')return [];
  if(cmd==='history_begin'){const key='read-'+ ++serial;wire.leases[key]=false;return key;}
  if(cmd==='history_cancel'){delete wire.leases[args.requestKey];return;}
  if(cmd==='history_seek'){
   assertLease(args.requestKey);wire.seeks.push(args.fraction);
   await new Promise(resolve=>setTimeout(resolve,90));
   delete wire.leases[args.requestKey];
   return 'page:'+Math.max(64,Math.round((args.fraction*wire.count)));
  }
  if(cmd!=='history_page'){wire.unknown.push(cmd);throw new Error('Unexpected API '+cmd);}
  assertLease(args.requestKey);wire.calls.push({binding:args.binding,cursor:args.cursor,newer:args.newer});
  const count=args.binding==='short'?1:wire.count,at=args.cursor===null?count:Number(args.cursor.split(':')[1]);
  const start=args.newer?at:Math.max(0,at-64),end=args.newer?Math.min(count,at+64):at;
  const entries=Array.from({length:end-start},(_,offset)=>start+offset).map(index=>({
   key:index+':0',starts_message:args.binding==='short'||args.binding==='complete'||(args.binding!=='paragraph'&&index%7===0),
   record:{start:index*1000,end:(index+1)*1000,item:0,cursor:'row:'+index,missing_start:false,missing_end:false},
   frame:{kind:'note',update:{update:{sessionUpdate:'agent_message_chunk',content:{type:'text',text:args.binding==='short'?'The latest answer.':
    'Message '+index+' — '+('稳定的阅读位置。'.repeat(1+index%2))+'\n\n'}}}}
  }));
  if(args.binding==='dense'){
   // ACP streams short tokens. Several physical pages can fit on one screen.
   for(const [offset,entry] of entries.entries()){
    const index=start+offset;
    entry.starts_message=index===0;
    entry.frame.update.update.content.text=index%16===0?'\n\nSection '+index+' ':index%4===0?' **note** ':'字';
   }
  }
  const value={entries,references:[],...(args.binding==='scrollbar'?{source_bytes:count*1000}:{}),older:start?'page:'+start:null,newer:'page:'+end,has_more:args.newer&&end<count,reset:false,encoded_bytes:0};
  if(wire.thinLanding===args.cursor && !args.newer){
   wire.thinLanding=null;
   value.entries=value.entries.slice(-1);
  }
  if(wire.blankSeek>0){
   wire.blankSeek--;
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
  // The gesture test arms this after the separate turn scan has settled.
  const boundary=wire.boundary;
  const atBoundary=boundary&&!args.newer&&args.cursor===boundary.cursor;
  if(atBoundary||(wire.hold&&!args.newer&&args.cursor!==null)||(wire.holdNewer&&args.newer&&entries.length)){
   wire.boundary=null;
   wire.hold=false;wire.holdNewer=false;await new Promise(resolve=>{wire.held=()=>{wire.held=null;resolve();};});
  }
  delete wire.leases[args.requestKey];return value;
 };
 function assertLease(key){if(!(key in wire.leases)||wire.leases[key])throw new Error('Missing or reused lease');wire.leases[key]=true;}
 window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main',windowLabel:'main'}},transformCallback:()=>0,unregisterCallback:()=>{},convertFileSrc:path=>path,invoke};
 window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
}
const until=async(check,label)=>{const deadline=Date.now()+15000;while(!await check()){assert(Date.now()<deadline,label);await new Promise(resolve=>setTimeout(resolve,30));}};
// Synthetic scroll scenes contain only agent output. The turn rail walks the
// same transport to the beginning before it can establish an empty index.
const emptyTurnIndex=page=>page.locator('[data-turn-index-empty]').waitFor({state:'attached'});
const frame=page=>page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
async function settleWheel(view){
 await view.evaluate(async el=>{
  // The compositor may keep scrolling for several frames after mouse.wheel
  // resolves. Virtual rows may also finish measuring during that travel.
  let top=el.scrollTop,height=el.scrollHeight;
  const start=performance.now();let unchangedSince=start;
  while(performance.now()-start<2000){
   await new Promise(requestAnimationFrame);
   if(el.scrollTop!==top||el.scrollHeight!==height){
    top=el.scrollTop;height=el.scrollHeight;unchangedSince=performance.now();
   }else if(performance.now()-unchangedSince>=120)return;
  }
  throw new Error('The reader was still moving with history IO held');
 });
}
// Keep the actual visible row and its text as the oracle, rather than scrollTop,
// which must legitimately change when a page is inserted or trimmed above it.
function point(saved){
 const view=document.querySelector('[data-chat-scroll]'),top=view.getBoundingClientRect().top;
 const nodes=[...view.querySelectorAll('[data-history-key]')];
 const node=saved?nodes.find(node=>node.dataset.historyKey===saved.key):nodes.find(node=>node.getBoundingClientRect().bottom>top+20);
 if(!node)throw new Error('Visible reading row is missing');
 const text=[...node.querySelectorAll('p')].find(paragraph=>saved?paragraph.textContent===saved.text:paragraph.getBoundingClientRect().bottom>top+20);
 if(!text)throw new Error('Visible reading text is missing');
 return {key:node.dataset.historyKey,text:text.textContent,top:text.getBoundingClientRect().top-top,scrollTop:view.scrollTop,height:view.scrollHeight,viewport:view.clientHeight};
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
   const context=await browser.newContext({viewport,locale:'zh-CN',colorScheme:'dark'}),page=await context.newPage(),errors=[];
   page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(error.message));await page.addInitScript(transport);
   const name=engine+'-'+viewport.width+'-'+scene;
   try{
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
     await page.evaluate(()=>{window.__scrollWire.blankSeek=2;});
     await bar.press('Home');
     await until(()=>scroll.evaluate(el=>el.textContent.includes('Message 128 —')&&el.scrollTop<2),'Home crosses two invisible pages without another gesture');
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
     const open=async(blankPages,delay)=>{
      await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=complete');
      await emptyTurnIndex(page);
      const view=page.locator('[data-chat-scroll]');
      await until(()=>view.evaluate(el=>el.scrollHeight-el.clientHeight-el.scrollTop<2),'Initial tail settles');
      await page.evaluate(({blankPages,delay})=>{window.__scrollWire.slow={blankPages,delay,requests:[]};},{blankPages,delay});
      const box=await view.boundingBox();
      await page.mouse.move(box.x+box.width/2,box.y+box.height/2);
      return view;
     };
     const scroll=await open(0,450),box=await scroll.boundingBox();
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
     assert(first.top>=first.viewport,'LATE_PAGE: only '+first.top+' px left in a '+first.viewport+' px viewport');
     assert(beforeResponse.length>0&&beforeResponse.every(frame=>frame.top>1),'REACHED_TEMPORARY_TOP before an older page arrived');
     assert.equal(reads.length,3,'SPARSE_EDGE: finish one gesture across empty and non-rendered pages, then stop');
     assert(Math.abs(after.top-before.top)<=2,'Sparse history moved the reading line');
     assert.equal(await sparse.locator('[data-history-key]').count()>0,true);
     results.push(name+' one gesture crosses empty windows and keeps the same line when released');
     continue;
    }
    await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=short');
    const scroll=page.locator('[data-chat-scroll]');await page.getByText('The latest answer.',{exact:true}).waitFor();await frame(page);
    const shortGap=await scroll.evaluate(node=>{const last=node.querySelector('[data-history-key]').getBoundingClientRect();return node.getBoundingClientRect().bottom-last.bottom;});
    assert(shortGap<=32,'SHORT_TAIL_GAP: latest answer is '+shortGap+'px above the visible bottom');
    await page.evaluate(()=>window.__resize('60vh'));await frame(page);
    const resizedGap=await scroll.evaluate(node=>node.getBoundingClientRect().bottom-node.querySelector('[data-history-key]').getBoundingClientRect().bottom);
    assert(resizedGap<=32,'Short answers follow the available viewport when it shrinks');
    await page.screenshot({path:join(evidence,name+'-short.png')});
    results.push(name+' short answers stay above the footer during viewport resize');

    if(scene===scenes[0]){
     await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?scene=dense');
     await until(()=>scroll.evaluate(el=>el.textContent.includes('Section 2032')),'Dense tail arrives');
     await emptyTurnIndex(page);
     // The first dense window is shorter than the viewport. Let automatic
     // tail filling finish before holding the separate gesture-driven read.
     await settleWheel(scroll);
     const box=await scroll.boundingBox();
     await page.mouse.move(box.x+box.width*.45,box.y+box.height*.45);
     await page.evaluate(()=>window.__scrollWire.hold=true);
     await page.mouse.wheel(0,-box.height);
     await until(()=>page.evaluate(()=>!!window.__scrollWire.held),'A swipe admits an older page');
     const mark=await page.evaluate(()=>window.__scrollWire.calls.length);
     await settleWheel(scroll);await page.evaluate(()=>window.__scrollWire.held());await page.waitForTimeout(450);
     assert.deepEqual(await page.evaluate(mark=>window.__scrollWire.calls.slice(mark).filter(call=>!call.newer),mark),[],
      'A settled gesture cannot buy another page on each response or layout change');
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
     if(boundary&&await page.evaluate(()=>!!window.__scrollWire.held))break;
     await page.mouse.wheel(0,-bounds.height);await page.waitForTimeout(120);
     await until(()=>page.evaluate(()=>!!window.__scrollWire.held||!Object.keys(window.__scrollWire.leases).length),'Page IO settles');
    }
    assert((await page.evaluate(()=>window.__scrollWire.calls.filter(call=>call.cursor!==null&&!call.newer).length))>=8,'Upward reading automatically crosses the retained page window');
    if(!boundary)await page.evaluate(()=>window.__scrollWire.hold=true);
    for(let attempt=0;attempt<8&&!await page.evaluate(()=>!!window.__scrollWire.held);attempt++){
     await page.mouse.wheel(0,-bounds.height*.8);await page.waitForTimeout(60);
    }
    await until(()=>page.evaluate(()=>!!window.__scrollWire.held),'Approaching the top automatically holds the next older page');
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
     await page.evaluate(key=>{
      const view=document.querySelector('[data-chat-scroll]'),row=view.querySelector('[data-history-key="'+key+'"]');
      view.scrollTop+=row.getBoundingClientRect().top-view.getBoundingClientRect().top-2;
     },boundary.key);
     await settleWheel(scroll);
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
    if(scene==='long')assert.equal(calls.filter(call=>!call.newer).length,earlierReads,'A filled older page answers the pending gesture');
    results.push(name+' automatic history paging preserves the visible row across measurement and eviction');

    const appended=await page.evaluate(()=>{const wire=window.__scrollWire;wire.count+=4;return wire.count-1;});
    await page.waitForTimeout(800);const reading=await page.evaluate(point,before);assert(Math.abs(reading.top-before.top)<=2,'New output does not pull a historical reader');
    await page.evaluate(()=>window.__scrollWire.holdNewer=true);
    for(let attempt=0;attempt<96&&!await page.evaluate(()=>!!window.__scrollWire.held);attempt++){
     await page.mouse.wheel(0,bounds.height);await page.waitForTimeout(80);
    }
    await until(()=>page.evaluate(()=>!!window.__scrollWire.held),'Downward reading automatically requests the next newer page');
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
    await page.locator('[data-chat-bottom]').click();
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
   }catch(error){failures.push({name,error:String(error)});await page.screenshot({path:join(evidence,name+'-failure.png')});writeFileSync(join(evidence,name+'-failure.json'),JSON.stringify(await page.evaluate(()=>({calls:window.__scrollWire.calls,leases:window.__scrollWire.leases,rows:[...document.querySelectorAll('[data-history-key]')].map(node=>({key:node.dataset.historyKey,top:node.getBoundingClientRect().top})),scroll:(()=>{const node=document.querySelector('[data-chat-scroll]');return{top:node.scrollTop,height:node.scrollHeight,viewport:node.clientHeight};})()})),null,2));throw error;}
   finally{await context.close();}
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
