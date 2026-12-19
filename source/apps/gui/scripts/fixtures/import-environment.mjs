// Only the vendor side of the boundary is synthetic. No Khor catalog, session
// rows, cache entries, bindings or browser API responses are seeded here.
import {mkdirSync, writeFileSync,readFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import {execFileSync} from 'node:child_process';
import {zstdCompressSync} from 'node:zlib';

const lines = (...entries) => Buffer.from(entries.map(entry => JSON.stringify(entry)+'\n').join(''));

export function installSources(home, profile) {
  const files = new Map();
  const save = (path, bytes) => {
    const file = join(home, path);
    mkdirSync(dirname(file), {recursive:true});
    writeFileSync(file, bytes, {mode:0o400});
    files.set(file, bytes);
  };
  const cwd = join(home, '项目 with spaces');
  mkdirSync(cwd);
  const codex = '12345678-1234-7234-8234-123456789abc';
  const claude = '22345678-1234-4234-8234-123456789abc';
  const dsh = 'session-desktop-12345678';
  const cold = profile === 'desktop';
  const custom = profile === 'custom' || profile === 'faults';
  const rows = [];
  if (profile !== 'empty' && !custom) {
    const text = cold ? 'Codex 压缩归档中的正文' : 'Codex CLI history body';
    const header = lines({type:'session_meta',payload:{id:codex,cwd}});
    const message = lines({type:'event_msg',payload:{type:'agent_message',message:text}});
    const file = '.codex/sessions/2026/12/12/rollout-2026-12-12T10-00-00-'+codex+'.jsonl';
    save(file+(cold ? '.zst' : ''), Buffer.concat(cold ?
      [zstdCompressSync(header), zstdCompressSync(message)] : [header,message]));
    save('.codex/session_index.jsonl', lines({id:codex,thread_name:'Codex notes',updated_at:'2026-12-12T10:00:00Z'}));
    rows.push({id:codex, agent:'codex-acp', text});
  }
  if (cold) {
    const text = 'Claude desktop user message';
    save('.claude/projects/private/'+claude+'.jsonl', lines(
      {type:'user',sessionId:claude,cwd,message:{role:'user',content:text}},
      {type:'ai-title',aiTitle:'Claude notes'}));
    const body = 'DeepSeek Harness stored message';
    save('.dsh/sessions/private/'+dsh+'/session.v4.jsonl.zstd', zstdCompressSync(lines(
      {type:'session',version:4,id:dsh,createdAt:1797033600000,cwd},
      {type:'session/title',data:{title:'DSH notes',source:{kind:'provider'}}},
      {type:'user/message',data:{content:[{type:'text',text:body}]}})));
    rows.push({id:claude,agent:'claude-acp',text},{id:dsh,agent:'dsh',text:body});
  }
  let writableProgram,writableCommand;
  if(profile==='writable'){
    for(const [id,text]of [['32345678-1234-7234-8234-123456789abc','Second original context'],['42345678-1234-7234-8234-123456789abc','Third original context']]){
      save('.codex/sessions/2026/12/12/rollout-2026-12-12T10-00-00-'+id+'.jsonl',lines(
        {type:'session_meta',payload:{id,cwd}},
        {type:'event_msg',payload:{type:'agent_message',message:text}}));
      rows.push({id,agent:'codex-acp',text});
    }
    const locks=join(home,'.codex/thread-writer-locks');mkdirSync(locks,{recursive:true});writeFileSync(join(locks,'.coordination.lock'),'');
    const python=execFileSync(process.env.KHOR_TEST_PYTHON??(process.platform==='win32'?'python':'python3'),['-c','import sys; print(sys.executable)'],{encoding:'utf8'}).trim();
    const source=readFileSync(new URL('./import-codex-server.py',import.meta.url),'utf8'),bin=join(home,'bin');mkdirSync(bin,{recursive:true});
    const script=join(bin,'codex.py');writeFileSync(script,source);writableCommand={command:python,args:[script]};
    writableProgram=join(bin,process.platform==='win32'?'codex.cmd':'codex');
    writeFileSync(writableProgram,process.platform==='win32'?'@"'+python+'" "%~dp0codex.py" %*\r\n':'#!'+python+'\n'+source,{mode:0o700});
  }
  // Windows npm shims can be installed after Khor's PATH was captured.
  // Exercise that lookup too, leaving this directory off both PATHs.
  const windows = process.platform==='win32';
  const tools = join(home,windows?'AppData/Roaming/npm':'bin');
  const executable = (name, source) => {
    if (!windows) {
      writeFileSync(join(tools,name), '#!'+process.execPath+'\n'+source, {mode:0o700});
      return;
    }
    mkdirSync(tools,{recursive:true});
    writeFileSync(join(tools,name+'.cjs'),source);
    writeFileSync(join(tools,name+'.cmd'),'@"'+process.execPath+'" "%~dp0'+name+'.cjs" %*\r\n');
  };
  if (profile === 'cli' || profile === 'adapters') {
    executable('codex', "if(process.argv.includes('--version')){console.log('codex-cli 0.0-fixture');process.exit(0);}require('node:fs').writeFileSync(process.env.HOME+'/unexpected-cli','called');process.exit(1);");
  }
  if (profile === 'adapters' || custom) {
    // A real stdio handshake with three capabilities: list + native fallback,
    // list + read, and list only. A provider without read must never receive it.
    const providers = custom
      ? [['unlisted-tool','opaque-session','Custom history']]
      : [['npx',codex,'Codex notes'],['gemini','foreign-1','ACP notes'],['opencode','limited-1','List only']];
    for (const [name, id, title] of providers) {
      executable(name, `
const fs = require('node:fs');
const home = process.env.HOME;
const agent = ${JSON.stringify(name)}, id = ${JSON.stringify(id)}, cwd = ${JSON.stringify(cwd)};
const args = process.argv.slice(2);
const canRead = agent==='gemini' || agent==='unlisted-tool';
const send = value => console.log(JSON.stringify({jsonrpc:'2.0', ...value}));
require('node:readline').createInterface({input:process.stdin}).on('line', line => {
  const {id:request,method,params} = JSON.parse(line);
  if (request === undefined) return;
  fs.appendFileSync(home+'/methods.jsonl', JSON.stringify({agent,method,args,params})+'\\n');
  const fault = fs.existsSync(home+'/fault') ? fs.readFileSync(home+'/fault','utf8') : '';
  const replay = () => {
    if (params.replayFrom.type==='start') send({method:'session/update',params:{sessionId:id,update:{sessionUpdate:'agent_message_chunk',
      content:{type:'text',text:'ACP streamed history message'}}}});
    send({id:request,result:{cursorId:'end'}});
  };
  if (method==='_session/read' && canRead && params.sessionId===id && fault==='read-hold') {
    fs.writeFileSync(home+'/read-held','ready');
    const timer = setInterval(()=>{
      if (fs.existsSync(home+'/fault') && fs.readFileSync(home+'/fault','utf8')==='read-hold') return;
      clearInterval(timer);replay();
    },20);
    return;
  }
  if (method==='session/list' && fault.startsWith('list-') || method==='_session/read' && fault.startsWith('read-')) {
    if (fault.endsWith('disconnect')) process.exit(19);
    send({id:request,error:{code:fault.endsWith('login')?-32000:-32603,message:'fixture '+fault}});
    return;
  }
  if (method==='initialize') {
    send({id:request,result:{protocolVersion:1,agentCapabilities:{sessionCapabilities:{list:{}}},
      agentInfo:{name:agent,version:'1.0.0'},authMethods:[{id:'fixture-login',name:'Fixture login'}],
      ...(canRead?{_meta:{sessionRead:{supported:true}}}:{})}});
  } else if (method==='session/list') {
    send({id:request,result:{sessions:[{sessionId:id,title:${JSON.stringify(title)},cwd}]}});
  } else if (method==='_session/read' && canRead && params.sessionId===id) {
    replay();
  } else send({id:request,error:{code:-32601,message:'Unexpected operation'}});
});`);
    }
    rows.push(custom
      ? {id:'opaque-session',agent:'custom-work',text:'ACP streamed history message'}
      : {id:'foreign-1',agent:'gemini',text:'ACP streamed history message'});
  }
  return {files,rows,writableProgram,writableCommand,customCommand:join(tools,windows?'unlisted-tool.cmd':'unlisted-tool')};
}
