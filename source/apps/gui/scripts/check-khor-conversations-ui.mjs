import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,mkdirSync,rmSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {join,basename} from 'node:path';
import {tmpdir} from 'node:os';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
import {confirmedAttachmentChecks} from './fixtures/confirmed-attachment-checks.mjs';
import {fileReferenceChecks} from './fixtures/file-reference-checks.mjs';

const gui=fileURLToPath(new URL('..',import.meta.url));
const fixture=mkdtempSync(join(gui,'.khor-conversations-check-'));
const out=join(process.env.RUNNER_TEMP||tmpdir(),'khor-conversations-ui-evidence');
mkdirSync(out,{recursive:true});
const A='wide/agent-'+'a'.repeat(64),B='wide/agent-'+'b'.repeat(64),home='c'.repeat(64);
writeFileSync(join(fixture,'index.html'),'<link rel="icon" href="data:,"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
writeFileSync(join(fixture,'probe.tsx'),`
import React from 'react';import{createRoot}from'react-dom/client';import{flushSync}from'react-dom';
import{NewSessionPage}from'/src/views/NewSessionPage';import{MachineChat}from'/src/views/MachineChat';
import{SessionFace}from'/src/components/SessionFace';
import{TooltipProvider}from'/src/components/ui/tooltip';import'/src/styles/tokens.css';import'/src/styles/app.css';import'/src/styles/glisse-theme.css';import'/src/styles/session-content.css';
// Match the production root's material policy as well as its components.
document.documentElement.dataset.glisseRefraction='off';
const root=createRoot(document.getElementById('root'));let serial=0;
const render=element=>flushSync(()=>root.render(<TooltipProvider><main style={{height:'100vh',display:'flex',flexDirection:'column'}}>{element}</main></TooltipProvider>));
window.showChat=id=>render(<MachineChat key={id} id={id} active sessions={[]}/>);
window.showNewWith=(machine='',dir='')=>render(<NewSessionPage key={'new-'+(++serial)} machine={machine} dir={dir} onCancel={()=>{}} onOpened={window.showChat}/>);
window.showNew=()=>window.showNewWith('fixture','/fixture');
window.showDiscoveryNew=sidebar=>render(<NewSessionPage key={'discovery-'+(++serial)} machine="fixture" dir="C:/fixture" sidebar={sidebar?{pane:null,narrow:true}:undefined} onCancel={()=>{}} onOpened={window.showChat}/>);
window.showKhorMarks=()=>render(<div data-khor-mark-samples>{[
  ['row','gui','khor','row'],['tab','gui','khor','tab'],['broadcast','broadcast',null,'row'],
  ['transfer','transfer','khor','row'],['borrow','borrow','khor','row'],['shell','shell','khor','row'],['unknown','gui',null,'row'],
  ['claude-row','gui','claude','row'],['claude-tab','gui','claude','tab'],['codex-row','gui','codex','row'],['cursor-row','gui','cursor','row'],
  ['dsh-row','gui','dsh','row'],['dsh-tab','gui','dsh','tab'],
].map(([name,kind,category,size])=><div key={name} data-khor-mark-sample={name} className="flex items-center gap-row"><SessionFace face={null} word={null} kind={kind} category={category} size={size}/><span>{name}</span></div>)}</div>);
window.showNew();`);
let server,browser;
const results=[];
try {
 server=await createServer({configFile:join(gui,'vite.config.ts'),root:gui,cacheDir:join(fixture,'.vite'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port:23837,strictPort:true,hmr:false},logLevel:'error'});await server.listen();
 const port=server.httpServer.address().port;
 for(const [name,engine] of [['chromium',chromium],...(process.env.QUALITY_ENGINES?.includes('webkit')?[['webkit',webkit]]:[])]) {
  browser=await engine.launch({headless:true,...(name==='chromium'&&process.env.KHOR_TEST_CHROME?{channel:'chrome'}:{})});
  const page=await browser.newPage({viewport:{width:1000,height:760}});page.setDefaultTimeout(12000);
  const errors=[],calls=[],histories=new Map([[A,[]],[B,[]]]),creates=new Map(),editors=new Map();let failedCreate=false,failNextCreate=false,holdNextCreate=false,releaseCreate;
  page.on('pageerror',error=>{errors.push(error.message);console.error(error.message);});
  const config={home,account:'fixture-account',model:'fixture-model',options:{}};
  const account={id:config.account,name:'Fixture account',home,home_name:'fixture',provider:'anthropic',default_model:config.model,configured:true,base_url:null,auth_type:'api_key'};
  const accounts=[account,{...account,id:'billing-only',name:'Organization billing',configured:false},{...account,id:'other-home',name:'Other machine account',home:'d'.repeat(64)}];
  let commands=[{name:'session',description:'Conversation statistics'},{name:'compact',description:'Compact context',input:{hint:'optional instructions'}}];
  let holdListing=false,releaseListing,delayedHome;
  let holdInventory=false,releaseInventory;
  const devices=[{id:home,name:'fixture',shown:'Fixture',me:true,sponsor:null,hosts:true,pinned:false,paused:false,vitals:null,seat:{left:0,top:0},roads:[]}];
  devices.push({...devices[0],id:'d'.repeat(64),name:'other-fixture',shown:'Other machine',me:false},{...devices[0],id:'e'.repeat(64),name:'phone',shown:'Phone',me:false,hosts:false});
  const record=(id,line,agent=false)=>({id,at_ms:Date.now(),text:null,from:'fixture',from_me:true,to:[],files:null,note:null,unknown:null,retracted:false,
   command:{id,line,owner:home,owner_name:'fixture',status:agent?'running':'done',started_at_ms:Date.now(),ended_at_ms:agent?null:Date.now(),stdout:agent?'':line+' result',stderr:'',data_json:null,session:null,error:null,
    agent:agent?{model:config.model,approval:null,updates:[],updates_truncated:false,updated_at_ms:Date.now()}:null}});
  await page.route(`http://127.0.0.1:${port}/**`,async route=>{
   if(route.request().method()==='OPTIONS'){await route.fulfill({status:204,headers:{'access-control-allow-origin':'*','access-control-allow-methods':'POST, OPTIONS','access-control-allow-headers':'content-type'}});return;}
   if(route.request().method()!=='POST'){await route.continue();return;}
   const cmd=new URL(route.request().url()).pathname.slice(1),args=route.request().postDataJSON()??{};calls.push({cmd,args});let result=null;
   if(cmd==='session_import'&&args.action.kind==='inventory'&&holdInventory){holdInventory=false;await new Promise(resolve=>{releaseInventory=resolve;});}
   if(cmd==='session_draft_edit'){
    for(const parent of args.parents)editors.delete(parent);
    if(args.revision.text)editors.set(args.revision.id,args.revision);
    result=[...editors.values()];
   }
   else if(cmd==='session_drafts')result=[...editors.values()];
   else if(cmd==='devices')result=devices;
   else if(cmd==='agents')result=[{name:'fixture-acp',registered:true},{name:'fixture',registered:true},{name:'absent-default',registered:false}];
   else if(cmd==='session_import'&&args.action.kind==='inventory')result={kind:'inventory',home:args.home,value:{runner:null,agents:[{id:'dsh',name:'DeepSeek Harness',program:'/fixture/bin/dsh',config:null,road:'builtin',said:null,capabilities:[],registry:null},...['claude','codex'].map(id=>({id,name:id,program:'/fixture/bin/'+id,config:null,road:'native-acp',said:null,capabilities:[],registry:null}))]}};
   else if(cmd==='open_session'){await route.fulfill({status:503,headers:{'access-control-allow-origin':'*'},body:'Private fixture: creation intercepted'});return;}
   else if(cmd==='launch_presets')result=[];
   else if(cmd==='ls'){
    if(delayedHome&&args.machine==='other-fixture'&&args.path==='')await delayedHome;
    if(holdListing){holdListing=false;await new Promise(resolve=>{releaseListing=resolve;});}
    result={path:'/fixture',entries:[],truncated:false};
   }
   else if(cmd==='machine_log')result={messages:histories.get(args.id)??[],broken:0};
   else if(cmd==='khor_agent') {
    const {action,payload}=args;result={config,accounts,run:null,data:{conversation:{home},commands}};
    if(action==='create') {
     if(!creates.has(payload.token))creates.set(payload.token,creates.size===0?A:B);
     if(!failedCreate||failNextCreate){failedCreate=true;failNextCreate=false;await route.fulfill({status:503,headers:{'access-control-allow-origin':'*'},body:'Lost create response fixture'});return;}
     if(holdNextCreate){holdNextCreate=false;await new Promise(resolve=>{releaseCreate=resolve;});}
     result.data={session:creates.get(payload.token)};
    } else if(action==='prompt'){
     const info=payload.text==='/session',id=info?'session-info':payload.session===A?'task-a':'task-b';
     const message=record(id,payload.text,true);
     if(info){message.command.status='done';message.command.ended_at_ms=Date.now();message.command.stdout='Messages: 1';}
     else message.command.agent.updates=[
      {sessionUpdate:'tool_call',toolCallId:'device-list',title:'mcp__khor__devices',kind:'read',status:'completed',rawInput:{}},
      {sessionUpdate:'tool_call',toolCallId:'session-list',title:'mcp__khor__sessions',kind:'read',status:'in_progress',rawInput:{}},
     ].map(update=>JSON.stringify(update));
     histories.get(payload.session).push(message);result.run=id;
    }
    else if(action==='stop'){const item=histories.get(payload.session).find(m=>m.id===payload.run);item.command.status='done';item.command.ended_at_ms=Date.now();}
    else if(action==='manage')result.data=['poll','acp_poll'].includes(payload.operation)?{status:'done',result:{configOptions:[],authMethods:[]}}:{job:'fixture-settings',status:'running'};
   }
   await route.fulfill({contentType:'application/json',headers:{'access-control-allow-origin':'*'},body:JSON.stringify(result)});
  });
  // The page and API share one server; bridge POSTs are intercepted above.
  await page.goto(`http://localhost:${port}/${basename(fixture)}/index.html?bridge=${port}`);
  if(process.env.REGISTERED_ACP_ONLY==='1'){
   for(const width of [1000,390])for(const agent of ['fixture-acp','fixture']){
    await page.setViewportSize({width,height:760});
    const registered=page.waitForResponse(response=>new URL(response.url()).pathname==='/agents');
    await page.evaluate(()=>{localStorage.removeItem('khor.new-session.v1');window.showNew();});
    await registered;await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    await page.locator('[data-new-session-launch]').getByRole('combobox').click();
    for(const id of ['fixture-acp','fixture'])assert.equal(await page.locator(`[data-choice-option="agent:${id}"]`).count(),1,'each configured ACP identity is available without an installer match');
    assert.equal(await page.locator('[data-choice-option="agent:absent-default"]').count(),0,'unconfigured defaults are not claimed as installed');
    await page.locator(`[data-choice-option="agent:${agent}"]`).click();
    await page.waitForFunction(()=>document.querySelector('[data-acp-setup-ready]'));
    assert(calls.some(call=>call.cmd==='khor_agent'&&call.args.action==='manage'&&call.args.payload.operation==='acp_initialize'&&call.args.payload.agent===agent),'initialize uses the configured opaque identity');
    const before=calls.length;await page.locator('[data-new-session-create]').click();
    await page.waitForFunction(()=>document.querySelector('[data-new-session-error]'));
    const sent=calls.slice(before).find(call=>call.cmd==='open_session');
    assert.equal(sent?.args.agent,agent,'creation preserves the selected registration, not its display alias');
    await page.screenshot({path:join(out,`${name}-${width}-${agent}-registered.png`)});
    results.push({engine:name,width,agent,registered:true,passed:true});
   }
   assert.deepEqual(errors,[]);await browser.close();browser=null;continue;
  }
  if(process.env.COMMAND_COMPLETION_ONLY==='1'){
   commands=[{name:'help',description:'Slash command fixture'},{name:'$build',description:'Advertised skill fixture'}];
   await page.evaluate(A=>window.showChat(A),A);const input=page.locator('[data-chat-composer]');
   await input.fill('/');await page.locator('[data-slash-item="help"]').waitFor();assert.equal(await page.locator('[data-slash-menu] [role=option]').count(),1);
   await input.fill('$bu');await page.locator('[data-slash-item="$build"]').waitFor();await input.press('Tab');assert.equal(await input.inputValue(),'$build ');
   await input.fill('先用 $bu 再检查');await input.evaluate(el=>el.setSelectionRange(5,5));await input.press('ArrowRight');await page.locator('[data-slash-item="$build"]').click();
   assert.equal(await input.inputValue(),'先用 $build 再检查');assert.equal(await input.evaluate(el=>el.selectionStart),10);
   assert(!calls.some(c=>c.cmd==='khor_agent'&&c.args.action==='prompt'),'completion must not send');
   await input.fill('$bu');await page.locator('[data-slash-menu]').waitFor();await input.press('Escape');assert.equal(await input.inputValue(),'$bu');await page.locator('[data-slash-menu]').waitFor({state:'detached'});
   await input.fill('@browser');assert.equal(await input.inputValue(),'@browser');
   await input.fill('$bu');await page.locator('[data-slash-menu]').waitFor();
   await input.fill('$build 检查构建');await input.press('Enter');await page.locator('[data-khor-agent-turn=task-a]').waitFor();
   assert(calls.some(c=>c.cmd==='khor_agent'&&c.args.action==='prompt'&&c.args.payload.text==='$build 检查构建'),'skill invocation is sent unchanged');
   holdListing=true;const oldListing=page.waitForRequest(request=>request.method()==='POST'&&new URL(request.url()).pathname==='/ls');
   await input.fill('@src/');const abandonedListing=await oldListing;
   config.home='d'.repeat(64);await page.evaluate(B=>window.showChat(B),B);await input.waitFor();await input.fill('@src/');
   await page.locator('[data-file-reference-menu] [role=status]').filter({hasText:'没有匹配'}).waitFor();
   const lateResponse=page.waitForResponse(response=>response.request()===abandonedListing);releaseListing();await lateResponse;
   await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
   assert(!calls.some(c=>c.cmd==='ls'&&c.args.machine===home&&c.args.path==='/fixture/src'),'an abandoned home lookup must not start another request or enter the new machine cache');
   await input.fill('');
   assert.equal(await page.locator('[data-composer-attachment-count]').count(),0,'a different session starts without the previous draft files');
   await fileReferenceChecks(page,input,{machine:config.home,root:'',screenshot:join(out,`${name}-remote-file-references.png`)});
   const transferProof=await confirmedAttachmentChecks(page,input,{machine:config.home,screenshot:join(out,`${name}-confirmed-transfer.png`),send:false});
   await page.screenshot({path:join(out,`${name}-command-completion.png`)});assert.deepEqual(errors,[]);
   results.push({engine:name,commandCompletion:true,transferProof,passed:true});await browser.close();browser=null;continue;
  }
  // Hold the machine's home lookup until the directory field has focus.
  // A first keystroke must not append to a default that arrived mid-edit.
  for(const type of [true,false]){
   let release;
   delayedHome=new Promise(resolve=>{release=resolve;});
   const pending=page.waitForRequest(request=>request.method()==='POST'&&new URL(request.url()).pathname==='/ls'&&
    request.postDataJSON().machine==='other-fixture'&&request.postDataJSON().path==='');
   await page.evaluate(()=>{localStorage.removeItem('khor.new-session.v1');window.showNewWith('other-fixture');});
   const field=page.locator('[data-new-session-dir]');
   await page.locator('[data-new-session-machines][data-machine="other-fixture"]').waitFor();
   const request=await pending;
   await field.focus();assert.equal(await field.inputValue(),'');
   const response=page.waitForResponse(res=>res.request()===request);
   release();await (await response).finished();delayedHome=undefined;
   await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
   if(type)await page.keyboard.insertText('C:\\projects\\b');
   assert.equal(await field.inputValue(),type?'C:\\projects\\b':'','late home must not change a focused path');
   await field.blur();
   if(!type)await page.waitForFunction(()=>document.querySelector('[data-new-session-dir]')?.value==='/fixture/');
   else assert.equal(await field.inputValue(),'C:\\projects\\b');
  }
  console.log('Delayed home during path entry passed',name);
  // A late inventory response must not replace the form under someone
  // already choosing a launch. No timers: release the actual pending
  // request only after CMD is visible, or another field owns the focus.
  devices[0].vitals={vitals:{system:'windows'}};
  for(const sidebar of [true,false])for(const interaction of sidebar?['launch','directory','name','type','idle']:['launch','directory','name','idle']){
   holdInventory=true;
   const pending=page.waitForRequest(request=>request.method()==='POST'&&new URL(request.url()).pathname==='/session_import'&&request.postDataJSON().action.kind==='inventory');
   await page.evaluate(sidebar=>{localStorage.removeItem('khor.new-session.v1');window.showDiscoveryNew(sidebar);},sidebar);
   const request=await pending;
   const launch=page.locator('[data-new-session-launch]').getByRole('combobox'),cmd=page.locator('[data-choice-option="shell:cmd"]');
   await launch.waitFor();assert.equal(await page.locator('[data-new-session-launch]').getAttribute('data-kind'),'shell');
   if(interaction==='launch'){await launch.click();await cmd.waitFor();}
   else if(interaction==='directory')await page.locator('[data-new-session-dir]').fill('C:/chosen');
   else if(interaction==='name')await page.locator('[data-new-session-name]').fill('My terminal');
   else if(interaction==='type')await page.locator('[data-new-session-header] [role="radio"]').filter({has:page.locator('[data-segment="terminal"]')}).click();
   const answered=page.waitForResponse(response=>response.request()===request);
   releaseInventory();await answered;
   // The newly discovered agent proves the inventory render committed.
   await page.waitForFunction(()=>Number(document.querySelector('[data-new-session-launch]')?.getAttribute('data-installed-agents'))>0);
   if(interaction!=='idle'){
    assert.equal(await page.locator('[data-new-session-launch]').getAttribute('data-kind'),'shell',`late discovery must preserve the ${interaction} interaction`);
    if(interaction!=='launch')await launch.click();
    await cmd.click();assert.equal(await launch.inputValue(),'CMD');
    if(interaction==='directory')assert.equal(await page.locator('[data-new-session-dir]').inputValue(),'C:/chosen');
    if(interaction==='name')assert.equal(await page.locator('[data-new-session-name]').inputValue(),'My terminal');
   }else await page.locator('[data-new-session-launch][data-selected="agent:dsh"]').waitFor();
   console.log(`Late inventory ${name}/${sidebar?'sidebar':'page'}/${interaction} passed`);
  }
  devices[0].vitals=null;
  await page.evaluate(()=>{localStorage.removeItem('khor.new-session.v1');window.showNew();});
  if(process.env.NEW_SESSION_DISCOVERY_ONLY==='1'){
   assert.deepEqual(errors,[]);results.push({engine:name,lateInventoryInteractions:['launch','directory','name'],presentations:['sidebar','page'],sidebarTypePress:true,idleDefault:true,passed:true});
   await browser.close();browser=null;continue;
  }
  const choose=async id=>{await page.locator('[data-new-session-launch] :is(input,textarea)').click();await page.locator(`[data-choice-option="${id}"]`).click();};
  await choose('agent:dsh');
  const dshMark=page.locator('[data-new-session-launch][data-selected="agent:dsh"] [data-brand-mark="dsh"]');
  await dshMark.waitFor();const dshArtwork=await dshMark.innerHTML();
  assert.equal(await page.locator('[data-new-session-launch] :is(input,textarea)').inputValue(),'DeepSeek Harness');
  await choose('agent:fixture-acp');await page.locator('[data-acp-setup] summary').click();await page.getByLabel('MCP servers',{exact:true}).fill('{');
  assert(await page.locator('[data-new-session-create]').isDisabled());
  await choose('khor');await page.locator('[data-new-khor-model] input').waitFor();
  const selectedKhorMark=page.locator('[data-new-session-launch][data-selected="khor"] [data-brand-mark="khor"]');
  await selectedKhorMark.waitFor();
  const khorArtwork=await selectedKhorMark.innerHTML();
  await page.locator('[data-new-khor-account] input').click();
  assert.equal(await page.locator('[data-choice-option="billing-only"]').count(),0);
  assert.equal(await page.locator('[data-choice-option="other-home"]').count(),0);
  await page.keyboard.press('Escape');
  await page.locator('[data-new-khor-model] input').fill('explicit-model');await page.keyboard.press('Escape');
  await page.locator('[data-new-session-create]').click();
  await page.locator('[data-new-session-error]').waitFor();
  await page.locator('[data-new-session-create]').click();await page.locator('[data-chat-composer]').waitFor();
  const first=calls.filter(c=>c.cmd==='khor_agent'&&c.args.action==='create');
  assert.equal(first.length,2);assert.equal(first[0].args.payload.token,first[1].args.payload.token);assert.equal(first[0].args.payload.title,'');
  assert.deepEqual(first[0].args.payload.selection,{account:account.id,model:'explicit-model'});
  assert.equal(first[0].args.machine,home);assert.equal(account.default_model,'fixture-model');
  await page.locator('[data-chat-composer]').fill('Task A');await page.locator('[data-chat-composer]').press('Enter');
  const taskA=page.locator('[data-khor-agent-turn=task-a]');
  await taskA.waitFor();
  const tools=taskA.locator('[data-chat-older-tools]');
  await tools.locator('[data-chat-activity-preview="session-list"]').waitFor();
  assert.equal(await taskA.locator('[data-chat-tool]').count(),0);
  await tools.click();
  assert.deepEqual(await taskA.locator('[data-chat-tool]').evaluateAll(rows=>rows.map(row=>row.dataset.toolId)),['device-list','session-list']);
  const stop=page.locator('[data-chat-stop]');
  assert.equal(await taskA.getAttribute('aria-busy'),'true');
  assert.equal(await page.locator('[data-chat-turn-progress], [data-chat-busy-for]').count(),0,'a running Khor turn has no separate busy row');
  await stop.click();
  await stop.waitFor({state:'detached'});
  assert.equal(calls.find(c=>c.cmd==='khor_agent'&&c.args.action==='stop').args.payload.session,A);
  await page.evaluate(()=>window.showNew());await choose('khor');await page.locator('[data-new-session-name]').fill('Manual B');
  await page.locator('[data-new-session-create]').click();await page.locator('[data-chat-composer]').waitFor();
  assert.notEqual(calls.filter(c=>c.cmd==='khor_agent'&&c.args.action==='create').at(-1).args.payload.token,first[0].args.payload.token);
  assert.equal(await page.locator('[data-khor-agent-turn=task-a]').count(),0);
  await page.locator('[data-chat-composer]').fill('Task B');await page.locator('[data-chat-composer]').press('Enter');await page.locator('[data-khor-agent-turn=task-b]').waitFor();
  await page.evaluate(A=>window.showChat(A),A);await page.locator('[data-khor-agent-turn=task-a]').waitFor();
  assert.equal(await page.locator('[data-khor-agent-turn=task-b]').count(),0);
  await page.locator('[data-chat-composer]').fill('/se');await page.locator('[data-slash-item=session]').waitFor();
  await page.locator('[data-chat-composer]').press('Tab');await page.locator('[data-slash-menu]').waitFor({state:'detached'});await page.locator('[data-chat-composer]').press('Enter');await page.locator('[data-khor-agent-turn=session-info]').waitFor();
  assert.equal(calls.find(c=>c.cmd==='khor_agent'&&c.args.action==='prompt'&&c.args.payload.text==='/session').args.payload.session,A);
  assert(!calls.some(c=>c.cmd.startsWith('console_')),'GUI commands never enter Khor CLI completion or execution');
  assert(!calls.some(c=>c.cmd==='post'));
  await page.evaluate(B=>window.showChat(B),B);await page.locator('[data-khor-agent-turn=task-b]').waitFor();
  assert.equal(await page.locator('[data-console-result]').count(),0);
  commands=[{name:'help',description:'Supported commands'}];await page.evaluate(A=>window.showChat(A),A);
  await page.locator('[data-chat-composer]').fill('/');await page.locator('[data-slash-item=help]').waitFor();
  assert.equal(await page.locator('[data-slash-item=session]').count(),0,'new agent capabilities replace the old command set');
  commands=[];await page.evaluate(A=>window.showChat(A),A);
  await page.locator('[data-slash-menu]').waitFor({state:'detached'});
  assert.equal(await page.locator('[data-slash-menu]').count(),0,'a cleared command set leaves no stale menu');
  await page.evaluate(()=>window.showNew());await choose('khor');failNextCreate=true;
  await page.locator('[data-new-session-create]').click();await page.locator('[data-new-session-error]').waitFor();
  const abandoned=calls.filter(c=>c.cmd==='khor_agent'&&c.args.action==='create').at(-1).args.payload.token;
  await page.evaluate(()=>window.showNew());await choose('khor');
  await page.locator('[data-new-session-create]').click();await page.locator('[data-chat-composer]').waitFor();
  const replacement=calls.filter(c=>c.cmd==='khor_agent'&&c.args.action==='create').at(-1).args.payload.token;
  assert.notEqual(replacement,abandoned,'a fresh creation form must not reuse an abandoned request token');
  await page.evaluate(()=>window.showNew());await choose('khor');holdNextCreate=true;
  const requested=page.waitForRequest(request=>request.method()==='POST'&&new URL(request.url()).pathname==='/khor_agent'&&request.postDataJSON().action==='create');
  await page.locator('[data-new-session-create]').click();const oldRequest=await requested;
  await page.evaluate(()=>window.showNew());await choose('khor');
  assert.equal(typeof releaseCreate,'function');
  const answered=page.waitForResponse(response=>response.request()===oldRequest);
  releaseCreate();await answered;await page.evaluate(()=>new Promise(requestAnimationFrame));
  assert.equal(await page.locator('[data-new-session-page]').count(),1,'a response from an abandoned form must not navigate away from the new form');
  assert.equal(await page.locator('[data-chat-composer]').count(),0);
  const pickMachine=async name=>{await page.locator('[data-new-session-machines] input').click();await page.locator(`[data-choice-option="${name}"]`).click();};
  await page.locator('[data-new-session-dir]').fill('/changed/a');await page.keyboard.press('Escape');await choose('agent:claude');
  await page.locator('[data-new-session-name]').fill('Do not remember this title');
  await pickMachine('other-fixture');await page.locator('[data-new-session-dir]').fill('C:\\projects\\b');await page.keyboard.press('Escape');await choose('term:codex');
  await page.evaluate(()=>window.showNewWith());await page.locator('[data-new-session-launch][data-selected="term:codex"]').waitFor();
  assert.equal(await page.locator('[data-new-session-machines]').getAttribute('data-machine'),'other-fixture');
  assert.equal(await page.locator('[data-new-session-dir]').inputValue(),'C:\\projects\\b');
  assert.equal(await page.locator('[data-new-session-name]').inputValue(),'');
  await page.locator('[data-new-session-launch] :is(input,textarea)').click();
  assert.equal(await page.locator('[data-choice-option]').first().getAttribute('data-choice-option'),'term:codex');await page.keyboard.press('Escape');
  await pickMachine('phone');assert(await page.locator('[data-new-session-create]').isDisabled());
  assert.notEqual(await page.locator('[data-new-session-launch]').getAttribute('data-kind'),'tell');
  await page.locator('[data-new-session-unavailable]').waitFor();
  await pickMachine('fixture');assert.equal(await page.locator('[data-new-session-dir]').inputValue(),'/changed/a');
  await page.locator('[data-new-session-launch][data-selected="agent:claude"]').waitFor();
  devices[0].name='fixture-renamed';await page.evaluate(()=>window.showNewWith());
  await page.locator('[data-new-session-machines][data-machine="fixture-renamed"]').waitFor();
  assert.equal(await page.locator('[data-new-session-dir]').inputValue(),'/changed/a');
  await page.evaluate(()=>window.showNewWith('other-fixture','/explicit-workspace'));
  await page.locator('[data-new-session-launch][data-selected="term:codex"]').waitFor();
  assert.equal(await page.locator('[data-new-session-dir]').inputValue(),'/explicit-workspace');
  await page.evaluate(id=>window.showChat(id),A);await page.locator('[data-chat-composer]').waitFor();
  await page.locator('[data-chat-composer]').fill('会话 A 的未发送草稿 / draft A');
  await page.evaluate(id=>window.showChat(id),B);await page.locator('[data-chat-composer]').waitFor();
  await page.locator('[data-chat-composer]').fill('会话 B 的未发送草稿 / draft B');
  await page.reload();await page.waitForFunction(()=>typeof window.showChat==='function');
  await page.evaluate(id=>window.showChat(id),A);await page.locator('[data-chat-composer]').waitFor();
  assert.equal(await page.locator('[data-chat-composer]').inputValue(),'会话 A 的未发送草稿 / draft A','an app restart must restore its independent unsent session draft');
  await page.evaluate(id=>window.showChat(id),B);await page.locator('[data-chat-composer]').waitFor();
  assert.equal(await page.locator('[data-chat-composer]').inputValue(),'会话 B 的未发送草稿 / draft B');
  await page.evaluate(()=>window.showKhorMarks());
  for(const viewport of [{width:1000,height:760},{width:390,height:720}]) {
   await page.setViewportSize(viewport);
   for(const theme of ['light','dark']) {
    await page.evaluate(theme=>{document.documentElement.dataset.theme=theme;},theme);
    for(const sample of ['row','tab','broadcast']) {
     const glyph=page.locator(`[data-khor-mark-sample="${sample}"] [data-brand-mark="khor"]`);
     assert.equal(await glyph.count(),1,`${sample} must identify khor instead of the generic agent`);
     assert.equal(await glyph.innerHTML(),khorArtwork,`${sample} must share the new-session artwork`);
     const coverage=await glyph.evaluate(svg=>svg.getBoundingClientRect().width*.92/svg.closest('[data-side-face]').getBoundingClientRect().width);
     assert.ok(Math.abs(coverage-.65)<.002,`${sample} must keep the accepted 65% painted coverage`);
    }
    for(const sample of ['dsh-row','dsh-tab']) {
     const glyph=page.locator(`[data-khor-mark-sample="${sample}"] [data-brand-mark="dsh"]`);
     assert.equal(await glyph.count(),1,`${sample} must identify DeepSeek Harness`);
     assert.equal(await glyph.innerHTML(),dshArtwork,`${sample} must share the new-session artwork`);
     const color=await glyph.evaluate(svg=>getComputedStyle(svg).fill);
     assert(!['none','transparent','rgba(0, 0, 0, 0)'].includes(color),`${sample} must use the face's visible ink`);
    }
    for(const sample of ['transfer','borrow','shell','unknown','claude-row','claude-tab','codex-row','cursor-row']) {
     const face=page.locator(`[data-khor-mark-sample="${sample}"]`);
     assert.equal(await face.locator('[data-brand-mark="khor"]').count(),0,`${sample} must retain its own type mark`);
     const expected=await face.evaluate((_,tab)=>parseFloat(getComputedStyle(document.documentElement).getPropertyValue(tab?'--kind-mark-tab':'--kind-mark')),sample.endsWith('-tab'));
     const width=await face.locator('[data-mark-at="face"] > svg').evaluate(svg=>svg.getBoundingClientRect().width);
     assert.ok(Math.abs(width-expected)<.01,`${sample} must retain its existing avatar mark size`);
    }
    await page.screenshot({path:join(out,`${name}-khor-marks-${viewport.width}-${theme}.png`)});
   }
  }
  assert.deepEqual(errors,[]);results.push({engine:name,passed:true});await browser.close();browser=null;
 }
 console.log(process.env.REGISTERED_ACP_ONLY==='1'?'Registered ACP routes: opaque identities outside installer inventory, collision-safe labels, initialize and creation IDs passed':process.env.NEW_SESSION_DISCOVERY_ONLY==='1'?'Late inventory: form interaction, selected type press and untouched defaults passed':process.env.COMMAND_COMPLETION_ONLY==='1'?'Khor completion: commands/skills, explicit file references, remote target and stale-home fencing, caret, dismissal and ordinary prompt routing passed':'Khor conversations UI: creation lifecycle, independent tasks, account/model ownership, machine preferences and agent-owned command routing passed');
} catch(error){if(browser){try{await browser.contexts()[0]?.pages()[0]?.screenshot({path:join(out,'failure.png')});}catch{}}throw error;}
finally{writeFileSync(join(out,'report.json'),JSON.stringify(results,null,2));await browser?.close();await server?.close();rmSync(fixture,{recursive:true,force:true});}
