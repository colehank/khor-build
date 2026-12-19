// Windows installed-only connection proof. No standalone browser fallback.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {realpath} from 'node:fs/promises';
import {basename,isAbsolute,relative} from 'node:path';
import {createHash} from 'node:crypto';
import {fileURLToPath} from 'node:url';
const valueOrNull=value=>Number.isFinite(value)&&value>1?value:null;
const digest=value=>createHash('sha256').update(value).digest('hex');
const stages=new Set(['request','app-process','listen-port','browser-process','parent-chain','profile','display-type','window','display-rate','facts','ownership','spawn','stdin','process','protocol','complete']);
const kinds=new Set(['ok','operation','permission','command-unavailable','missing-value','type-unavailable','compile','argument','not-found','resource','timeout','parse','exit','invalid-reply','ownership']);
const integer=(value,fallback=0)=>Number.isSafeInteger(value)?value:fallback;
class NativeProofError extends Error{
 constructor(diagnostic){super('native-proof-'+diagnostic.stage+'-'+diagnostic.kind);this.code=this.message;this.diagnostic=diagnostic;}
}
export function validateNativeProcessFacts(value,appPid){
 let checkCode=0;
 for(const [index,key]of ['appAlive','imageMatches','descendsFromApp','profileMatches','windowFound'].entries())if(value?.[key]!==true){checkCode=index+1;break;}
 if(!checkCode&&value.appPid!==appPid)checkCode=6;
 if(!checkCode&&String(value.browserName).toLowerCase()!=='msedgewebview2.exe')checkCode=7;
 if(!checkCode&&!(value.browserPid>0&&value.appStart&&value.browserStart))checkCode=8;
 if(checkCode)throw new NativeProofError({ok:false,stage:'ownership',kind:'ownership',checkCode});
 return value;
}
/** Parse only our fixed protocol. stderr is classified in memory, never emitted. */
export function decodeNativeProcessReply({stdout='',stderr='',code=null,signal=null,timedOut=false,stdinFailed=false,spawnCode=null,durationMs=0}){
 const diagnostic={ok:false,stage:'process',kind:'exit',categoryCode:0,hresult:0,exitCode:integer(code,null),signalCode:signal==='SIGTERM'?1:signal==='SIGKILL'?2:signal?3:0,timedOut:!!timedOut,stdinFailed:!!stdinFailed,stdoutBytes:Buffer.byteLength(stdout),stderrBytes:Buffer.byteLength(stderr),durationMs:Number.isFinite(durationMs)&&durationMs>=0?durationMs:0,checkCode:0};
 let reply,malformed=false;
 for(const line of stdout.replace(/^\uFEFF/,'').trim().split(/\r?\n/)){
  if(!line.trim())continue;
  let frame;try{frame=JSON.parse(line);}catch{malformed=true;continue;}
  if(frame?.progress===true&&stages.has(frame.stage))diagnostic.stage=frame.stage;
  else if(typeof frame?.ok==='boolean')reply=frame;
  else malformed=true;
 }
 if(timedOut)return{diagnostic:{...diagnostic,kind:'timeout'}};
 if(spawnCode)return{diagnostic:{...diagnostic,stage:'spawn',kind:spawnCode==='EACCES'?'permission':spawnCode==='ENOENT'?'not-found':'operation'}};
 if(reply?.ok===false&&stages.has(reply.stage)&&kinds.has(reply.kind)&&reply.kind!=='ok')return{diagnostic:{...diagnostic,stage:reply.stage,kind:reply.kind,categoryCode:integer(reply.categoryCode),hresult:integer(reply.hresult),checkCode:integer(reply.checkCode)}};
 if(!malformed&&code===0&&reply?.ok===true&&reply.facts&&typeof reply.facts==='object')return{facts:reply.facts,diagnostic:{...diagnostic,ok:true,stage:'complete',kind:'ok'}};
 if(/ParserError|ParseException|SyntaxError|IndentationError/.test(stderr))return{diagnostic:{...diagnostic,stage:'protocol',kind:'parse'}};
 if(/CommandNotFoundException/.test(stderr))return{diagnostic:{...diagnostic,kind:'command-unavailable'}};
 if(/UnauthorizedAccess|PSSecurityException/.test(stderr))return{diagnostic:{...diagnostic,kind:'permission'}};
 return{diagnostic:{...diagnostic,stage:stdinFailed?'stdin':code===0?'protocol':diagnostic.stage,kind:code===0?'invalid-reply':'exit'}};
}
async function processFacts(request,onDiagnostic,python){
 const executable=python,script=fileURLToPath(new URL('./glisse-win32-proof.py',import.meta.url));
 const system=Object.fromEntries(Object.entries(process.env).filter(([key])=>/^(SystemRoot|WinDir|ComSpec|TEMP|TMP|Path|PATHEXT)$/i.test(key)));
 const child=spawn(executable,['-I','-B',script],{env:{...system,GITHUB_ACTIONS:process.env.GITHUB_ACTIONS,RUNNER_ENVIRONMENT:process.env.RUNNER_ENVIRONMENT,RUNNER_TEMP:process.env.RUNNER_TEMP,KHOR_NATIVE_PROOF_REQUEST:JSON.stringify(request)},stdio:['ignore','pipe','pipe'],windowsHide:true});
 let stdout='',stderr='',stdoutBytes=0,stderrBytes=0,spawnCode=null,stdinFailed=false,timedOut=false;
 const began=performance.now();
 child.stdout.setEncoding('utf8').on('data',chunk=>{stdoutBytes+=Buffer.byteLength(chunk);stdout=(stdout+chunk).slice(-16384)});
 child.stderr.setEncoding('utf8').on('data',chunk=>{stderrBytes+=Buffer.byteLength(chunk);stderr=(stderr+chunk).slice(-16384)});
 child.once('error',error=>{spawnCode=error.code??'unknown';});
 // close follows stream drain; exit alone can lose the final JSON error frame.
 const result=new Promise(resolve=>child.once('close',(code,signal)=>resolve({code,signal})));
 const timer=setTimeout(()=>{timedOut=true;child.kill();},20_000);
 let decoded;
 try{decoded=decodeNativeProcessReply({...await result,stdout,stderr,spawnCode,stdinFailed,timedOut,durationMs:performance.now()-began});}
 finally{clearTimeout(timer);}
 decoded.diagnostic.stdoutBytes=stdoutBytes;decoded.diagnostic.stderrBytes=stderrBytes;
 if(decoded.facts){try{validateNativeProcessFacts(decoded.facts,request.appPid);}catch(error){decoded.diagnostic={...decoded.diagnostic,...error.diagnostic,ok:false};delete decoded.facts;}}
 await onDiagnostic?.(decoded.diagnostic);
 if(!decoded.facts)throw new NativeProofError(decoded.diagnostic);
 return decoded.facts;
}
export function validBundledUrl(url){try{const parsed=new URL(url);return ['http:','https:'].includes(parsed.protocol)&&parsed.hostname==='tauri.localhost';}catch{return false;}}
async function nativeInputs({endpoint,appPid,application,webviewProfile,python}){
 assert(process.platform==='win32'&&process.env.GITHUB_ACTIONS==='true'&&process.env.RUNNER_ENVIRONMENT==='github-hosted','run only in the owned Windows installed-app job');
 assert(Number.isInteger(appPid)&&appPid>0);assert(isAbsolute(application)&&isAbsolute(webviewProfile)&&isAbsolute(python));assert(basename(webviewProfile).startsWith('private-webview-'));
 const temp=await realpath(process.env.RUNNER_TEMP),profile=await realpath(webviewProfile),binary=await realpath(application),interpreter=await realpath(python);
 for(const path of [profile,binary]){const nested=relative(temp,path);assert(nested&&!nested.startsWith('..')&&!isAbsolute(nested),'native process/profile must belong to this CI isolation root');}
 const address=new URL(endpoint);assert(address.protocol==='http:'&&address.hostname==='127.0.0.1'&&Number(address.port)>0&&!address.username&&!address.password&&!address.search&&!address.hash);
 return{address,appPid,profile,binary,interpreter,request:{appPid,port:Number(address.port),profile,application:binary}};
}
/** A small ownership-only call. Full S5 still requires the actual CDP target. */
export async function probeWindowsNativeProcess(options,onDiagnostic){
 const {request,interpreter}=await nativeInputs(options);return processFacts(request,onDiagnostic,interpreter);
}
export async function windowsNativeTargetVerifier(page,options){
 const {address,appPid,profile,binary,interpreter,request}=await nativeInputs(options),{onDiagnostic}=options;
 const originalUrl=page.url();assert(validBundledUrl(originalUrl),'start from the actual packaged application');const original=new URL(originalUrl),allowed=new Set();
 const session=await page.context().newCDPSession(page);await session.send('Page.enable');
 const initial=(await session.send('Target.getTargetInfo')).targetInfo;assert.equal(initial.type,'page');
 const browserVersion=await session.send('Browser.getVersion');assert(browserVersion.protocolVersion&&browserVersion.product);
 let baseline;
 const verify=async candidate=>{
  assert(candidate===page&&!page.isClosed(),'the native WebView page object changed');
  const info=(await session.send('Target.getTargetInfo')).targetInfo;assert.equal(info.targetId,initial.targetId);assert.equal(info.type,'page');
  const current=new URL(page.url()),isApplication=current.origin===original.origin&&current.pathname===original.pathname;
  assert(isApplication||allowed.has(current.origin+current.pathname),'unexpected top-level navigation escaped the installed comparison');
  const targets=await fetch(address.origin+'/json/list',{signal:AbortSignal.timeout(5000)}).then(response=>{assert(response.ok);return response.json();});assert(targets.some(target=>target.id===info.targetId&&target.type==='page'),'CDP page no longer belongs to the owned endpoint');
  const facts=await processFacts(request,onDiagnostic,interpreter);
  const proof={runtime:'WebView2',refreshHz:valueOrNull(facts.refreshHz),targetProof:digest(JSON.stringify({appPid:facts.appPid,browserPid:facts.browserPid,appStart:facts.appStart,browserStart:facts.browserStart,target:info.targetId,profile:digest(profile),binary:digest(binary)}))};
  if(baseline)assert.deepEqual(proof,baseline,'the installed native process or target was replaced');else baseline=proof;
  return proof;
 };
 await verify(page);
 return{verify,session,originalUrl,allowFixture(origin){const parsed=new URL(origin);assert(parsed.protocol==='http:'&&parsed.hostname==='127.0.0.1');for(const file of ['sdk.html','styled-empty.html','scroll-control.html'])allowed.add(parsed.origin+'/'+file);},async close(){await session.detach();}};
}
