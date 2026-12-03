// Production ChatView; seven of nine calls remain outside the loaded window.
import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync,mkdirSync} from 'node:fs';
import {fileURLToPath} from 'node:url';import {join} from 'node:path';
import {createServer} from 'vite';import {chromium,webkit} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url)),out=process.env.HISTORY_TOOLS_EVIDENCE;
assert(out,'Provide a private evidence directory');mkdirSync(out,{recursive:true});
const fixture=mkdtempSync(join(gui,'.history-tools-check-')),port=24918;
writeFileSync(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
writeFileSync(join(fixture,'probe.tsx'),`import React from 'react';import{createRoot}from'react-dom/client';import{ChatView}from'/src/views/ChatView';import{TooltipProvider}from'/src/components/ui/tooltip';import '/src/styles/tokens.css';import '/src/styles/app.css';createRoot(document.getElementById('root')).render(<TooltipProvider><main style={{height:'100vh',display:'flex',flexDirection:'column'}}><ChatView id="observe/tools" binding="tools-fixture" still/></main></TooltipProvider>);`);
function transport(){
 const encoder=new TextEncoder(),wire=window.__toolsWire={pages:0,activity:[],record:0,project:0,held:null};let serial=0;
 const raw=i=>({kind:'update',notification:{sessionId:'sample',update:{sessionUpdate:'tool_call',toolCallId:'call-'+i,title:'Tool '+i,kind:'execute',status:'completed',rawInput:{command:'command '+i},content:[{type:'content',content:{type:'text',text:'Result body '+i}}]}}});
 const text=i=>JSON.stringify(raw(i))+'\n',pos=i=>({start:i*10000,end:i*10000+encoder.encode(text(i)).length,item:0});
 const group={position:pos(0),count:9,closed:true,latest:{id:'call-8',title:'Tool 8',kind:'execute',status:'completed'}};
 const tool=i=>({summary:{position:pos(i),selected:pos(i),id:'call-'+i,title:'Tool '+i,kind:'execute',status:'completed',detail:true,group,span:group},cursor:'tool:'+i});
 const entry=i=>({key:pos(i).start+':0',starts_message:false,tool_deferred:true,record:{...pos(i),cursor:'tool:'+i,missing_start:false,missing_end:false},frame:{kind:'note',update:{sessionId:'sample',update:{sessionUpdate:'tool_call',toolCallId:'call-'+i,title:'Tool '+i,kind:'execute',status:'completed'}}}});
 const invoke=async(cmd,args={})=>{
  if(cmd.startsWith('plugin:event|'))return 0;if(cmd==='devices'||cmd==='workspaces')return [];
  if(cmd==='history_begin')return 'lease-'+ ++serial;if(cmd==='history_cancel')return;
  if(cmd==='history_turns')return {state:'ready',snapshot:'snapshot',turns:[],older:null};
  if(cmd==='history_activity'){
   wire.activity.push(args.query.kind);const q=args.query;
   const tools=q.kind==='tools'?Array.from({length:9},(_,i)=>tool(i)):q.kind==='locate'?q.positions.map(p=>tool(Math.floor(p.start/10000))):[];
   const records=q.kind==='records'?[{...q.call,cursor:'tool:'+Math.floor(q.call.start/10000),missing_start:false,missing_end:false}]:[];
   return {read:{state:'ready',calls:tools.map(x=>x.summary),records:records.map(({cursor,missing_start,missing_end,...p})=>p),handled:[],more:false},tools,records,snapshot:'snapshot'};
  }
  if(cmd==='history_page'){
   wire.pages++;if(args.cursor!==null&&!args.newer)await new Promise(resolve=>{wire.held=resolve});
   return {entries:[entry(7),entry(8)],older:'before7',newer:'snapshot',has_more:false,references:[],encoded_bytes:1500,source_bytes:100000,reset:false};
  }
  if(cmd==='history_record'){
   wire.record++;const i=Number(args.cursor.split(':')[1]),bytes=encoder.encode(text(i)),from=args.from-pos(i).start;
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
let server,browser;const results=[];
try{
 server=await createServer({root:gui,configFile:join(gui,'vite.config.ts'),cacheDir:join(out,'vite-cache'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port,strictPort:true,hmr:false},clearScreen:false});await server.listen();
 for(const [name,type]of [['chromium',chromium],['webkit',webkit]]){
  if(process.env.HISTORY_TOOLS_ENGINE&&process.env.HISTORY_TOOLS_ENGINE!==name)continue;
  browser=await type.launch(name==='chromium'?{headless:true,channel:'chrome'}:{headless:true});
  for(const width of [1100,390]){const page=await browser.newPage({viewport:{width,height:844},locale:'zh-CN',colorScheme:'dark'}),errors=[];page.on('pageerror',e=>errors.push(e.message));await page.addInitScript(transport);
   try{
    await page.goto('http://127.0.0.1:'+port+'/'+fixture.split('/').at(-1)+'/index.html');
    const group=page.locator('[data-chat-older-tools]').first();await group.waitFor();
    await page.waitForFunction(()=>document.querySelector('[data-chat-older-tools]')?.textContent.includes('9'),null,{timeout:5000});
    assert.equal(await page.evaluate(()=>window.__toolsWire.record+window.__toolsWire.project),0,'Collapsed groups read metadata only');
    await group.click();await page.getByRole('button',{name:'Tool 0 · 完成',exact:true}).waitFor();
    assert.equal(await page.evaluate(()=>window.__toolsWire.record+window.__toolsWire.project),0,'Expanding a directory does not hydrate bodies');
    await page.getByRole('button',{name:'Tool 0 · 完成',exact:true}).click();await page.getByText('Result body 0',{exact:true}).waitFor();
    assert(await page.evaluate(()=>window.__toolsWire.record>0&&window.__toolsWire.project>0));
    await page.waitForTimeout(500);assert.equal(await page.locator('[data-tool-id="call-0"]').getAttribute('data-tool-open'),'yes','Expanded details remain open after layout settles');assert(await page.getByText('Result body 0',{exact:true}).isVisible());
    assert.equal(errors.length,0,JSON.stringify(errors));results.push({name,width,lazy:true,stableCount:9});await page.screenshot({path:join(out,name+'-'+width+'.png')});
   }catch(error){writeFileSync(join(out,'failure.json'),JSON.stringify({error:String(error),errors,body:await page.locator('body').textContent(),wire:await page.evaluate(()=>window.__toolsWire)},null,2));await page.screenshot({path:join(out,'failure.png')});throw error;}finally{await page.close()}
  }await browser.close();browser=null;
 }
 console.log(JSON.stringify(results));writeFileSync(join(out,'results.json'),JSON.stringify(results,null,2));
}finally{await browser?.close();await server?.close();rmSync(fixture,{recursive:true,force:true});}
