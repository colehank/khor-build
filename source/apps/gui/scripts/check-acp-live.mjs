import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import fs from 'node:fs/promises';
import path from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {agentCommands, agentCommandText, completeAgentCommand, matchingAgentCommands} from '../src/lib/agent-commands.ts';

// Explicit binaries only: this check never downloads an adapter or adopts an existing session.
assert(process.env.CHECK_OUT,'CHECK_OUT must name a private evidence directory');
assert(process.env.ACP_LIVE_ADAPTERS,'ACP_LIVE_ADAPTERS must supply installed adapter command arrays');
const out=path.resolve(process.env.CHECK_OUT),adapters=JSON.parse(process.env.ACP_LIVE_ADAPTERS);
assert(Array.isArray(adapters)&&adapters.length>0);
await fs.mkdir(out,{recursive:true,mode:0o700});
const results=[];
for(const spec of adapters){
 assert(/^[a-z0-9-]+$/.test(spec.label)&&typeof spec.command==='string'&&Array.isArray(spec.args));
 const dir=await fs.mkdtemp(path.join(out,spec.label+'-'));
 const skill='khor-acp-'+path.basename(dir).split('-').at(-1).toLowerCase();
 const skillText=`---\nname: ${skill}\ndescription: Isolated Khor ACP acceptance; use only when explicitly named\n---\nReturn only KHOR_ACP_VERIFIED. Do not execute commands, change files, or inspect other projects.\n`;
 for(const parent of ['.agents/skills','.claude/skills']){
  const folder=path.join(dir,parent,skill);await fs.mkdir(folder,{recursive:true});await fs.writeFile(path.join(folder,'SKILL.md'),skillText,{mode:0o600});
 }
 await fs.writeFile(path.join(dir,'AGENTS.md'),'This is an isolated protocol check. Reply concisely. Do not run tools or modify files.\n',{mode:0o600});
 await fs.writeFile(path.join(dir,'CLAUDE.md'),'This is an isolated protocol check. Reply concisely. Do not run tools or modify files.\n',{mode:0o600});
 const result={label:spec.label,cwd:dir,skill,methods:[],requests:[],commands:[],ok:false};
 const child=spawn(spec.command,spec.args,{cwd:dir,env:{...process.env,...spec.env},detached:process.platform!=='win32',stdio:['pipe','pipe','pipe']});
 let nextId=0,buffer='',received=0,stderr='',closed=false,exitCode=null;
 const pending=new Map(),notes=[];
 const write=value=>{if(!child.stdin.destroyed)child.stdin.write(JSON.stringify(value)+'\n');};
 const rejectPending=error=>{for(const entry of pending.values()){clearTimeout(entry.timer);entry.reject(error);}pending.clear();};
 child.stdin.on('error',rejectPending);
 child.on('error',error=>rejectPending(error));
 child.on('exit',code=>{closed=true;exitCode=code;rejectPending(Error('adapter exited before reply'));});
 child.stderr.on('data',chunk=>{if(stderr.length<1024*1024)stderr+=chunk.toString().slice(0,1024*1024-stderr.length);});
 child.stdout.setEncoding('utf8');
 child.stdout.on('data',chunk=>{
  received+=Buffer.byteLength(chunk);
  if(received>8*1024*1024){rejectPending(Error('adapter exceeded the 8 MiB acceptance budget'));child.kill('SIGTERM');return;}
  buffer+=chunk;
  for(let at;(at=buffer.indexOf('\n'))>=0;){
   const line=buffer.slice(0,at);buffer=buffer.slice(at+1);if(!line.trim())continue;
   let message;try{message=JSON.parse(line);}catch{rejectPending(Error('adapter emitted non-JSON protocol output'));continue;}
   if(message.method){
    if(message.id!==undefined){
     result.requests.push(message.method);
     if(message.method==='session/request_permission'){
      const option=message.params?.options?.find(option=>option.kind==='reject_once');
      write({jsonrpc:'2.0',id:message.id,result:{outcome:option?{outcome:'selected',optionId:option.optionId}:{outcome:'cancelled'}}});
     }else if(message.method==='elicitation/create')write({jsonrpc:'2.0',id:message.id,result:{action:'cancel'}});
     else write({jsonrpc:'2.0',id:message.id,error:{code:-32601,message:'Not supported by isolated acceptance client'}});
    }else if(message.method==='session/update'&&notes.length<512)notes.push(message.params);
    continue;
   }
   const entry=pending.get(message.id);if(!entry)continue;pending.delete(message.id);clearTimeout(entry.timer);
   if(message.error)entry.reject(Error(`ACP ${message.error.code}: ${message.error.message}`));else entry.resolve(message.result);
  }
 });
 const request=(method,params,timeout=60_000)=>new Promise((resolve,reject)=>{
  if(closed||child.stdin.destroyed){reject(Error('adapter is no longer connected'));return;}
  const id=++nextId;result.methods.push(method);
  const timer=setTimeout(()=>{pending.delete(id);reject(Error(`${method} receipt timed out`));},timeout);
  pending.set(id,{resolve,reject,timer});write({jsonrpc:'2.0',id,method,params});
 });
 try{
  console.log(JSON.stringify({adapter:spec.label,phase:'initialize'}));
  const hello=await request('initialize',{protocolVersion:1,clientCapabilities:{},clientInfo:{name:'khor-isolated-acp-acceptance',version:'1'}});
  result.agentInfo=hello.agentInfo;result.capabilities=hello.agentCapabilities;
  if(spec.expectedVersion)assert.equal(hello.agentInfo?.version,spec.expectedVersion,'adapter version must match the tested source');
  console.log(JSON.stringify({adapter:spec.label,phase:'new isolated session'}));
  const opened=await request('session/new',{cwd:dir,mcpServers:[]});
  assert.equal(typeof opened.sessionId,'string');result.sessionId=opened.sessionId;result.initialSettings={configOptions:opened.configOptions,models:opened.models,modes:opened.modes};
  const deadline=Date.now()+30_000;
  while(!notes.some(note=>note.sessionId===opened.sessionId&&note.update?.sessionUpdate==='available_commands_update')){
   assert(Date.now()<deadline,'adapter did not publish commands');await delay(100);
  }
  result.commands=notes.filter(note=>note.sessionId===opened.sessionId&&note.update?.sessionUpdate==='available_commands_update').at(-1).update.availableCommands;
  assert(Array.isArray(result.commands));
  const announced=spec.skillPrefix+skill;
  assert(result.commands.some(command=>command.name===announced),'the adapter must discover the isolated skill');
  const parsed=agentCommands(result.commands),invocation=announced.startsWith('$')?announced:`/${announced}`;
  assert.equal(agentCommandText(announced),invocation);
  assert(matchingAgentCommands(parsed,invocation).some(command=>command.name===announced),'the production parser must retain the real skill announcement');
  assert.equal(completeAgentCommand(invocation,announced)?.text,invocation+' ');
  result.clientPublicationVerified=true;
  const option=opened.configOptions?.find(option=>option.type==='select'&&typeof option.currentValue==='string');
  if(option){
   const settings=await request('session/set_config_option',{sessionId:opened.sessionId,configId:option.id,value:option.currentValue});
   assert(Array.isArray(settings.configOptions),'configuration receipt must contain the whole option list');
   result.settingReceipt={configId:option.id,value:option.currentValue,configOptions:settings.configOptions};
  }
  console.log(JSON.stringify({adapter:spec.label,phase:'commands received',count:result.commands.length,isolatedSkill:true}));
  if(process.env.ACP_LIVE_PROMPT==='1'){
   result.invocation=invocation;const before=notes.length;
   result.promptReceipt=await request('session/prompt',{sessionId:opened.sessionId,prompt:[{type:'text',text:`${invocation} Return only KHOR_ACP_VERIFIED. Do not use tools or change files.`}]},90_000);
   const reply=notes.slice(before).filter(note=>note.sessionId===opened.sessionId&&note.update?.sessionUpdate==='agent_message_chunk').map(note=>note.update.content?.text??'').join('');
   result.replyVerified=reply.includes('KHOR_ACP_VERIFIED');result.replyCharacters=reply.length;
   assert(result.replyVerified,'the isolated invocation must return its verification token');
  }
  result.ok=true;
 }catch(error){result.error=String(error);}
 finally{
  const caps=result.capabilities?.sessionCapabilities??{};
  if(result.sessionId)for(const method of ['close','delete']){
   if(!caps[method]||typeof caps[method]!=='object')continue;
   try{result[method+'Receipt']=await request('session/'+method,{sessionId:result.sessionId});}
   catch(error){result.ok=false;(result.cleanupErrors??=[]).push({method,error:String(error)});}
  }
  child.stdin.end();await Promise.race([new Promise(resolve=>child.once('exit',resolve)),delay(2000)]);
  try{if(process.platform==='win32')child.kill('SIGTERM');else process.kill(-child.pid,'SIGTERM');}catch{}
  await delay(500);
  try{if(process.platform==='win32'){if(!closed)child.kill('SIGKILL');}else process.kill(-child.pid,'SIGKILL');}catch{}
  rejectPending(Error('acceptance client closed'));result.exitCode=exitCode;
  await fs.writeFile(path.join(dir,'adapter-stderr.log'),stderr,{mode:0o600});
  await fs.writeFile(path.join(dir,'receipt.json'),JSON.stringify(result,null,2)+'\n',{mode:0o600});
 }
 results.push(result);
 console.log(JSON.stringify({adapter:spec.label,ok:result.ok,commands:result.commands.length,isolatedSkill:result.commands.some(command=>command.name===spec.skillPrefix+skill),replyVerified:result.replyVerified,error:result.error}));
 await fs.writeFile(path.join(out,'live-results.json'),JSON.stringify(results,null,2)+'\n',{mode:0o600});
}
if(results.some(result=>!result.ok))process.exitCode=1;
