// Validates the hermetic vendor double only; the Rust/UI boundary has its own check.
import {installSources} from './fixtures/import-environment.mjs';
import {mkdtempSync,mkdirSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {spawn} from 'node:child_process';
import {createInterface} from 'node:readline';
import {once} from 'node:events';
import assert from 'node:assert/strict';
const home=mkdtempSync(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-writable-fixture-'));
const actors=[];
try{
 mkdirSync(join(home,'bin'));
 const {rows,writableCommand,files}=installSources(home,'writable');
 const env={HOME:home,CODEX_HOME:join(home,'.codex'),...(process.platform==='win32'?{SystemRoot:process.env.SystemRoot,ComSpec:process.env.ComSpec}: {})};
 const actor=()=>{
  const child=spawn(writableCommand.command,[...writableCommand.args,'app-server'],{env,stdio:['pipe','pipe','inherit']});actors.push(child);
  const pending=new Map();let serial=0;
  createInterface({input:child.stdout}).on('line',line=>{const reply=JSON.parse(line),call=pending.get(reply.id);pending.delete(reply.id);if(reply.error)call?.reject(Error(reply.error.message));else call?.resolve(reply.result)});
  child.on('exit',()=>{for(const {reject}of pending.values())reject(Error('fixture exited'));pending.clear()});
  return{call(method,params={}){const id=++serial;return new Promise((resolve,reject)=>{pending.set(id,{resolve,reject});child.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n')})},async close(){const ended=once(child,'exit');child.stdin.end();await ended;}};
 };
 const first=actor(),second=actor();
 await first.call('initialize');await second.call('initialize');
 assert.equal((await first.call('account/read')).account.type,'apiKey');
 assert.equal((await first.call('thread/resume',{threadId:rows[0].id})).thread.id,rows[0].id);
 await assert.rejects(second.call('thread/resume',{threadId:rows[0].id}),/writer conflict/);
 await first.close();
 assert.equal((await second.call('thread/resume',{threadId:rows[0].id})).thread.id,rows[0].id);
 await second.close();
 for(const [file,bytes]of files)assert.deepEqual(readFileSync(file),bytes);
 console.log('PASS isolated Codex protocol double: original IDs, native lock conflict/release, auth fixture and unchanged history');
}finally{for(const child of actors)if(child.exitCode===null)child.kill();rmSync(home,{recursive:true,force:true});}
