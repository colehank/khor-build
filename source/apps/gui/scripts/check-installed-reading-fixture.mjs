// Lightweight checks for disposable preparation and the real stdio boundary.
// Does not launch/build Khor, a browser or any model provider.
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,writeFile,readFile,appendFile,rm,stat,realpath} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import readline from 'node:readline';
import {zstdDecompressSync} from 'node:zlib';
import {prepareInstalledReading} from './installed-gui/reading-matrix.mjs';
import {readingAnchor} from './installed-gui/performance.mjs';
// Large source records have no ordinary message wrapper. A sample must
// track their exact native entry, even when the virtual list is recycled.
{
 const row=(entry,top,height)=>({dataset:{historyEntry:entry},hasAttribute:()=>false,getBoundingClientRect:()=>({top,bottom:top+height,height})});
 const rows=[row('pre',0,15),row('not-mounted',64,0),row('75776:2',-1500,2050),row('next',550,80)];
 const view={getBoundingClientRect:()=>({top:20,bottom:640}),closest:()=>null,querySelectorAll:selector=>{
  assert.equal(selector,'[data-history-row][data-history-entry]');return rows;
 }};
 const anchor=readingAnchor(view);
 assert.deepEqual(anchor,{entry:'75776:2',top:-1520});
 rows.splice(2,1,row('75776:2',-1494,2050));
 assert.equal(readingAnchor(view,anchor.entry).top-anchor.top,6);
 rows.splice(2,1);
 assert.equal(readingAnchor(view,anchor.entry),null);
}
const root=await mkdtemp(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-reading-fixture-'));
try{
 const fixture=join(root,'isolated');await mkdir(fixture);
 const cli=join(root,process.platform==='win32'?'noop-cli.cmd':'noop-cli');
 // Only registration is accepted; no real application binary is involved.
 await writeFile(cli,process.platform==='win32'?'@if "%1 %2 %3"=="agents add rc44-matrix-acp" (exit /b 0) else (exit /b 1)\r\n':'#!/bin/sh\n[ "$1 $2 $3" = "agents add rc44-matrix-acp" ]\n',{mode:0o700});
 const options={isolation:{root:fixture,home:join(fixture,'home'),store:join(fixture,'store'),workspace:join(fixture,'workspace')},cli,out:join(root,'evidence'),turns:3,turnBytes:1024};
 // Windows execFile cannot launch a .cmd directly; leave binary registration
 // to the native runner rather than turn on a shell for caller-supplied paths.
 if(process.platform==='win32'){
  await assert.rejects(prepareInstalledReading({...options,legacyCli:'relative'}),/together/);
  console.log('PASS absolute/pair contract; protocol/preparation check runs with native executable on Windows');
 }else{
  const samples=join(root,'reading');await mkdir(samples);
  const {manifest:loaded}=await prepareInstalledReading({...options,performance:true,
   isolation:{root:samples,home:join(samples,'home'),store:join(samples,'store'),workspace:join(samples,'workspace')}});
  assert.deepEqual(loaded.sources.map(item=>item.shape),['short','long','tools']);
  assert.equal(new Set(loaded.sources.map(item=>item.id)).size,3);
  assert(loaded.sources.every(item=>item.role==='legacy'&&item.provider==='codex'));
  const [short,long,tools]=loaded.sources;
  assert(short.decodedBytes<32*1024&&long.decodedBytes>16*1024*1024);
  const events=(await readFile(tools.file,'utf8')).trim().split('\n').map(line=>JSON.parse(line).payload);
  const calls=events.filter(event=>event.type==='function_call').map(event=>event.call_id);
  assert.equal(new Set(calls).size,6*tools.turns);
  assert.deepEqual(calls,events.filter(event=>event.type==='function_call_output').map(event=>event.call_id));
  assert(events.at(-1).message.includes('RC44 tools paragraph 23.'));
  const {manifest,env}=await prepareInstalledReading(options);
  assert.equal(manifest.sources.length,12);assert.equal(manifest.longHistory,false);assert.equal(manifest.legacyPrepared,false);
  assert.equal(env.KHOR_HOME,await realpath(options.isolation.store));assert.equal(env.KHOR_NAME,'rc44-reading-isolated');assert(!('OPENAI_API_KEY' in env));
  for(const source of manifest.sources){
   const bytes=await readFile(source.file);let decoded=bytes;
   if(source.provider==='dsh'){
    const frames=[];let at=0;
    while(at<bytes.length){const size=bytes.readUInt32LE(at+5),end=at+9+size+Math.ceil(size/(128*1024))*3;const text=zstdDecompressSync(bytes.subarray(at,end));assert.equal(text.length,size);frames.push(text);at=end;}
    assert.equal(frames.length,4);decoded=Buffer.concat(frames);
   }
   const rows=decoded.toString('utf8').trim().split('\n').map(line=>JSON.parse(line));
   assert(rows.length>=6);assert(decoded.includes('REVISION_A'));assert.equal(source.turns,3);assert((await stat(source.file)).size>0);
  }
  await assert.rejects(prepareInstalledReading(options),/new empty isolated root/,'preparation must not overwrite a prior store');
  const provider=spawn(process.execPath,[join(fixture,'vendor-bin/independent-reader.mjs'),manifest.index],{stdio:['pipe','pipe','inherit']});
  const pending=new Map(),updates=[];let serial=0;
  readline.createInterface({input:provider.stdout}).on('line',line=>{const reply=JSON.parse(line);if(reply.id!==undefined){pending.get(reply.id)?.(reply);pending.delete(reply.id);}else updates.push(reply);});
  const call=(method,params={})=>new Promise((resolve,reject)=>{const id=++serial,timer=setTimeout(()=>reject(Error('isolated stdio timeout')),5000);pending.set(id,value=>{clearTimeout(timer);resolve(value)});provider.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');});
  try{
   assert.equal((await call('initialize')).result._meta.sessionRead.supported,true);
   const listed=(await call('session/list')).result.sessions;assert.equal(listed.length,3);
   const source=manifest.sources.find(source=>source.provider==='acp'),params={sessionId:source.id,replayFrom:{type:'start'}};
   const first=await call('_session/read',params);assert.equal(first.result.cursorId,'1:6');assert.equal(updates.length,6);
   await appendFile(source.file,JSON.stringify({sessionUpdate:'agent_message_chunk',content:{type:'text',text:'new synthetic record'}})+'\n');
   const next=await call('_session/read',{sessionId:source.id,replayFrom:{type:'cursor',cursorId:first.result.cursorId}});assert.equal(next.result.cursorId,'1:7');assert.equal(updates.length,7);
   const index=JSON.parse(await readFile(manifest.index,'utf8'));index.find(row=>row.id===source.id).generation++;await writeFile(manifest.index,JSON.stringify(index));
   assert.equal((await call('_session/read',{sessionId:source.id,replayFrom:{type:'cursor',cursorId:next.result.cursorId}})).error.data.reason,'invalid_cursor');
   assert.equal((await call('session/load',{sessionId:source.id})).error.code,-32601);
  }finally{const ended=once(provider,'exit');provider.kill();await ended;}
  const codex=manifest.sources.find(source=>source.provider==='codex'&&source.role==='write'),before=await readFile(codex.file,'utf8');
  const writer=spawn(env.KHOR_CODEX,['app-server'],{env,stdio:['pipe','pipe','inherit']}),requests=new Map();let sequence=0,completed;
  const completion=new Promise(resolve=>{completed=resolve});
  readline.createInterface({input:writer.stdout}).on('line',line=>{const reply=JSON.parse(line);if(reply.id!==undefined){requests.get(reply.id)?.(reply);requests.delete(reply.id);}else if(reply.method==='turn/completed')completed(reply);});
  const ask=(method,params={})=>new Promise((resolve,reject)=>{const id=++sequence,timer=setTimeout(()=>reject(Error('isolated Codex timeout')),5000);requests.set(id,value=>{clearTimeout(timer);resolve(value)});writer.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');});
  try{
   const resumed=(await ask('thread/resume',{threadId:codex.id,cwd:manifest.isolation.workspace})).result.thread;assert.equal(resumed.id,codex.id);assert.equal(resumed.cwd,manifest.isolation.workspace);assert.equal(resumed.path,await realpath(codex.file));
   const start=await ask('turn/start',{threadId:codex.id,input:[{type:'text',text:'RC44_ISOLATED_JOURNAL'}]});assert(start.result.turn.id);
   assert.equal((await completion).params.turn.status,'completed');
   const after=await readFile(codex.file,'utf8');assert(after.startsWith(before));assert.equal(after.slice(before.length).trim().split('\n').length,2);assert(after.includes('RC44 journal answer RC44_ISOLATED_JOURNAL'));
  }finally{const ended=once(writer,'exit');writer.kill();await ended;}
  console.log('PASS isolated preparation, complete multi-frame DSH, readonly ACP replay/delta/reset/refusal, and native-lock-owner Codex append protocol');
 }
}finally{await rm(root,{recursive:true,force:true});}
