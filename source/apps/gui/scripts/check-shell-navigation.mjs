// Execute the production admission controller. App/native layout remains a
// separate integration gate; these checks deterministically release lookups.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { stripTypeScriptTypes } from 'node:module';
import { ShellNavigation } from '../src/lib/shell-navigation.ts';
const results=[];
for(const [name,run] of [
 ['late lookup cannot reclaim a newly opened page',()=>{const seen=[];const n=new ShellNavigation(()=>null);const old=n.defer();n.request(()=>seen.push('settings'));old(()=>seen.push('old-file'));assert.deepEqual(seen,['settings']);}],
 ['latest asynchronous command wins regardless of response order',()=>{const seen=[];const n=new ShellNavigation(()=>null);const first=n.defer(),second=n.defer();first(()=>seen.push('first'));second(()=>seen.push('second'));assert.deepEqual(seen,['second']);}],
 ['deferred command checks current editor before any side effect',()=>{const seen=[];let guard=null,approve;const n=new ShellNavigation(()=>guard);const file=n.defer();guard=commit=>approve=commit;file(()=>seen.push('file-and-tab'));assert.deepEqual(seen,[]);approve();approve();assert.deepEqual(seen,['file-and-tab']);}],
 ['cancelled navigation preserves page and invalidates old lookups',()=>{const seen=[];let approve;const n=new ShellNavigation(()=>commit=>approve=commit);const old=n.defer();n.request(()=>seen.push('cancelled'));old(()=>seen.push('old-file'));assert.deepEqual(seen,[]);n.request(()=>seen.push('new'));approve();assert.deepEqual(seen,['new']);}],
 ['stale approvals cannot execute newer transactions twice',()=>{const seen=[],approvals=[];const n=new ShellNavigation(()=>commit=>approvals.push(commit));n.request(()=>seen.push('first'));n.request(()=>seen.push('second'));approvals[0]();approvals[1]();approvals[1]();assert.deepEqual(seen,['second']);}],
 ['unmount invalidates delayed work and reactivation keeps old work invalid',()=>{const seen=[];const n=new ShellNavigation(()=>null);const old=n.defer();n.dispose();old(()=>seen.push('old'));n.activate();old(()=>seen.push('old'));n.request(()=>seen.push('current'));assert.deepEqual(seen,['current']);}],
]){try{run();results.push({name,pass:true});}catch(error){results.push({name,pass:false,error:String(error)});}}
const legacy=process.argv.includes('--legacy');
const app=legacy?execFileSync('git',['show','48b46374e:apps/gui/src/App.tsx'],{encoding:'utf8'}):readFileSync(new URL('../src/App.tsx',import.meta.url),'utf8');
for(const target of ['openPathMain','showFile']){
 const name='actual App '+target+' cannot navigate after newer intent';
 try{
  const seen=[];let resolve;const lookup=new Promise(yes=>resolve=yes);const n=new ShellNavigation(()=>null);
  const boundary=target==='openPathMain'?'  openPathRef.current':'  /** **Where the session is**';
  const start=app.indexOf('  const '+target),end=app.indexOf(boundary,start);assert(start>=0&&end>start);
  const code=stripTypeScriptTypes(app.slice(start,end).replace(': ShowFile',''));
  const values={devices:[{id:'device',name:'machine'}],selectedDevice:'device',fetchWorkspaces:()=>lookup,holding:()=>null,
   requestNavigation:n.request,deferNavigation:n.defer,openDirMain:()=>{},setMorePage:()=>{},setLanding:value=>seen.push(value),setOpenWs:()=>{},setReveal:()=>{},setScreen:()=>{},setMachineBody:()=>{},bodyNext:{current:null},setSelectedDevice:()=>{},setFileStart:()=>{}};
  const run=Function(...Object.keys(values),code+';return '+target)(...Object.values(values));
  run('machine','/synthetic/file.ts',false,null);n.request(()=>seen.push('settings'));resolve([]);
  for(let i=0;i<10;i++)await Promise.resolve();assert.deepEqual(seen,['settings']);results.push({name,pass:true});
 }catch(error){results.push({name,pass:false,error:String(error)});}
}
console.log(JSON.stringify({mode:legacy?'baseline App 48b46374e':'production',results},null,2));if(results.some(r=>!r.pass))process.exitCode=1;
