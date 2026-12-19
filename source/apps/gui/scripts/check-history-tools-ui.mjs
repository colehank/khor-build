// Production ChatView; seven of nine calls remain outside the loaded window.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdtempSync,writeFileSync,rmSync,mkdirSync,readFileSync,readdirSync,statSync} from 'node:fs';
import {fileURLToPath} from 'node:url';import {join} from 'node:path';
import {createServer} from 'vite';import {chromium,webkit} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url)),out=process.env.HISTORY_TOOLS_EVIDENCE;
assert(out,'Provide a private evidence directory');mkdirSync(out,{recursive:true});
const files=directory=>readdirSync(directory,{withFileTypes:true}).flatMap(item=>statSync(join(directory,item.name)).isDirectory()?files(join(directory,item.name)):[join(directory,item.name)]);
const fingerprint=()=>Object.fromEntries([...files(join(gui,'src')),fileURLToPath(import.meta.url)].map(file=>[file.slice(gui.length+1),createHash('sha256').update(readFileSync(file)).digest('hex')]));
const before=fingerprint();writeFileSync(join(out,'source-before.json'),JSON.stringify(before,null,2));
const fixture=mkdtempSync(join(gui,'.history-tools-check-')),port=24918;
writeFileSync(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
writeFileSync(join(fixture,'probe.tsx'),`import React from 'react';import{createRoot}from'react-dom/client';import{ChatView}from'/src/views/ChatView';import{TooltipProvider}from'/src/components/ui/tooltip';import '/src/styles/tokens.css';import '/src/styles/app.css';import '/src/styles/glisse-theme.css';import{flushSync}from'react-dom';
const root=createRoot(document.getElementById('root'));
const repaint=()=>root.render(<TooltipProvider><main style={{height:'100vh',display:'flex',flexDirection:'column'}}><ChatView id="observe/tools" binding="tools-fixture" still/></main></TooltipProvider>);
window.repeatParent=()=>{for(let i=0;i<10;i++)flushSync(repaint);};repaint();`);
function transport(){
 const pixel='iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aT2kAAAAASUVORK5CYII=';
 const mode=new URLSearchParams(location.search).get('mode')??'normal',total=mode==='large'?260:9;
 const encoder=new TextEncoder(),wire=window.__toolsWire={pages:0,activity:[],record:0,project:0,recordIds:[],held:null,delay:true,fail:true,counts:[]};let serial=0;
 new MutationObserver(()=>{for(const el of document.querySelectorAll('[data-chat-older-tools] [data-chat-activity-count]')){const n=Number(el.textContent);if(n>0&&wire.counts.at(-1)!==n)wire.counts.push(n)}}).observe(document,{subtree:true,childList:true,characterData:true});
 const raw=i=>({kind:'update',notification:{sessionId:'sample',update:{sessionUpdate:'tool_call',toolCallId:'call-'+i,title:'Tool '+i,kind:'execute',status:'completed',rawInput:{command:'command '+i},content:[{type:'content',content:{type:'text',text:'Result body '+i}}]}}});
 const item=i=>{const value=raw(i),u=value.notification.update;if(['rich','results'].includes(mode)){
  if(i===0)u.rawOutput={type:'commandExecution',commandActions:[{type:'read',name:'README.md'}]};
  if(i===1){u.rawOutput={type:'fileChange',changes:[{path:'/work/file.txt',diff:'@@ -1 +1 @@\n-old\n+new'}]};u.content=[];}
  if(i===2){u.rawOutput={type:'imageGeneration',result:pixel,savedPath:'/work/result.png'};u.rawInput=null;u.content=[];}
  if(i===3){u.rawOutput={type:'mcpToolCall',result:{content:[{type:'resource',resource:{uri:'file:///work/video.mp4',mimeType:'video/mp4',blob:'aGVsbG8='}}]}};u.rawInput=null;u.content=[];}
 }if(['acp','acp-results','media-revisit'].includes(mode)){
  u.title=['读取 README.md','修改 /work/file.txt','查看图片','播放视频'][i]??u.title;u.name=['read_file','edit_file','image_result','video_result'][i];
  if(i===0){u.kind='read';u.rawInput={path:'/work/README.md'};u.locations=[{path:'/work/README.md',line:1}];}
  if(i===1){u.kind='edit';u.rawInput=null;u.content=[{type:'diff',path:'/work/file.txt',oldText:'old',newText:'new'}];}
  if(i===2){u.rawInput=null;u.content=[{type:'content',content:{type:'image',mimeType:'image/png',data:pixel}}];}
  if(i===3){u.rawInput=null;u.content=[{type:'content',content:{type:'resource',resource:{uri:'file:///work/video.mp4',mimeType:'video/mp4',blob:'aGVsbG8='}}}];}
 }return value;};
 const text=i=>JSON.stringify(item(i))+'\n',pos=i=>({start:i*10000,end:i*10000+encoder.encode(text(i)).length,item:0});
 const group={...(['results','acp-results','media-revisit'].includes(mode)?{media_count:2,media_revision:pos(3)}:{}),position:pos(0),count:total,closed:true,latest:{id:'call-8',title:'Tool 8',kind:'execute',status:'completed'}};
 const tool=i=>({summary:{...(['results','acp-results','media-revisit'].includes(mode)?{media_count:i===2||i===3?1:0,media_revision:pos(i)}:{}),...(['rich','results'].includes(mode)&&i<3?{presentation:{action:['read','edit','imageGeneration'][i],subject:i===0?'README.md':i===1?'/work/file.txt':null}}:{}),position:pos(i),selected:pos(i),id:'call-'+i,title:['acp','acp-results','media-revisit'].includes(mode)?['读取 README.md','修改 /work/file.txt','查看图片','播放视频'][i]??'Tool '+i:'Tool '+i,kind:['acp','acp-results','media-revisit'].includes(mode)&&i===1?'edit':'execute',status:'completed',detail:true,group,span:group},cursor:'tool:'+i,selected_cursor:'tool:'+i});
 const entry=i=>({key:pos(i).start+':0',starts_message:false,tool_deferred:true,record:{...pos(i),cursor:'tool:'+i,missing_start:false,missing_end:false},frame:{kind:'note',update:{sessionId:'sample',update:{sessionUpdate:'tool_call',toolCallId:'call-'+i,title:'Tool '+i,kind:'execute',status:'completed'}}}});
 const invoke=async(cmd,args={})=>{
  if(cmd.startsWith('plugin:event|'))return 0;if(cmd==='devices'||cmd==='workspaces')return [];
  if(cmd==='history_begin')return 'lease-'+ ++serial;if(cmd==='history_cancel')return;
  if(cmd==='history_turns')return {state:'ready',snapshot:'snapshot',turns:[],older:null};
  if(cmd==='history_activity'){
   wire.activity.push(args.query.kind);const q=args.query;if(mode==='legacy')throw new Error('Unknown command history_activity');if(mode==='complete')return {read:{state:'unsupported',calls:[],records:[],handled:[],more:false},tools:[],records:[],snapshot:'snapshot'};
   if(q.kind==='locate'&&wire.delay)await new Promise(resolve=>setTimeout(resolve,200));
   const all=Array.from({length:total},(_,i)=>tool(i)),boundary=q.after?Math.floor(q.after.start/10000):null;
   const selected=q.kind==='tools'?all.filter(t=>(!q.media_only||t.summary.media_count>0)&&(boundary===null||(q.backwards?t.summary.position.start<q.after.start:t.summary.position.start>q.after.start))):[];
   const tools=q.kind==='tools'?(q.backwards?selected.slice(-128):selected.slice(0,128)):q.kind==='locate'?q.positions.map(p=>tool(Math.floor(p.start/10000))):q.kind==='ranges'&&['raw','growing'].includes(mode)?[tool(7)]:[];
   const records=q.kind==='records'?[{...q.call,cursor:'tool:'+Math.floor(q.call.start/10000),missing_start:false,missing_end:false}]:[];
   return {read:{state:'ready',calls:tools.map(x=>x.summary),records:records.map(({cursor,missing_start,missing_end,...p})=>p),handled:q.kind==='ranges'&&['raw','growing'].includes(mode)?q.positions:[],more:q.kind==='tools'&&selected.length>128},tools,records,snapshot:'snapshot'};
  }
  if(cmd==='history_page'){
   wire.pages++;if(args.cursor!==null&&!args.newer)await new Promise(resolve=>{wire.held=resolve});
   return {entries:mode==='complete'?Array.from({length:total},(_,i)=>entry(i)):['raw','growing'].includes(mode)?[]:[...(['offset','media-revisit'].includes(mode)?[{key:'0:prefix',starts_message:true,record:null,frame:{kind:'note',update:{sessionId:'sample',update:{sessionUpdate:'agent_message_chunk',content:{type:'text',text:'Earlier conversation paragraph.\n\n'.repeat(120)}}}}}]:[]),entry(total-2),entry(total-1)],observation:mode==='growing'?'snapshot:'+wire.pages:'snapshot',older:['growing','offset','results','complete','acp-results','media-revisit'].includes(mode)?null:'before7',newer:'snapshot',has_more:false,references:['raw','growing'].includes(mode)?[{...pos(7),cursor:'tool:7',missing_start:false,missing_end:false}]:[],encoded_bytes:1500,source_bytes:mode==='growing'?100000+wire.pages:100000,reset:false};
  }
  if(cmd==='history_record'){
   wire.record++;wire.recordIds.push(Number(args.cursor.split(':')[1]));if(mode==='media-revisit')await new Promise(resolve=>setTimeout(resolve,1000));if(mode==='failure'&&wire.fail){wire.fail=false;throw new Error('Temporary transport failure');}if(mode==='cancel'&&wire.delay)await new Promise(resolve=>{wire.releaseDetail=()=>{wire.delay=false;resolve()}});const i=Number(args.cursor.split(':')[1]),bytes=encoder.encode(text(i)),from=args.from-pos(i).start;
   return {offset:args.from,next:null,data:btoa(String.fromCharCode(...bytes.slice(from)))};
  }
  if(cmd==='history_projection'){
   wire.project++;const i=Number(args.cursor.split(':')[1]);if(args.scaffold===null)return {record:{...pos(i),item:null,cursor:args.cursor,missing_start:false,missing_end:false},entries:[],transforms:[],complete:false};const body=JSON.parse(args.scaffold);
   return {record:{...pos(i),item:null,cursor:args.cursor,missing_start:false,missing_end:false},entries:[{key:'projection:0',record:null,starts_message:false,frame:{kind:'note',update:body.notification}}],transforms:[],complete:true};
  }
  throw Error('Unexpected API '+cmd);
 };
 window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main',windowLabel:'main'}},invoke,transformCallback:()=>0,unregisterCallback:()=>{},convertFileSrc:path=>path};window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
}
// The read-only composer floats over the viewport. Like a reader, scroll
// a covered action into view before clicking. Never click through its glass.
async function clickTool(page,button){
 await button.waitFor();
 // Keep the wheel away from horizontally scrollable tool output. In WebKit
 // the nested <pre> can consume the wheel even when the outer page can move.
 for(let attempt=0;attempt<6;attempt++){
  const {visible,delta,x,y}=await button.evaluate(async el=>{
   const pane=el.closest('[data-chat-scroll]'),view=pane.getBoundingClientRect();
   const bottom=Math.min(view.bottom,document.querySelector('[data-chat-box]').getBoundingClientRect().top);
   const y=(view.top+bottom)/2,x=view.left+12;
   const before=el.getBoundingClientRect();
   await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
   const box=el.getBoundingClientRect(),center=box.top+box.height/2;
   const stable=Math.abs(box.top-before.top)<1&&Math.abs(box.left-before.left)<1;
   const visible=stable&&center>=view.top&&center<bottom&&el.contains(document.elementFromPoint(box.left+box.width/2,center));
   return {visible,delta:Math.round(center-y),x,y};
  });
  // A timed-out trial click can already have delivered DOM events in WebKit.
  if(visible){await button.click({timeout:5000});return;}
  await page.mouse.move(x,y);
  await page.mouse.wheel(0,delta);
  await page.waitForTimeout(150);
 }
 assert.fail('Tool action remained covered after scrolling');
}
let server,browser;const results=[];
try{
 server=await createServer({root:gui,configFile:join(gui,'vite.config.ts'),cacheDir:join(out,'vite-cache'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port,strictPort:true,hmr:false},clearScreen:false});await server.listen();
 for(const [name,type]of [['chromium',chromium],['webkit',webkit]]){
  if(process.env.HISTORY_TOOLS_ENGINE&&process.env.HISTORY_TOOLS_ENGINE!==name)continue;
  browser=await type.launch(name==='chromium'?{headless:true,channel:'chrome'}:{headless:true});
  for(const width of [1100,390])for(const mode of ['normal','raw','legacy','failure','cancel','large','rich','acp','growing','offset','results','complete','acp-results','media-revisit']){if(process.env.HISTORY_TOOLS_MODE&&process.env.HISTORY_TOOLS_MODE!==mode)continue;const page=await browser.newPage({viewport:{width,height:844},locale:'zh-CN',colorScheme:'dark'}),errors=[];page.on('pageerror',e=>errors.push(e.message));await page.addInitScript(transport);
   try{
    await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html?mode='+mode);
    await page.evaluate(()=>document.documentElement.dataset.theme='dark');
    const group=page.locator('[data-chat-older-tools]').first();await group.waitFor();
    const readonly=page.locator('[data-chat-box]');
    assert.equal(await readonly.locator('[data-session-readonly-model][data-known="false"]').textContent(),'模型未知','Missing observation metadata is explicit');
    assert.equal(await readonly.locator('[data-session-readonly-permission][data-known="false"]').textContent(),'权限未知','Permission is not inferred from read-only access');
    if(mode==='legacy'){
     const partial=page.locator('[data-chat-activity-partial="true"] [data-chat-older-tools]').first();
     await partial.waitFor();
     assert.match(await partial.textContent(),/已加载工具调用/,'Old peers explicitly qualify the loaded range');
     assert.equal(await partial.locator('[data-chat-activity-count]').textContent(),'2');
     assert.equal(await partial.locator('[data-chat-activity-preview="call-8"]').count(),1);
     assert.equal(await page.locator('[data-chat-activity-partial="false"] [data-chat-activity-count]').count(),0,'Old peers never present a total for an incomplete range');
     results.push({name,width,mode});continue;
    }
    const expected=mode==='large'?260:9;
    await page.waitForFunction(count=>document.querySelector('[data-chat-older-tools]')?.textContent.includes(String(count)),expected,{timeout:5000});
    assert.equal(await group.locator('[data-chat-activity-count]').textContent(),String(expected),'The badge uses the complete source count');
    if(['results','acp-results','media-revisit'].includes(mode)){
     await page.locator('[data-chat-result-media] [data-chat-image]').first().waitFor();
     assert.equal(await page.locator('[data-chat-result-media] [data-chat-image]').count(),1,'Public image results remain visible outside the closed process');
     assert.equal(await page.locator('[data-tool-body]:visible').count(),0,'Publishing a result does not expand the tool details');
     assert(await page.evaluate(()=>window.__toolsWire.recordIds.every(id=>id===2||id===3)),'Only public result bodies are hydrated before disclosure');
    }
    if(mode==='offset'){
     await page.waitForTimeout(500);
     const scroll=page.locator('[data-chat-scroll]'),button=page.locator('[data-chat-bottom]:not([inert])');
     const gap=async fraction=>{await scroll.evaluate((el,fraction)=>{const target=el.scrollHeight-el.clientHeight*(1+fraction);el.dispatchEvent(new WheelEvent('wheel',{deltaY:target-el.scrollTop,bubbles:true}));el.scrollTop=target;el.dispatchEvent(new Event('scroll'))},fraction);await page.waitForTimeout(100)};
     await gap(.15);assert.equal(await button.count(),0,'A small upward scroll does not show the return control');
     await gap(.8);await button.waitFor({state:'visible'});
     const measures=await page.evaluate(()=>{
      const read=window.getComputedStyle,control=document.querySelector('[data-chat-bottom]');
      let count=0;
      window.getComputedStyle=(el,...args)=>{if(el===control)count++;return read.call(window,el,...args)};
      try{window.repeatParent();return {count,retained:control===document.querySelector('[data-chat-bottom]')};}
      finally{window.getComputedStyle=read;}
     });
     assert.deepEqual(measures,{count:0,retained:true},'Unchanged parent renders neither remount nor measure the floating control');
     await gap(.35);assert.equal(await button.count(),1,'The return control stays stable while moving back');
     await gap(.1);assert.equal(await button.count(),0,'The return control hides near the bottom');
     await gap(.8);
     assert(await button.evaluate(el=>{const r=el.getBoundingClientRect(),box=el.closest('[data-chat-box]')?.getBoundingClientRect(),hit=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);return !!box&&r.bottom<=box.top&&!!hit&&(el===hit||el.contains(hit));}),'Readonly return control shares the composer anchor and remains clickable above its glass');
     await button.click();await page.waitForFunction(()=>{const el=document.querySelector('[data-chat-scroll]');return el.scrollHeight-el.clientHeight-el.scrollTop<=1});
    }
    if(['results','acp-results','media-revisit'].includes(mode))assert(await page.evaluate(()=>window.__toolsWire.recordIds.every(id=>id===2||id===3)),'Other collapsed tool details remain metadata-only');
    else assert.equal(await page.evaluate(()=>window.__toolsWire.record+window.__toolsWire.project),0,'Collapsed groups without public outputs read metadata only');
    if(mode==='growing'){await page.waitForFunction(()=>window.__toolsWire.pages>=3);assert.equal(await group.locator('[data-chat-activity-count]').textContent(),'9','Source growth preserves complete counts');assert.equal(await page.evaluate(()=>window.__toolsWire.record+window.__toolsWire.project),0,'Growing pure tool records remain metadata-only');}
    const firstName=['rich','results'].includes(mode)?'已读取 README.md · 完成':['acp','acp-results','media-revisit'].includes(mode)?'读取 README.md · 完成':'Tool 0 · 完成';if(mode==='offset'){await page.waitForTimeout(500);assert((await page.locator('[data-chat-scroll]').evaluate(el=>el.scrollTop))>1000,'The directory mounts inside an already scrolled chat');}const groupTop=await group.evaluate(el=>el.getBoundingClientRect().top);await group.click();await page.getByRole('button',{name:firstName,exact:true}).waitFor();
    if(['results','acp-results','media-revisit'].includes(mode))assert(await page.evaluate(()=>window.__toolsWire.recordIds.every(id=>id===2||id===3)),'Expanding a directory does not hydrate other bodies');
    else assert.equal(await page.evaluate(()=>window.__toolsWire.record+window.__toolsWire.project),0,'Expanding a directory does not hydrate bodies');if(mode==='offset'){await page.waitForTimeout(500);assert(Math.abs(await group.evaluate(el=>el.getBoundingClientRect().top)-groupTop)<2,'Mounting a nested directory preserves the reading position');}
    const first=page.getByRole('button',{name:firstName,exact:true});await first.click();
    if(mode==='failure'){await page.getByRole('button',{name:'重试',exact:true}).waitFor();await page.waitForTimeout(400);await page.getByRole('button',{name:'重试',exact:true}).click();}
    if(mode==='cancel'){await page.waitForFunction(()=>!!window.__toolsWire.releaseDetail);await first.click();await page.evaluate(()=>window.__toolsWire.releaseDetail());await page.waitForTimeout(200);assert.equal(await page.getByText('Result body 0',{exact:true}).count(),0,'Collapsed tool rejects late delivery');await first.click();}
    await page.getByText('Result body 0',{exact:true}).waitFor();
    assert(await page.evaluate(()=>window.__toolsWire.record>0&&window.__toolsWire.project>0));
    await page.waitForTimeout(500);assert.equal(await page.locator('[data-tool-id="call-0"]').getAttribute('data-tool-open'),'yes','Expanded details remain open after layout settles');assert(await page.getByText('Result body 0',{exact:true}).isVisible());
    assert.equal(errors.length,0,JSON.stringify(errors));assert.deepEqual(await page.evaluate(()=>window.__toolsWire.counts),[expected],'No partial count was ever painted');const reads=await page.evaluate(()=>window.__toolsWire.record);await first.click();await page.waitForFunction(()=>document.querySelector('[data-tool-id="call-0"]')?.getAttribute('data-tool-open')==='no');await page.waitForTimeout(400);await first.click();await page.waitForFunction(()=>document.querySelector('[data-tool-id="call-0"]')?.getAttribute('data-tool-open')==='yes');await page.getByText('Result body 0',{exact:true}).waitFor();assert.equal(await page.evaluate(()=>window.__toolsWire.record),reads,'A revisit reuses the separate details cache');
    if(mode==='large'){
     // A wheel grants reading ownership before its default scroll. Writing
     // scrollTop first would look like an unsolicited disclosure layout jump.
     const viewport=await page.locator('[data-chat-scroll]').boundingBox();
     assert(viewport);
     await page.mouse.move(viewport.x+viewport.width/2,viewport.y+viewport.height/2);
     const last=page.getByRole('button',{name:'Tool 259 · 完成',exact:true});
     for(let i=0;i<20;i++){
      const rect=await last.boundingBox({timeout:100}).catch(()=>null);
      if(rect&&rect.y>=viewport.y&&rect.y+rect.height<=viewport.y+viewport.height)break;
      await page.mouse.wheel(0,10000);
      await page.waitForTimeout(150);
     }
     await last.waitFor({timeout:5000});
     const rect=await last.boundingBox();
     assert(rect&&rect.y>=viewport.y&&rect.y+rect.height<=viewport.y+viewport.height,'The last tool is reachable in the viewport');
     assert.equal(await page.evaluate(()=>window.__toolsWire.activity.filter(kind=>kind==='tools').length),3,'Read all three directory pages exactly once');
    }
    if(['rich','results'].includes(mode)||['acp','acp-results','media-revisit'].includes(mode)){
     await clickTool(page,page.getByRole('button',{name:['rich','results'].includes(mode)?'已修改 /work/file.txt · 完成':'修改 /work/file.txt · 完成',exact:true}));
     await page.waitForFunction(()=>document.querySelector('[data-tool-id="call-1"]')?.textContent.includes('new'));
     await clickTool(page,page.getByRole('button',{name:['rich','results'].includes(mode)?'生成图片 · 完成':'查看图片 · 完成',exact:true}));await page.locator('[data-tool-id="call-2"] [data-chat-image]').waitFor();
     assert((await page.locator('[data-tool-id="call-2"] [data-chat-image]').getAttribute('src')).startsWith('data:image/png;base64,'));
     await clickTool(page,page.getByRole('button',{name:['rich','results'].includes(mode)?'Tool 3 · 完成':'播放视频 · 完成',exact:true}));await page.locator('[data-tool-id="call-3"] video').waitFor();
     assert.equal(await page.locator('[data-tool-id="call-3"] video').getAttribute('preload'),'none');
     const imageTool=page.locator('[data-tool-id="call-2"] [data-tool-toggle]');
     const reads=await page.evaluate(()=>window.__toolsWire.recordIds.filter(i=>i===2).length);
     await clickTool(page,imageTool);await page.waitForTimeout(450);
     assert.equal(await page.locator('[data-tool-id="call-2"] [data-chat-image]').count(),0,'Closing a tool releases its image surface');
     await clickTool(page,imageTool);await page.locator('[data-tool-id="call-2"] [data-chat-image]').waitFor();
     assert.equal(await page.evaluate(()=>window.__toolsWire.recordIds.filter(i=>i===2).length),reads,'An explicit image revisit uses the bounded detail cache');
     const published=['results','acp-results','media-revisit'].includes(mode)?1:0;
     assert.equal(await page.locator('[data-chat-result-media] [data-chat-image]').count(),published,'Each public result is published once outside tool details');
     assert.equal(await page.locator('[data-chat-image]').count(),published+1,'An explicitly opened tool may also show its own source image');
    }
    results.push({name,width,mode,lazy:true,stableCount:expected});await page.screenshot({path:join(out,name+'-'+width+'-'+mode+'.png')});
   }catch(error){console.error('Tool fixture failed',name,width,mode);writeFileSync(join(out,'failure.json'),JSON.stringify({error:String(error),name,width,mode,errors,body:await page.locator('body').textContent(),wire:await page.evaluate(()=>window.__toolsWire)},null,2));await page.screenshot({path:join(out,'failure.png')});throw error;}finally{await page.close()}
  }await browser.close();browser=null;
 }
 assert(results.length>0,'No scenarios matched the selected mode');const after=fingerprint();writeFileSync(join(out,'source-after.json'),JSON.stringify(after,null,2));assert.deepEqual(after,before,'Production source stayed fixed during UI verification');console.log(JSON.stringify(results));writeFileSync(join(out,'results.json'),JSON.stringify(results,null,2));
}finally{await browser?.close();await server?.close();rmSync(fixture,{recursive:true,force:true});}
