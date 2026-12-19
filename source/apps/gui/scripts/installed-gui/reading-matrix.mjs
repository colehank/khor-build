// Prepare disposable vendor data before launch; check the installed app after
// the native runner connects its page. Never writes Khor's internal records.
import assert from 'node:assert/strict';
import {mkdir,readFile,writeFile,appendFile,stat,realpath,readdir} from 'node:fs/promises';
import {execFile,spawn} from 'node:child_process';
import {createServer} from 'node:net';
import {once} from 'node:events';
import {randomUUID} from 'node:crypto';
import {isAbsolute,join,relative,dirname} from 'node:path';
import {promisify} from 'node:util';
import {setTimeout as delay} from 'node:timers/promises';
import {waitRailLayout} from './rail-layout.mjs';
import {inspectTakeoverRefusal} from './takeover-refusal.mjs';
const execute=promisify(execFile),AGENT='rc44-matrix-acp',OWNER='.rc44-reading-fixture-owner';
const shellQuote=value=>"'"+value.replaceAll("'","'\"'\"'")+"'";
const json=rows=>Buffer.from(rows.map(row=>JSON.stringify(row)+'\n').join(''));
const inside=(root,path)=>{assert(isAbsolute(path)&&!relative(root,path).startsWith('..')&&!isAbsolute(relative(root,path)),'fixture path escaped its isolated root');return path};
function rawZstd(bytes){
 const out=Buffer.alloc(9);out.set([0x28,0xb5,0x2f,0xfd,0xa0]);out.writeUInt32LE(bytes.length,5);const parts=[out];
 for(let at=0;at<bytes.length;at+=128*1024){const block=bytes.subarray(at,at+128*1024),head=Buffer.alloc(3);head.writeUIntLE(block.length*8+Number(at+block.length===bytes.length),0,3);parts.push(head,block);}
 return Buffer.concat(parts);
}
const encoded=(provider,rows)=>provider==='dsh'?rawZstd(json(rows)):json(rows);
async function ownedDirectory(root,path){
 inside(root,path);let ancestor=path;
 for(;;){try{inside(root,await realpath(ancestor));break;}catch(error){if(error.code!=='ENOENT')throw error;const parent=dirname(ancestor);assert.notEqual(parent,ancestor);ancestor=parent;}}
 await mkdir(path,{recursive:true});inside(root,await realpath(path));
}
function prefix(source,workspace){
 const {provider,id,title}=source;
 if(provider==='codex')return[{type:'session_meta',payload:{id,cwd:workspace,source:'cli',originator:'codex_cli_rs',cli_version:'0.177.4'}}];
 if(provider==='dsh')return[{type:'session',version:4,id,cwd:workspace,createdAt:1797200000000},{type:'session/title',data:{title,source:{kind:'provider'}}}];
 if(provider==='claude')return[{type:'user',sessionId:id,cwd:workspace,uuid:id+'-header',message:{role:'user',content:title}},{type:'ai-title',aiTitle:title}];
 return[];
}
// Keep a real tool directory on every synthetic turn. The larger output
// exercises deferred reads without inflating the visible answer.
function toolRecords(index){
 return Array.from({length:6},(_,ordinal)=>{
  const call_id='reading-'+index+'-'+ordinal;
  return [
   {type:'response_item',payload:{type:'function_call',name:'shell_command',call_id,arguments:JSON.stringify({command:'echo '+call_id})}},
   {type:'response_item',payload:{type:'function_call_output',call_id,output:ordinal===0?'x'.repeat(128*1024):call_id}}
  ];
 }).flat();
}
function turn(source,workspace,index,size,mark){
 const question=mark??('RC44 '+source.provider+' '+(source.shape??source.role)+' prompt '+index+' REVISION_A');
 const phrase=source.shape?'RC44 '+source.shape+' paragraph '+index+'. ':'RC44 '+source.provider+' '+source.role+' paragraph '+index+'. ';
 const answer=mark?'RC44 answer '+mark:phrase.repeat(Math.ceil(size/phrase.length)).slice(0,size);
 if(source.provider==='codex')return[{type:'event_msg',payload:{type:'user_message',message:question}},...(source.shape==='tools'?toolRecords(index):[]),{type:'event_msg',payload:{type:'agent_message',message:answer,phase:'final_answer'}}];
 if(source.provider==='claude')return[{type:'user',sessionId:source.id,cwd:workspace,uuid:source.id+'-u-'+index,message:{role:'user',content:question}},{type:'assistant',uuid:source.id+'-a-'+index,message:{id:source.id+'-'+index,role:'assistant',content:[{type:'text',text:answer}]}}];
 if(source.provider==='dsh')return[{type:'user/message',seq:index*2,data:{content:[{type:'text',text:question}],source:{kind:'user'}}},{type:'assistant/message',seq:index*2+1,data:{message:{content:[{type:'text',text:answer}]}}}];
 return[{sessionUpdate:'user_message_chunk',messageId:source.id+'-u-'+index,content:{type:'text',text:question}},{sessionUpdate:'agent_message_chunk',messageId:source.id+'-a-'+index,content:{type:'text',text:answer}}];
}
export {turn as installedReadingTurn};
async function freePort(){const server=createServer();server.listen(0,'127.0.0.1');await once(server,'listening');const port=server.address().port;await new Promise(resolve=>server.close(resolve));return port;}
async function oldObserve({legacyBridge,legacyCli,env,sources}){
 const port=await freePort(),child=spawn(legacyBridge,[],{env:{...env,KHOR_INSTALL_SOURCE:legacyCli,BRIDGE_PORT:String(port)},stdio:['ignore','pipe','inherit']});
 const exited=once(child,'exit'),api=async(action,home)=>{const response=await fetch('http://127.0.0.1:'+port+'/session_import',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({home,action}),signal:AbortSignal.timeout(60_000)});const value=await response.json();assert(response.ok,'legacy '+action.kind+' for '+action.agent+' failed: '+JSON.stringify(value));return value;};
 try{
  const ready=await Promise.race([once(child.stdout,'data',{signal:AbortSignal.timeout(30_000)}),exited]);assert.match(String(ready[0]),/bridge listening on 127\.0\.0\.1/);child.stdout.resume();
  const response=await fetch('http://127.0.0.1:'+port+'/devices',{method:'POST',headers:{'content-type':'application/json'},body:'{}'}),devices=await response.json(),home=devices.find(device=>device.me)?.id;assert(home);
  for(const agent of new Set(sources.map(source=>source.agent)))await api({kind:'refresh',agent},home);
  for(const source of sources.filter(source=>source.role==='legacy')){
   const answer=await api({kind:'observe',agent:source.agent,native_id:source.id},home);assert.equal(answer.kind,'observed');source.legacyId=answer.id;
  }
  return home;
 }finally{if(child.exitCode===null&&!child.signalCode)child.kill();await exited;}
}

export function installedReadingPlans({performance=false,missing=false,turns=256,turnBytes=72*1024}={}){
 const plans=missing?[
  {shape:'short',turns:16,turnBytes:384},
  // At least320x256KiB physical windows. 4KiB answers stay inline, so H2
  // measures stable complete source rows rather than deferred giant records.
  {shape:'missing',turns:20480,turnBytes:4096},
 ]:performance?[
  {shape:'short',turns:16,turnBytes:384},
  {shape:'long',turns:256,turnBytes:72*1024},
  {shape:'tools',turns:24,turnBytes:768},
 ]:null;
 return plans?plans.map(plan=>({...plan,provider:'codex',role:'legacy'})):
  ['codex','claude','dsh','acp'].flatMap(provider=>['legacy','preview','write'].map(role=>({provider,role,turns,turnBytes})));
}
export const installedMissingPlan=()=>({schema:1,scanBytes:256*1024,inlineRecordBytes:64*1024,eventLimit:128,
 repetitions:30,caseCount:4,targetWindows:120,initialAllowance:8,prefetchAllowance:120,cancelAllowance:30,
 windowAllowance:278,sourceBytesLowerBound:20480*4096,sourceWindowLowerBound:320});

/** Keep one machine name across legacy/current calls for this isolated store.
 * A second fixture host gets a distinct name and separate isolation root. */
export async function prepareInstalledReading({isolation,cli,legacyCli,legacyBridge,node=process.execPath,python,out,turns=256,turnBytes=72*1024,performance=false,missing=false}){
 assert.equal(!!legacyCli,!!legacyBridge,'legacy CLI and bridge must be provided together');
 for(const value of [isolation?.root,isolation?.home,isolation?.store,isolation?.workspace,cli,node,...(legacyCli?[legacyCli,legacyBridge]:[])])assert(isAbsolute(value),'pass absolute isolation and CLI paths');
 const requestedRoot=isolation.root,root=await realpath(requestedRoot);
 assert.equal((await readdir(root)).length,0,'prepare requires a new empty isolated root');
 for(const path of [isolation.home,isolation.store,isolation.workspace])inside(requestedRoot,path);
 isolation={root,...Object.fromEntries(['home','store','workspace'].map(key=>[key,join(root,relative(requestedRoot,isolation[key]))]))};
 await writeFile(join(root,OWNER),randomUUID(),{flag:'wx'});
 for(const path of [isolation.home,isolation.store,isolation.workspace])await ownedDirectory(root,path);
 const home=isolation.home,bin=join(root,'vendor-bin');await mkdir(bin,{recursive:true});
 const windows=process.platform==='win32',system=windows?{SystemRoot:process.env.SystemRoot,WINDIR:process.env.WINDIR,ComSpec:process.env.ComSpec,PATHEXT:'.COM;.EXE;.BAT;.CMD',APPDATA:join(home,'AppData','Roaming'),LOCALAPPDATA:join(home,'AppData','Local'),TEMP:root,TMP:root}:{SHELL:'/bin/sh'};
 const env={...system,HOME:home,USERPROFILE:home,XDG_CONFIG_HOME:join(home,'.config'),XDG_DATA_HOME:join(home,'.local/share'),XDG_CACHE_HOME:join(home,'.cache'),
  PATH:bin+(windows?';'+join(process.env.SystemRoot,'System32'):':/usr/bin:/bin'),KHOR_PATH:bin,KHOR_HOME:isolation.store,KHOR_VENDOR_HOME:home,
  CODEX_HOME:join(home,'.codex'),DSH_HOME:join(home,'.dsh'),CLAUDE_CONFIG_DIR:join(home,'.claude'),KHOR_NAME:'rc44-reading-isolated',KHOR_INSTALL_SOURCE:cli,KHOR_FIXTURE_CHAT:'1',
  TMPDIR:root,LANG:'en_US.UTF-8',HTTP_PROXY:'http://127.0.0.1:1',HTTPS_PROXY:'http://127.0.0.1:1',ALL_PROXY:'http://127.0.0.1:1',
  http_proxy:'http://127.0.0.1:1',https_proxy:'http://127.0.0.1:1',all_proxy:'http://127.0.0.1:1',NO_PROXY:'localhost,127.0.0.1',no_proxy:'localhost,127.0.0.1',
  KHOR_NO_MDNS:'1',KHOR_RELAY:'http://127.0.0.1:9',KHOR_RELAY_ONLY:'1',KHOR_RELAY_SUCCESSOR:'',
  KHOR_CLAUDE_USAGE_URL:'http://127.0.0.1:9/api/oauth/usage',KHOR_CODEX_USAGE_URL:'http://127.0.0.1:9/backend-api/wham/usage'};
 await writeFile(join(home,'.zprofile'),'export PATH='+shellQuote(env.PATH)+'\n');
 await writeFile(join(bin,windows?'security.cmd':'security'),windows?'@exit /b 44\r\n':"#!/bin/sh\nprintf 'asked\\n' >> "+shellQuote(join(home,'keychain-asked'))+'\nexit 44\n',{mode:0o700});
 const pythonExe=python??(await execute(windows?'python':'python3',['-c','import sys; print(sys.executable)'])).stdout.trim();
 assert(isAbsolute(pythonExe),'pass an absolute Python executable');
 const codexScript=join(bin,'codex.py');await writeFile(codexScript,await readFile(new URL('../fixtures/import-codex-server.py',import.meta.url),'utf8'));
 const codexProgram=join(bin,windows?'codex.cmd':'codex');await writeFile(codexProgram,windows?'@"'+pythonExe+'" "%~dp0codex.py" %*\r\n':'#!'+pythonExe+'\n'+await readFile(codexScript,'utf8'),{mode:0o700});env.KHOR_CODEX=codexProgram;
 // No npx/npm is installed in this restricted PATH: rc43 chooses its native
 // desktop reader instead of starting a package runner which could download.
 await mkdir(join(home,'.codex/thread-writer-locks'),{recursive:true});await writeFile(join(home,'.codex/thread-writer-locks/.coordination.lock'),'');
 const sources=[];
 const plans=installedReadingPlans({performance,missing,turns,turnBytes});
 for(const {provider,role,turns,turnBytes,shape} of plans){
  let id=randomUUID();if(provider==='codex')id=id.slice(0,14)+'7'+id.slice(15);if(provider==='dsh')id='session-'+id;
  const source={provider,role,id,agent:provider==='codex'?'codex-acp':provider==='claude'?'claude-acp':provider==='dsh'?'dsh':AGENT,title:'RC44 '+provider+' '+(shape??role),generation:1,turns,turnBytes,shape};
  source.file=provider==='codex'?join(home,'.codex/sessions/2026/12/15/rollout-2026-12-15T00-00-00-'+id+'.jsonl'):provider==='claude'?join(home,'.claude/projects/rc44',id+'.jsonl'):provider==='dsh'?join(home,'.dsh/sessions/rc44',id,'session.v4.jsonl.zstd'):join(root,'vendor-acp',id+'.jsonl');
  await mkdir(dirname(source.file),{recursive:true});let decodedBytes=0;await writeFile(source.file,encoded(provider,prefix(source,isolation.workspace)));
  if(missing&&shape==='missing'){
   let pending=[],bytes=0;
   for(let i=0;i<turns;i++){
    const records=turn(source,isolation.workspace,i,turnBytes),chunk=encoded(provider,records);decodedBytes+=chunk.length;pending.push(chunk);bytes+=chunk.length;
    if(bytes>=1024*1024){await appendFile(source.file,Buffer.concat(pending));pending=[];bytes=0;}
   }
   if(bytes)await appendFile(source.file,Buffer.concat(pending));
  }else for(let i=0;i<turns;i++){const records=turn(source,isolation.workspace,i,turnBytes);decodedBytes+=json(records).length;await appendFile(source.file,encoded(provider,records));}
  source.decodedBytes=decodedBytes;sources.push(source);
 }
 const index=join(root,'vendor-acp/index.json'),script=join(bin,'independent-reader.mjs');
 if(!performance&&!missing){
  await writeFile(index,JSON.stringify(sources.filter(source=>source.provider==='acp').map(source=>({...source,cwd:isolation.workspace}))));
  await writeFile(script,await readFile(new URL('./acp-reader.mjs',import.meta.url),'utf8'));
  const register=legacyCli??cli;await execute(register,['agents','add',AGENT,'--',node,script,index],{env:{...env,KHOR_INSTALL_SOURCE:register},timeout:30_000});
 }
 const homeId=legacyBridge&&legacyCli?await oldObserve({legacyBridge,legacyCli,env,sources}):null;
 const manifest={schema:1,isolation,homeId,sources,index,turns,turnBytes,longHistory:sources.every(source=>source.decodedBytes>16*1024*1024),legacyPrepared:!!legacyBridge&&!!legacyCli,transport:'installed-native',compression:'DSH standard zstd raw blocks'};
 if(missing)manifest.missingPlan=installedMissingPlan();
 await mkdir(out,{recursive:true});await writeFile(join(out,'reading-fixtures.json'),JSON.stringify(manifest,null,2));
 return{env,manifest};
}

async function command(page,name,args,timeout=60_000){
 return page.evaluate(async({name,args,timeout})=>{
  const bridge=window.__KHOR_WINDOW_TRANSPORT__;
  if(bridge){const reply=await fetch(bridge.url+'/'+name,{method:'POST',headers:{'content-type':'application/json','X-Khor-Window-Token':bridge.token},body:JSON.stringify(args),signal:AbortSignal.timeout(timeout)});const value=await reply.json();if(!reply.ok)throw Error(JSON.stringify(value));return value;}
  if(window.__TAURI_INTERNALS__?.invoke)return window.__TAURI_INTERNALS__.invoke(name,args);
  throw Error('installed native transport required');
 },{name,args,timeout});
}
const row=(page,id)=>page.locator('[data-import-row]').filter({has:page.locator('[data-import-select*='+JSON.stringify(id)+']')}).filter({visible:true});
async function showSessions(page){
 // Re-selecting the active landing collapses the sidebar on desktop.
 const sessions=page.locator('[data-landing="sessions"]:visible').first();
 await sessions.waitFor();
 if(await sessions.getAttribute('data-on')!=='true')await sessions.click();
 await page.locator('[data-pane-new]:visible').first().waitFor();
}
async function importUi(page){
 const list=page.locator('[data-import-sidebar]:visible');if(await list.count())return;
 await showSessions(page);
 await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item="import"]:visible').click();await list.waitFor();
 await page.locator('[data-import-refresh]:visible:enabled').waitFor();
}
export async function openRow(page,source,formal){
 if(formal){
  const back=page.locator('[data-import-header]:visible').getByRole('button',{name:/^返回$|^Back$/});if(await back.count())await back.click();
  await showSessions(page);
  await page.locator('[data-row='+JSON.stringify(formal)+']:visible [data-row-open]').first().click();
 }else{
  await importUi(page);const entry=row(page,source.id);await entry.waitFor();await entry.locator('[data-side-open]').click();
  await page.locator('[data-import-preview]:visible').waitFor();assert.equal(await page.locator('[data-import-preview] [data-composer-column]').count(),0);
 }
 await page.locator('[data-chat-column]:visible').first().waitFor();
}
async function midpoint(page){const bar=page.locator('[data-history-scrollbar]:visible').first();await bar.waitFor();const box=await bar.boundingBox();await page.mouse.click(box.x+box.width/2,box.y+box.height/2);await page.waitForFunction(()=>{const b=document.querySelector('[data-history-scrollbar]');return b&&!b.hasAttribute('data-dragging')&&Number(b.getAttribute('aria-valuenow'))>=35&&Number(b.getAttribute('aria-valuenow'))<=65});}
async function bottom(page){const back=page.locator('[data-scroll-to-bottom]:visible').first();if(await back.count())await back.click();else{const bar=page.locator('[data-history-scrollbar]:visible').first();if(await bar.count()){await bar.focus();await page.keyboard.press('End');}}await delay(1200);}
async function waitReset(page,mutate){
 await page.evaluate(()=>window.__khorPerformance.start());await mutate();
 await page.waitForFunction(()=>window.__khorPerformance.snapshot().samples.some(sample=>sample.stage==='history.reset'),undefined,{timeout:20_000});
 const trace=await page.evaluate(()=>window.__khorPerformance.stop());return{resets:trace.samples.filter(sample=>sample.stage==='history.reset').length};
}
async function bumpIndex(manifest,source){if(source.provider!=='acp')return;const index=JSON.parse(await readFile(manifest.index,'utf8'));index.find(row=>row.id===source.id).generation++;await writeFile(manifest.index,JSON.stringify(index));}
async function rewriteSmall(manifest,source,tailMarker){
 const parts=[encoded(source.provider,prefix(source,manifest.isolation.workspace))];for(let i=0;i<8;i++)parts.push(encoded(source.provider,turn(source,manifest.isolation.workspace,i,512,i===7?tailMarker:undefined)));
 await writeFile(source.file,Buffer.concat(parts));await bumpIndex(manifest,source);
}

/** Every cell reports independently. An unsafe write must reject Apply,
 * remain unimported, and complete the same read-only checks. */
export async function checkInstalledReadingMatrix(page,{isolation,manifest,out,build,cases=null}){
 const {checkInstalledTurnRail,readingAnchor}=await import('./performance.mjs');
 assert.equal(manifest.schema,1);assert(manifest.homeId,'full installed matrix requires rc43 preparation and a recorded isolated home identity');assert.equal(manifest.longHistory,true,'release matrix needs histories above twice the 8 MiB shared page budget');
 isolation={...isolation,root:await realpath(isolation.root)};
 assert.equal(isolation.root,await realpath(manifest.isolation.root));assert(await readFile(join(isolation.root,OWNER),'utf8'));
 for(const source of manifest.sources)inside(isolation.root,await realpath(source.file));
 await mkdir(out,{recursive:true});const devices=await command(page,'devices',{}),home=devices.find(device=>device.me)?.id;assert(home===manifest.homeId,'installed App is bound to a different home; refusing fixture writes');
 const results=[];
 const requested=cases?new Set(cases):null;
 if(requested)assert(cases.length>0&&requested.size===cases.length&&cases.every(name=>manifest.sources.some(source=>source.provider+'-'+source.role===name)),'empty, unknown or repeated focused case');
 for(const source of manifest.sources.filter(source=>!requested||requested.has(source.provider+'-'+source.role))){
  const result={provider:source.provider,surface:source.role,source:'isolated synthetic vendor history',status:'unmeasured'};
  try{
   if(source.role==='legacy'&&!source.legacyId){result.status='blocked';result.reason='rc43 bridge/CLI not supplied';results.push(result);continue;}
   result.phase='refresh';
   await command(page,'session_import',{home,action:{kind:'refresh',agent:source.agent}});
   result.phase='verdict';
   let formal=source.legacyId;
   if(source.role==='legacy'){const catalog=await command(page,'session_import',{home,action:{kind:'read'}}),entry=catalog.value.rows.find(row=>row.agent===source.agent&&row.native_id===source.id);assert.equal(entry?.legacy_readonly,true,'rc43 observation did not remain a legacy readonly record');assert.equal(entry.existing_id,formal);result.operation='legacy readonly record';}
   if(source.role==='write'){
    const catalog=await command(page,'session_import',{home,action:{kind:'read'}}),entry=catalog.value.rows.find(row=>row.agent===source.agent&&row.native_id===source.id);assert(entry);
    await importUi(page);await row(page,source.id).waitFor();
    if(entry.takeover===true){
     assert.equal(source.provider,'codex','only the isolated Codex double is safe to execute');
     await row(page,source.id).locator('[data-import-select]').click();await page.locator('[data-import-confirm]:enabled').click();
     await row(page,source.id).and(page.locator('[data-import-intent="open"]')).waitFor();
     const next=await command(page,'session_import',{home,action:{kind:'read'}});formal=next.value.rows.find(row=>row.native_id===source.id&&row.agent===source.agent).existing_id;assert(formal);
     result.operation='verified writable import';
    }else{
     assert(await row(page,source.id).locator('[data-import-select]').isDisabled());
     const before=(await command(page,'sessions',{by:'recent'})).map(row=>row.id).sort();
     result.refusal=await page.evaluate(inspectTakeoverRefusal,{home,agent:source.agent,native_id:source.id,token:randomUUID()});
     assert.equal(result.refusal.outcomeCode,1,'expected a coded business refusal, not a transport, status, parse or unknown error');
     const refusedCatalog=await command(page,'session_import',{home,action:{kind:'read'}}),refusedRow=refusedCatalog.value.rows.find(row=>row.agent===source.agent&&row.native_id===source.id);assert(refusedRow,'refused source disappeared from the catalog');assert.equal(refusedRow.existing_id??null,null,'refused takeover published a session');
     assert.deepEqual((await command(page,'sessions',{by:'recent'})).map(row=>row.id).sort(),before,'refused takeover changed saved sessions');
     result.operation='readonly preview and explicit takeover refusal';
    }
   }
   const journalOwned=source.role==='write'&&!!formal;
   let appended;
   const open=async()=>{
    result.phase='open';
    await openRow(page,source,formal);
    // A previous tab or a still-empty historical placeholder is not this
    // source's initial reading position. Confirm its actual last answer.
    await page.locator('[data-chat-scroll]:visible').getByText(
     'RC44 '+source.provider+' '+source.role+' paragraph '+(source.turns-1)+'.',{exact:false}
    ).first().waitFor();
    result.phase='stability';
   };
   const append=async()=>{result.phase='append';
    if(journalOwned){
     const marker='RC44_JOURNAL_'+randomUUID(),input=page.locator('[data-chat-input]:visible').first();await input.waitFor();await input.fill(marker);await input.press('Enter');
     await bottom(page);const region=page.locator('[data-chat-column]:visible');await region.getByText('RC44 journal answer '+marker,{exact:true}).waitFor({timeout:20_000});assert.equal(await region.getByText(marker,{exact:true}).count(),1);await delay(3000);assert.equal(await region.getByText(marker,{exact:true}).count(),1);
     return{passed:true,origin:'UI chat_say through native owner and Journal',visibleUserCopies:1,middleAnchor:'not applicable: explicit user send navigates to the new turn'};
    }
    await midpoint(page);
    const view=page.locator('[data-chat-scroll]:visible');
    const layout=await waitRailLayout(page,{out,name:source.provider+'-'+source.role,phaseCode:3});
    const anchor=layout.anchor;
    let failure;try{
    assert(anchor,'missing middle source row');
    const marker='RC44_APPEND_A_'+randomUUID();appended=marker;await appendFile(source.file,encoded(source.provider,turn(source,isolation.workspace,source.turns+1,256,marker)));
    await delay(5000);
    const after=await view.evaluate(readingAnchor,anchor.entry);
    const delta=after?after.top-anchor.top:null;
    assert(delta!==null&&Math.abs(delta)<=1,'append jumped or evicted the middle reading anchor');
    await layout.finish(); // Stop before the intentional jump to the new tail.
    await bottom(page);const text=page.locator('[data-chat-column]:visible').getByText(marker,{exact:true});await text.waitFor({timeout:20_000});assert.equal(await text.count(),1);await delay(3000);assert.equal(await text.count(),1);
    return{passed:true,middleAnchorDelta:delta,visibleCopies:1};
    }catch(error){failure=error;throw error;}finally{try{await layout.finish();}catch(error){if(!failure)throw error;}}
   };
   // Generic ACP publishes replacement generations as new immutable bindings.
   // An old cursor never receives page.reset. Require the actual new answer
   // without reopening the tab, invoking follow or manually refreshing.
   const replay=async(shorter)=>{
    const next=shorter?'RC44_TRUNCATED_'+randomUUID():appended.replace('_A_','_B_');
    const answer=marker=>'RC44 answer '+marker;
    const view=page.locator('[data-chat-column]:visible');
    const old=view.getByText(answer(appended),{exact:true}),fresh=view.getByText(answer(next),{exact:true});
    await bottom(page);await old.waitFor();assert.equal(await old.count(),1);assert.equal(await fresh.count(),0);
    const bytes=await readFile(source.file);
    if(shorter)await rewriteSmall(manifest,source,next);
    else{
     const at=bytes.lastIndexOf(Buffer.from(answer(appended)));assert(at>=0);
     assert.equal(Buffer.byteLength(next),Buffer.byteLength(appended));
     Buffer.from(answer(next)).copy(bytes,at);await writeFile(source.file,bytes);await bumpIndex(manifest,source);
    }
    const size=(await stat(source.file)).size;assert(shorter?size<bytes.length:size===bytes.length);
    await fresh.waitFor({timeout:20_000});await old.waitFor({state:'detached',timeout:5000});
    await delay(3000);assert.equal(await fresh.count(),1);assert.equal(await old.count(),0);
    appended=next;
    return{passed:true,sameEncodedLength:!shorter,shorter,visibleCopies:1,oldCopies:0};
   };
   const replace=async()=>{result.phase='replace';
    if(source.provider==='acp')return replay(false);
    if(journalOwned)return{status:'not-applicable',reason:'Khor owns the live Journal; rewriting the locked vendor source is not an authorized source change'};
    await bottom(page);const before=await stat(source.file),trace=await waitReset(page,async()=>{
     const bytes=await readFile(source.file),at=bytes.indexOf(Buffer.from('REVISION_A'));assert(at>=0);Buffer.from('REVISION_B').copy(bytes,at);await writeFile(source.file,bytes);await bumpIndex(manifest,source);
    });assert.equal((await stat(source.file)).size,before.size);assert(trace.resets>=1);return{passed:true,sameEncodedLength:true,...trace};
   };
   const truncate=async()=>{result.phase='truncate';if(source.provider==='acp')return replay(true);if(journalOwned)return{status:'not-applicable',reason:'Khor owns the live Journal; directly truncating internal records would fabricate a reset'};await bottom(page);const old=(await stat(source.file)).size,trace=await waitReset(page,()=>rewriteSmall(manifest,source));assert((await stat(source.file)).size<old);return{passed:true,shorter:true,...trace};};
   const switchAwayAndBack=async()=>{result.phase='switchAwayAndBack';
    const other=manifest.sources.find(item=>item.legacyId&&item.legacyId!==formal);assert(other,'prepare at least one alternate legacy tab');
    await openRow(page,other,other.legacyId);
    if(formal)await page.locator('[data-tab-open='+JSON.stringify(formal)+']:visible').click();else await openRow(page,source,formal);
    await page.locator('[data-chat-turn-index]:visible').waitFor();
   };
   await checkInstalledTurnRail(page,{out,build,name:source.provider+'-'+source.role,open,append,replace,truncate,switchAwayAndBack,journalOwned});
   result.status=journalOwned?'passed-with-exclusions':'passed';if(journalOwned)result.exclusions=['vendor replacement','vendor truncation'];
  }catch(error){result.status='failed';result.reason=String(error.message??error);
   result.failure={
    kind:error?.name??'unknown',
    at:String(error?.stack??'').split('\n').filter(line=>/^\s*at .*installed-gui[\\/]/.test(line)).slice(0,6),
    state:await page.evaluate(()=>{
     const count=selector=>[...document.querySelectorAll(selector)].filter(node=>node.getClientRects().length).length;
     return {ready:document.readyState==='complete',sample:!!window.__khorPerformance,
      sessions:count('[data-landing="sessions"][data-on=true]'),newButtons:count('[data-pane-new]'),saved:count('[data-row]'),
      imports:count('[data-import-row]'),preview:count('[data-import-preview]'),alerts:count('[role=alert]'),
      rows:count('[data-history-row]'),entries:count('[data-history-row][data-history-entry]'),keys:count('[data-history-key]'),chats:count('[data-chat-column]'),viewport:count('[data-chat-scroll]'),ticks:count('[data-turn-index-entry]'),active:count('[data-turn-index-entry][aria-current=location]')};
    }).catch(()=>null),
   };
   await page.screenshot({path:join(out,source.provider+'-'+source.role+'-failure.png')}).catch(()=>{});}
  results.push(result);await writeFile(join(out,'reading-matrix-results.json'),JSON.stringify({build,diagnosticOnly:!!cases,expectedCaseCount:cases?.length??12,results},null,2));
 }
 return{build,diagnosticOnly:!!cases,results,passed:results.every(result=>result.status==='passed'||result.status==='passed-with-exclusions')};
}
