// Real update window bridge with controlled native replies; no app or IPC starts.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { stripTypeScriptTypes } from 'node:module';
import { RestartChecklist } from '../src/lib/restart-checklist.ts';
const legacy=process.argv.includes('--legacy');
let source=legacy?execFileSync('git',['show','48b46374e:apps/gui/src/lib/update-lifecycle.ts'],{encoding:'utf8'}):readFileSync(new URL('../src/lib/update-lifecycle.ts',import.meta.url),'utf8');
source=stripTypeScriptTypes(source.replace(/^import .*;\n/gm,''));
const deferred=()=>{let resolve,reject;const promise=new Promise((yes,no)=>{resolve=yes;reject=no;});return {promise,resolve,reject};};
const events=new Map(),replies=[],checklist=new RestartChecklist();
globalThis.__updateFixture={inApp:true,appUpdateUiReady:async()=>{},updateReadiness:checklist,
  replyToUpdatePreparation:(nonce,blocked)=>{const d=deferred();replies.push({...d,nonce,blocked});return d.promise;},
  listenNativeEvent:(name,run)=>{events.set(name,run);return()=>events.delete(name);},
};
const {followUpdatePreparation}=await import('data:text/javascript;base64,'+Buffer.from('const {inApp,appUpdateUiReady,replyToUpdatePreparation,listenNativeEvent,updateReadiness}=globalThis.__updateFixture;\n'+source).toString('base64'));
const saved={window:globalThis.window,document:globalThis.document};
globalThis.window=new EventTarget();globalThis.document=Object.assign(new EventTarget(),{documentElement:{inert:false}});
const results=[];
async function check(name,run){let stop;try{stop=followUpdatePreparation();await run(stop);results.push({name,pass:true});}catch(error){results.push({name,pass:false,error:String(error)});}finally{stop?.();assert.equal(events.size,0);document.documentElement.inert=false;}}
try{
  await check('late failed reply cannot release a newer preparation',async()=>{
    const old=events.get('app-update:prepare')({nonce:'old',automatic:false});assert.equal(document.documentElement.inert,true);
    events.get('app-update:resume')('old');assert.equal(document.documentElement.inert,false);
    const current=events.get('app-update:prepare')({nonce:'current',automatic:false});
    replies.find(r=>r.nonce==='old').reject(Error('late transport refusal'));await old;
    assert.equal(document.documentElement.inert,true,'old failure must not unlock the new update transaction');
    replies.find(r=>r.nonce==='current').resolve();await current;events.get('app-update:resume')('current');assert.equal(document.documentElement.inert,false);
  });
  await check('blockers retain reason and matching resume allows retry',async()=>{
    const block=checklist.register(()=> 'unsaved-files');const first=events.get('app-update:prepare')({nonce:'blocked',automatic:false});
    assert.deepEqual(replies.at(-1).blocked,['unsaved-files']);assert.equal(document.documentElement.inert,false);replies.at(-1).resolve();await first;
    events.get('app-update:resume')('unrelated');assert.equal(document.documentElement.inert,false);
    events.get('app-update:resume')('blocked');block();const retry=events.get('app-update:prepare')({nonce:'retry',automatic:false});assert.deepEqual(replies.at(-1).blocked,[]);assert.equal(document.documentElement.inert,true);replies.at(-1).resolve();await retry;
    events.get('app-update:resume')('retry');assert.equal(document.documentElement.inert,false);
  });
  await check('cleanup restores prior inert state and unregisters bridge',async stop=>{
    document.documentElement.inert=true;const pending=events.get('app-update:prepare')({nonce:'cleanup',automatic:false});replies.at(-1).resolve();await pending;stop();assert.equal(document.documentElement.inert,true);assert.equal(events.size,0);
  });
}finally{globalThis.window=saved.window;globalThis.document=saved.document;delete globalThis.__updateFixture;}
console.log(JSON.stringify({mode:legacy?'legacy 48b46374e':'production',results},null,2));if(results.some(r=>!r.pass))process.exitCode=1;
