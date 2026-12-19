// H3: the installed viewer's real Tauri IPC versus its paired source's HTTP
// face. Synthetic readonly ACP only. No transport replacement or model.
import assert from 'node:assert/strict';
import {mkdir,writeFile,appendFile,access,readFile} from 'node:fs/promises';
import {join,isAbsolute} from 'node:path';
import {fileURLToPath} from 'node:url';
import {randomUUID,createHash} from 'node:crypto';
import {execFile,spawn} from 'node:child_process';
import {createServer} from 'node:net';
import {promisify} from 'node:util';
import {setTimeout as delay} from 'node:timers/promises';

const execute=promisify(execFile),AGENT='rc44-installed-tool-wire';
const hash=value=>[...createHash('sha256').update(JSON.stringify(value)).digest()];
const canonical=value=>Array.isArray(value)?value.map(canonical):value&&typeof value==='object'?Object.fromEntries(Object.keys(value).sort().map(key=>[key,canonical(value[key])])):value;
const id=index=>'rc44-call-'+String(index).padStart(3,'0');
class ToolFailure extends Error{constructor(stageCode,kindCode=1,httpStatus=0){super('Installed tool wire check failed');Object.assign(this,{stageCode,kindCode,httpStatus});}}
const need=(value,code)=>{if(!value)throw new ToolFailure(code)};
const commands=new Set(['devices','invite','pair','sync_now','session_import','session_content','history_begin','history_cancel','history_page','history_activity']);
// Never export diagnostics that can contain a ticket, path, or peer name.
function failureKind(error){
 const text=String(error);
 const kinds=[/timed? ?out|超时/i,/unreachable|no route|找不到|无法连接/i,/denied|permission|拒绝/i,/invalid|无效/i,/not found|unknown command|未找到/i,/busy|繁忙/i,/ticket|invite|凭据|邀请/i,/closed|connection lost|关闭/i,/already|已加入/i,/disconnected|connect|dial|连接/i];
 const i=kinds.findIndex(re=>re.test(text));
 return i<0?2:30+i;
}
const ownedFixtures=new WeakSet(),ownedSources=new WeakMap();
const hosted=()=>process.platform==='win32'&&process.env.GITHUB_ACTIONS==='true'&&process.env.RUNNER_ENVIRONMENT==='github-hosted';
export function assertNumericToolReport(value){
 const keys=new Set('schema passed stageCode fixtureHashBytes buildSourceBytes msiHashBytes checks phaseCode transportCode tools forwardPages backwardPages latestOrdinal summaryHashBytes failure kindCode code httpStatus'.split(' '));
 const valid=(item,depth=0)=>depth<=8&&(Array.isArray(item)?item.length<=512&&item.every(row=>valid(row,depth+1)):
  item&&typeof item==='object'?Object.entries(item).every(([key,row])=>keys.has(key)&&valid(row,depth+1)):
  typeof item==='boolean'||typeof item==='number'&&Number.isFinite(item));
 need(valid(value),21);
}
async function freePort(){const server=createServer();await new Promise((resolve,reject)=>server.once('error',reject).listen(0,'127.0.0.1',resolve));const port=server.address().port;await new Promise(resolve=>server.close(resolve));return port;}

export function installedToolFixtureRows(count=260,append=false){
 need(count>=260&&count<=512,1);
 if(append)return[
  {sessionUpdate:'tool_call_update',toolCallId:id(0),status:'failed'},
  {sessionUpdate:'tool_call_update',toolCallId:id(count-2),status:'completed'},
  {sessionUpdate:'tool_call',toolCallId:id(count),title:'RC44 tool '+count,kind:'read',status:'in_progress'},
  {sessionUpdate:'tool_call_update',toolCallId:id(count),status:'completed'},
 ];
 const rows=[{sessionUpdate:'user_message_chunk',content:{type:'text',text:'RC44 isolated tool directory'}}];
 for(let index=0;index<count;index++)rows.push({sessionUpdate:'tool_call',toolCallId:id(index),title:'RC44 tool '+index,kind:'execute',status:'in_progress',rawInput:{synthetic:index}});
 for(let index=count-1;index>=0;index--)rows.push({sessionUpdate:'tool_call_update',toolCallId:id(index),status:index===count-1?'failed':index===count-2?'in_progress':'completed'});
 return rows;
}

/** root must not exist. Returned paths/env/IDs are private runner state. */
export async function prepareInstalledToolFixture({root,cli,build,node=process.execPath}){
 let ownedEnv;
 try{
  need(hosted(),1);
  need(isAbsolute(root)&&isAbsolute(cli)&&isAbsolute(node)&&/^[a-f0-9]{40}$/.test(build?.sha??''),1);
  await mkdir(root); // Refuse reuse, even of another synthetic run.
  const home=join(root,'home'),work=join(root,'work'),bin=join(root,'bin'),tmp=join(root,'tmp');
  for(const path of [home,work,bin,tmp])await mkdir(path);
  const env={...Object.fromEntries(Object.entries(process.env).filter(([key])=>/^(SystemRoot|WinDir|ComSpec|ProgramFiles(?:\(x86\))?|ProgramData|PATHEXT|OS|PROCESSOR_ARCHITECTURE)$/i.test(key))),
   HOME:home,USERPROFILE:home,TMPDIR:tmp,TEMP:tmp,TMP:tmp,PATH:bin,KHOR_PATH:bin,KHOR_HOME:home,KHOR_VENDOR_HOME:home,
   APPDATA:join(home,'AppData','Roaming'),LOCALAPPDATA:join(home,'AppData','Local'),XDG_CONFIG_HOME:join(home,'.config'),XDG_DATA_HOME:join(home,'.local','share'),XDG_CACHE_HOME:join(home,'.cache'),
   CODEX_HOME:join(home,'.codex'),DSH_HOME:join(home,'.dsh'),CLAUDE_CONFIG_DIR:join(home,'.claude'),
   KHOR_NAME:'rc44-tool-source',KHOR_RUNTIME_DIR:join(root,'runtime'),KHOR_INSTALL_SOURCE:cli,KHOR_NO_MDNS:'1',KHOR_WEB_PORT:String(await freePort()),LANG:'en_US.UTF-8',
   HTTP_PROXY:'http://127.0.0.1:1',HTTPS_PROXY:'http://127.0.0.1:1',ALL_PROXY:'http://127.0.0.1:1',NO_PROXY:'127.0.0.1,localhost',
   KHOR_RELAY:'http://127.0.0.1:9',KHOR_RELAY_SUCCESSOR:'',KHOR_CLAUDE_USAGE_URL:'http://127.0.0.1:9/api/oauth/usage',KHOR_CODEX_USAGE_URL:'http://127.0.0.1:9/backend-api/wham/usage'};
  ownedEnv=env;
  await mkdir(join(home,'.khor'));await writeFile(join(home,'.khor','relays.json'),JSON.stringify({relays:[{url:'http://127.0.0.1:9'}],only_mine:true}));
  const info=JSON.parse((await execute(cli,['_release_info'],{env,timeout:30_000})).stdout);need(info.build.source===build.sha,2);
  const nativeId=randomUUID(),file=join(root,'fixture.jsonl'),index=join(root,'index.json'),count=260,rows=installedToolFixtureRows(count);
  await writeFile(file,rows.map(row=>JSON.stringify(row)+'\n').join(''));
  await writeFile(index,JSON.stringify([{id:nativeId,file,cwd:work,title:'RC44 tool wire',generation:1}]));
  const provider=fileURLToPath(new URL('./acp-reader.mjs',import.meta.url));
  await execute(cli,['agents','add',AGENT,'--',node,provider,index],{env,cwd:work,timeout:30_000});
  Object.freeze(env);const fixture=Object.freeze({root,cli,env,nativeId,file,count,fixtureHashBytes:Object.freeze(hash(rows))});ownedFixtures.add(fixture);return fixture;
 }catch(error){if(ownedEnv)await execute(cli,['quit'],{env:ownedEnv,timeout:10_000}).catch(()=>{});throw error instanceof ToolFailure?error:new ToolFailure(1,2)}
}

/** One loopback bearer, kept in memory. Only this owned source is contacted. */
export function toolHttpApi(link){
 const url=new URL(link),key=url.searchParams.get('k');need(url.protocol==='http:'&&url.hostname==='127.0.0.1'&&url.port&&key&&!url.username&&!url.password,3);
 return async(name,args={})=>{
  need(commands.has(name),3);
  const response=await fetch(url.origin+'/api/'+name,{method:'POST',redirect:'error',headers:{'content-type':'application/json',authorization:'Bearer '+key},body:JSON.stringify(args),signal:AbortSignal.timeout(45_000)});
  if(!response.ok)throw new ToolFailure(3,3,response.status);
  return response.json();
 };
}
export async function startInstalledToolSource(fixture){
 let child;
 try{
  need(ownedFixtures.has(fixture),4);
  child=spawn(fixture.cli,['serve'],{env:fixture.env,cwd:fixture.root,stdio:'ignore'});
  let spawnFailed=false;child.once('error',()=>{spawnFailed=true});
  const endpoint=join(fixture.env.KHOR_HOME,'.khor','endpoint.json'),deadline=Date.now()+45_000;
  while(!await access(endpoint).then(()=>true,()=>false)){
   need(!spawnFailed&&child.exitCode===null&&child.signalCode===null,23);
   need(Date.now()<deadline,24);await delay(100);
  }
  // The CLI's shareable link probes a routable LAN address. Only the
  // isolated resident's loopback face is part of this two-device check.
  const keyFile=join(fixture.root,'home','.khor','web.key');
  const key=await readFile(keyFile,'utf8').catch(()=>{throw new ToolFailure(22,2)});
  need(/^[a-f0-9]{32}$/.test(key),22);
  const target=new URL('http://127.0.0.1:'+fixture.env.KHOR_WEB_PORT+'/');
  target.searchParams.set('k',key);
  const source=Object.freeze({api:toolHttpApi(target.href),async stop(){await execute(fixture.cli,['quit'],{env:fixture.env,timeout:10_000}).catch(()=>{});if(child.exitCode===null&&child.signalCode===null)child.kill();}});ownedSources.set(source,fixture);return source;
 }catch(error){if(ownedFixtures.has(fixture))await execute(fixture.cli,['quit'],{env:fixture.env,timeout:10_000}).catch(()=>{});if(child?.pid&&child.exitCode===null)child.kill();throw error instanceof ToolFailure?error:new ToolFailure(4,2)}
}

async function read(api,ident,binding,name,args){
 const requestKey=await api('history_begin',{id:ident,binding});
 let failed=false;
 try{return await api(name,{id:ident,binding,requestKey,...args})}
 catch(error){failed=true;throw error}
 finally{try{await api('history_cancel',{id:ident,binding,requestKey})}catch(error){if(!failed)throw error}}
}
async function pageSnapshot(api,ident,binding){
 for(let attempt=0;attempt<60;attempt++){
  const page=await read(api,ident,binding,'history_page',{cursor:null,newer:false,toolSummaries:true});
  if(page.indexing){await delay(100);continue}
  const positions=page.entries.filter(entry=>entry.record&&['tool_call','tool_call_update'].includes((entry.frame?.update?.update??entry.frame?.update)?.sessionUpdate)).map(entry=>Object.fromEntries(['start','end','item'].map(key=>[key,entry.record[key]])));
  need(positions.length>0&&page.newer,6);return{cursor:page.newer,positions};
 }
 throw new ToolFailure(6);
}
async function activity(api,ident,binding,snapshot,query){
 for(let attempt=0;attempt<60;attempt++){
  const answer=await read(api,ident,binding,'history_activity',{cursor:snapshot.cursor,query});
  if(answer.read.state==='building'){await delay(100);continue}
  need(answer.read.state==='ready',7);return answer;
 }
 throw new ToolFailure(7);
}
/** Exported for controlled protocol counterexamples; returns raw rows privately. */
export async function installedToolDirectory(api,ident,binding,snapshot,count,appended=false){
 const located=await activity(api,ident,binding,snapshot,{kind:'locate',positions:snapshot.positions});
 const group=located.tools[0]?.summary.group;need(group&&group.count===count&&group.latest?.id===id(count-1)&&group.latest.status===(appended?'completed':'failed'),8);
 const rows=[],backward=[];let forwardPages=0,backwardPages=0;
 for(const backwards of [false,true]){
  let after=null,pages=0;const seen=new Set();
  for(;;){
   need(++pages<12,9);
   const result=await activity(api,ident,binding,snapshot,{kind:'tools',group:group.position,contiguous:false,backwards,after});
   const batch=result.tools.map(tool=>tool.summary);need(batch.length<=128,9);
   if(backwards)backward.unshift(...batch);else rows.push(...batch);
   if(!result.read.more)break;
   need(batch.length>0,9);after=(backwards?batch[0]:batch.at(-1)).position;
   const key=JSON.stringify(after);need(!seen.has(key),9);seen.add(key);
  }
  if(backwards)backwardPages=pages;else forwardPages=pages;
 }
 need(rows.length===count&&forwardPages>=3&&backwardPages>=3,10);
 for(let index=0;index<count;index++){
  const status=appended?(index===0||index===count-2?'failed':'completed'):(index===count-1?'failed':index===count-2?'in_progress':'completed');
  need(rows[index].id===id(index)&&rows[index].status===status&&rows[index].title==='RC44 tool '+index&&rows[index].kind===(appended&&index===count-1?'read':'execute')&&rows[index].group.count===count&&rows[index].group.latest.id===id(count-1),11);
 }
 try{assert.deepEqual(backward,rows)}catch{throw new ToolFailure(12)}
 return{rows,facts:{tools:count,forwardPages,backwardPages,latestOrdinal:count-1,summaryHashBytes:hash(canonical(rows))}};
}
export function assertInstalledToolRowsMatch(left,right){try{assert.deepEqual(left,right)}catch{throw new ToolFailure(18)}}

/** Call only after the existing runner has proved its owned installed target. */
export async function checkInstalledToolWire(nativePage,{fixture,source,viewerHomeId,out,build}){
 const report={schema:1,passed:false,stageCode:0,fixtureHashBytes:fixture.fixtureHashBytes,
  buildSourceBytes:/^[a-f0-9]{40}$/.test(build?.sha??'')?[...Buffer.from(build.sha,'hex')]:[],
  msiHashBytes:/^[a-f0-9]{64}$/.test(build?.installer??'')?[...Buffer.from(build.installer,'hex')]:[],checks:[]};
 let stage=0;
 try{
  need(ownedFixtures.has(fixture)&&ownedSources.get(source)===fixture&&isAbsolute(out),13);
  need(hosted(),13);
  need(new URL(nativePage.url()).hostname==='tauri.localhost'&&/^[a-f0-9]{40}$/.test(build.sha)&&/^[a-f0-9]{64}$/.test(build.installer),13);
  const native=async(name,args={})=>{need(commands.has(name),13);return nativePage.evaluate(({name,args})=>{if(!window.__TAURI_INTERNALS__?.invoke)throw Error('Native IPC unavailable');return window.__TAURI_INTERNALS__.invoke(name,args)},{name,args})};
  stage=1;
  const viewer=await native('devices'),sourceRows=await source.api('devices'),own=viewer.find(row=>row.me),owner=sourceRows.find(row=>row.me);
  need(own?.id===viewerHomeId&&owner?.id&&owner.id!==own.id&&owner.name==='rc44-tool-source',14);
  stage=2;
  const {token}=await source.api('invite');
  need(typeof token==='string'&&token.length>0,25);
  stage=21;
  await native('pair',{ticket:token});
  for(const api of [native,source.api]){stage=api===native?22:24;const outcomes=await api('sync_now');need(outcomes.length>0&&outcomes.every(row=>row.ok===true),15);stage++;const devices=await api('devices');need(devices.length===2&&devices.some(row=>row.id===owner.id)&&devices.some(row=>row.id===own.id),15)}
  stage=31;
  const catalog=await source.api('session_import',{home:owner.id,action:{kind:'refresh',agent:AGENT}});need(catalog.value.rows.some(row=>row.native_id===fixture.nativeId),16);
  const previewArgs={home:owner.id,action:{kind:'preview',agent:AGENT,native_id:fixture.nativeId}};
  stage=32;
  const preview=await source.api('session_import',previewArgs);need(preview.id&&preview.locator,16);
  const ident=preview.id,bindings=[];
  for(const api of [native,source.api]){stage=api===native?33:34;const answer=await api('session_content',{id:ident,locator:preview.locator});need(answer.kind==='available',17);bindings.push(answer.binding)}
  stage=35;
  const old=await pageSnapshot(source.api,ident,bindings[1]);
  async function compare(phaseCode,snapshot,count,appended){
   const results=[];
   for(const [index,api]of [native,source.api].entries()){
    const result=await installedToolDirectory(api,ident,bindings[index],snapshot,count,appended);results.push(result);
    report.checks.push({phaseCode,transportCode:index+1,...result.facts});
   }
   assertInstalledToolRowsMatch(results[0].rows,results[1].rows);
   return results[0].rows;
  }
  stage=4;const initial=await compare(1,old,fixture.count,false);
  stage=5;await appendFile(fixture.file,installedToolFixtureRows(fixture.count,true).map(row=>JSON.stringify(row)+'\n').join(''));
  await source.api('session_import',previewArgs);
  const fresh=await pageSnapshot(source.api,ident,bindings[1]);need(fresh.cursor!==old.cursor,19);
  stage=6;assertInstalledToolRowsMatch(initial,await compare(2,old,fixture.count,false));
  stage=7;await compare(3,fresh,fixture.count+1,true);
  need(report.checks.length===6,20);report.passed=true;report.stageCode=8;
 }catch(error){report.stageCode=stage;report.failure={kindCode:error instanceof ToolFailure?error.kindCode:failureKind(error),code:error instanceof ToolFailure?error.stageCode:199,httpStatus:error instanceof ToolFailure?error.httpStatus:0};}
 assertNumericToolReport(report);await writeFile(join(out,'installed-tool-wire.json'),JSON.stringify(report,null,2));
 if(!report.passed)throw new ToolFailure(report.stageCode,report.failure.code,report.failure.httpStatus);
 return report;
}

/** One hook for an existing, already verified installed-app launcher. */
export async function runInstalledToolWire(nativePage,{root,cli,build,viewerHomeId,out,node=process.execPath}){
 need(hosted()&&isAbsolute(out),13);
 let source,checking=false;
 try{
  const fixture=await prepareInstalledToolFixture({root,cli,build,node});
  source=await startInstalledToolSource(fixture);checking=true;
  return await checkInstalledToolWire(nativePage,{fixture,source,viewerHomeId,out,build});
 }catch(error){
  if(!checking){const report={schema:1,passed:false,stageCode:0,failure:{code:error instanceof ToolFailure?error.stageCode:199,kindCode:error instanceof ToolFailure?error.kindCode:2,httpStatus:error instanceof ToolFailure?error.httpStatus:0}};assertNumericToolReport(report);await writeFile(join(out,'installed-tool-wire.json'),JSON.stringify(report));}
  throw error instanceof ToolFailure?error:new ToolFailure(0,2);
 }finally{await source?.stop()}
}
