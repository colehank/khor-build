// Operator-run protocol acceptance for a disposable, separately authorized
// account. This does not claim GUI, ownership-fence or vendor-desktop coverage.
// No package installation, authentication, session/new or fork is performed.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {existsSync,mkdirSync,readFileSync,realpathSync,writeFileSync} from 'node:fs';
import {dirname,isAbsolute,join,relative,sep} from 'node:path';

const [manifestPath,phase='inspect'] = process.argv.slice(2);
assert(manifestPath && ['inspect','preview','continue'].includes(phase),
  'Usage: node scripts/check-acp-independent.mjs <private-manifest.json> inspect|preview|continue');
const config = JSON.parse(readFileSync(manifestPath,'utf8'));
const inside=(parent,child,allowRoot=false)=>{
  const tail=relative(parent,child);
  return tail===''?allowRoot:!isAbsolute(tail)&&tail!=='..'&&!tail.startsWith('..'+sep);
};
assert.equal(config.isolatedOsTestAccount,true,'Run from a dedicated OS test account, with its own vendor login/keychain');
for (const field of ['home','cwd','command','evidence']) assert(isAbsolute(config[field]),field+' must be absolute');
const home = realpathSync(config.home), cwd = realpathSync(config.cwd);
assert(inside(home,cwd),'cwd must be a disposable child of the test home');
const evidenceTail=relative(config.home,config.evidence);
assert(inside(config.home,config.evidence),'evidence must be a private child of the test home');
config.evidence=join(home,evidenceTail);
const privateDirectory=directory=>{
  let ancestor=directory;
  while(!existsSync(ancestor))ancestor=dirname(ancestor);
  assert(inside(home,realpathSync(ancestor),true),'Private directory ancestor escapes the test home');
  mkdirSync(directory,{recursive:true,mode:0o700});
  assert(inside(home,realpathSync(directory)),'Private directory symlink escapes the test home');
};
assert(Array.isArray(config.args) && config.args.every(arg=>typeof arg==='string'));
assert(config.nativeId && typeof config.nativeId==='string' && config.nativeId.length<=4096);
assert(config.expectedHistory && typeof config.expectedHistory==='string');
assert(config.ownerReleased===true || phase!=='continue',
  'Continue requires ownerReleased:true after the original host has actually exited');
if (phase==='continue') {
  assert(typeof config.prompt==='string' && config.prompt.trim());
  assert(!config.prompt.includes(config.expectedHistory),'The continuation prompt must not leak the context marker');
  assert(config.expectedReply && typeof config.expectedReply==='string');
}
privateDirectory(config.evidence);
const evidence = name => join(config.evidence,phase+'-'+name);
// An explicit environment prevents inheriting the operator's API keys,
// alternate credential homes, proxies, shell profiles and runtime endpoints.
const env = process.platform==='win32' ? {
  SystemRoot:process.env.SystemRoot,WINDIR:process.env.WINDIR,
  USERPROFILE:home,APPDATA:join(home,'AppData','Roaming'),LOCALAPPDATA:join(home,'AppData','Local'),
  TEMP:join(home,'tmp'),TMP:join(home,'tmp'),
} : {SHELL:'/bin/sh',TMPDIR:join(home,'tmp')};
privateDirectory(join(home,'tmp'));
assert(typeof config.path==='string' && config.path,'Provide the dedicated test PATH explicitly');
Object.assign(env,{HOME:home,PATH:config.path,LANG:'en_US.UTF-8'});
// Only the documented vendor-home overrides are accepted. Credentials
// themselves stay in the dedicated user's stores, never in this manifest.
for (const field of ['CODEX_HOME','CLAUDE_CONFIG_DIR','DSH_HOME']) {
  if (config.vendorEnv?.[field]) {
    const value=realpathSync(config.vendorEnv[field]);
    assert(inside(home,value,true),field+' escapes the test home');
    env[field]=value;
  }
}
const child = spawn(config.command,config.args,{cwd,env,shell:false,
  detached:process.platform!=='win32',stdio:['pipe','pipe','pipe']});
const exited = once(child,'exit').catch(()=>{});
function cancel(signal='SIGTERM') {
  if(process.platform!=='win32' && child.pid) {
    try {process.kill(-child.pid,signal);} catch(error) {if(error.code!=='ESRCH')throw error;}
  } else if(child.exitCode===null&&!child.signalCode) child.kill(signal);
}
// Preserve stderr only in private evidence: adapters can print account data.
let stderr='';
child.stderr.on('data',chunk=>{stderr=(stderr+chunk).slice(-64*1024);});
const pending=new Map(), methods=[], updates=[];
let sequence=0, fatal=null, totalBytes=0;
const fail=error=>{
  fatal??=error;
  for (const {reject,timer} of pending.values()) {clearTimeout(timer);reject(fatal);}
  pending.clear();
};
child.on('error',fail);
child.stdin.on('error',fail);
child.on('exit',(code,signal)=>fail(new Error('ACP child exited: '+code+' '+(signal??''))));
const lines=createInterface({input:child.stdout,crlfDelay:Infinity});
lines.on('line',line=>{
  try {
    totalBytes+=Buffer.byteLength(line);
    assert(totalBytes<=16*1024*1024,'ACP output exceeded 16 MiB acceptance budget');
    const message=JSON.parse(line);
    if (message.method) {
      // This runner cannot approve tools, authenticate or answer elicitation.
      // Refuse requests instead of letting a provider wait indefinitely.
      if (message.id!==undefined) {
        child.stdin.write(JSON.stringify({jsonrpc:'2.0',id:message.id,error:{code:-32601,message:'Noninteractive acceptance runner'}})+'\n');
        throw new Error('ACP requested interaction: '+message.method);
      }
      assert(message.method==='session/update','Unexpected notification '+message.method);
      assert.equal(message.params.sessionId,config.nativeId,'Provider emitted another session identity');
      const update=message.params.update;
      if (['agent_message_chunk','user_message_chunk'].includes(update?.sessionUpdate) && update.content?.type==='text')
        updates.push({speaker:update.sessionUpdate,text:update.content.text});
      return;
    }
    const request=pending.get(message.id);
    assert(request,'Unexpected ACP response identity');
    pending.delete(message.id);clearTimeout(request.timer);
    if (message.error) request.reject(new Error(JSON.stringify(message.error)));
    else request.resolve(message.result);
  } catch(error) {fail(error);cancel();}
});
function rpc(method,params) {
  if(fatal)return Promise.reject(fatal);
  const id=++sequence;
  methods.push({method,...params.sessionId?{sessionId:params.sessionId}:{}});
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{fail(new Error('Timed out: '+method));cancel();},120000);
    pending.set(id,{resolve,reject,timer});
    child.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');
  });
}
let result;
try {
  const hello=await rpc('initialize',{protocolVersion:1,clientCapabilities:{},clientInfo:{name:'khor-independent-acceptance',version:'1'}});
  assert.equal(hello.protocolVersion,1);
  const caps=hello.agentCapabilities??{}, sessions=caps.sessionCapabilities??{};
  const capabilities={agentInfo:hello.agentInfo??null,load:!!caps.loadSession,resume:!!sessions.resume,
    list:!!sessions.list,read:hello._meta?.sessionRead?.supported===true,
    authMethods:(hello.authMethods??[]).map(method=>({id:method.id,name:method.name}))};
  writeFileSync(evidence('capabilities.json'),JSON.stringify(capabilities,null,2),{mode:0o600});
  assert(capabilities.list,'Provider cannot list history; record this limitation');
  let cursor, found=null;
  const cursors=new Set();
  for(let page=0;page<64;page++) {
    const listed=await rpc('session/list',{...cursor?{cursor}:{},...sessions.archive?{archived:'exclude'}:{}});
    assert(Array.isArray(listed.sessions));
    for(const session of listed.sessions)if(session.sessionId===config.nativeId){
      assert.equal(realpathSync(session.cwd),cwd,'The native session directory changed');found=session;
    }
    if(!listed.nextCursor)break;
    assert(!cursors.has(listed.nextCursor),'Provider repeated a list cursor');
    cursors.add(listed.nextCursor);cursor=listed.nextCursor;
    assert(page<63,'Provider exceeded page budget');
  }
  assert(found,'Complete native ID was not listed');
  assert(found.archived!==true);
  if(phase==='preview') {
    assert(capabilities.read,'Read-only replay unavailable; do not substitute load/resume');
    await rpc('_session/read',{sessionId:config.nativeId,replayFrom:{type:'start'}});
    assert(updates.map(update=>update.text).join('').includes(config.expectedHistory),'Exact history marker not replayed');
  } else if(phase==='continue') {
    assert(capabilities.resume||capabilities.load,'Provider cannot recover this native session');
    const opened=await rpc(capabilities.resume?'session/resume':'session/load',{
      sessionId:config.nativeId,cwd,mcpServers:[]});
    if(opened?.sessionId!==undefined)assert.equal(opened.sessionId,config.nativeId);
    updates.length=0;
    await rpc('session/prompt',{sessionId:config.nativeId,prompt:[{type:'text',text:config.prompt}]});
    assert(updates.filter(update=>update.speaker==='agent_message_chunk').map(update=>update.text).join('')
      .includes(config.expectedReply),'Continuation did not retain the expected context');
  }
  result={phase,passed:true,nativeId:config.nativeId,cwd,capabilities,
    limitation:'Direct ACP only; GUI import, execution ownership and vendor desktop require separate acceptance'};
} catch(error) {
  result={phase,passed:false,reason:String(error)};
  process.exitCode=1;
  console.error(phase+' failed; inspect private evidence');
} finally {
  lines.close();child.stdin.end();
  let timer;
  // Give the adapter EOF first so it can reap its vendor child. The POSIX
  // fallback targets only the process group created by this runner.
  await Promise.race([exited,new Promise(resolve=>{timer=setTimeout(resolve,5000);})]);
  clearTimeout(timer);cancel();
  if(child.exitCode===null&&!child.signalCode) {
    cancel('SIGKILL');
    await Promise.race([exited,new Promise(resolve=>{timer=setTimeout(resolve,5000);})]);
    clearTimeout(timer);
  }
  if(child.exitCode===null&&!child.signalCode) {
    await Promise.race([exited,new Promise(resolve=>{timer=setTimeout(resolve,5000);})]);
    clearTimeout(timer);
  }
  if(child.exitCode===null&&!child.signalCode) {
    result={...result,passed:false,cleanup:'Owned ACP child did not confirm exit'};
    process.exitCode=1;
  }
  writeFileSync(evidence('methods.json'),JSON.stringify(methods,null,2),{mode:0o600});
  writeFileSync(evidence('result.json'),JSON.stringify(result,null,2),{mode:0o600});
  writeFileSync(evidence('stderr.txt'),stderr,{mode:0o600});
  if(result.passed)console.log(phase+' passed; private evidence saved');
}
