import assert from 'node:assert/strict';
import {build} from 'esbuild';
const bundled=await build({entryPoints:['src/lib/session-import.ts'],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent'});
const {importAction,importRows,importWorkspaces,importAgentChoices}=await import('data:text/javascript;base64,'+Buffer.from(bundled.outputFiles[0].text).toString('base64'));
const row={agent:'codex-acp',native_id:'full/id',title:'Title',cwd:'/a/project',updated_at:null,intent:null,reason:null};
const agent={agent:'codex-acp',read:true};
assert.equal(importAction({...row,intent:'import'},agent),'import','a resumable history does not silently become read-only');
assert.equal(importAction({...row,intent:'fork',execution:'live'},agent),'observe','watch an external writer; never silently fork it');
assert.equal(importAction({...row,intent:'import',execution:'live'},agent),'observe','positive writer evidence wins over a conflicting old intent');
assert.equal(importAction({...row,existing_id:'observe/already'},agent),'open','existing full identity opens without a duplicate admission');
assert.equal(importAction(row,agent),'observe','unknown owner is read-only');
assert.equal(importAction(row,{...agent,read:false}),'unavailable');
const rows=[{...row,native_id:'old',updated_at:'2026-11-01T00:00:00Z'},{...row,native_id:'new',cwd:'/b/project',updated_at:'2026-12-01T00:00:00Z'},row];
assert.deepEqual(importRows(rows,'','').map(r=>r.native_id),['new','old','full/id']);
assert.equal(importRows(rows,'','/a/project').length,2);
assert.deepEqual(importRows(rows,'codex-acp','','/b').map(r=>r.native_id),['new']);
assert.equal(importWorkspaces(rows).length,2,'identical directory basenames stay separate full paths');
assert.equal(importWorkspaces(rows)[0].cwd,'/b/project','workspaces sort by their latest session');
const choices=importAgentChoices({agents:[{agent:'codex-acp',at_ms:null},{agent:'claude-acp',at_ms:null},{agent:'custom',at_ms:null}]},
 {agents:[{id:'codex',registry:'codex-acp',program:'/bin/codex',road:'registry-acp'},{id:'claude',registry:'claude-acp',program:null,road:null}]});
assert.deepEqual(choices.map(a=>a.agent),['codex-acp','custom'],'uninstalled defaults are not confused with installed/custom sources');
console.log('Session import: source identity, read/control routing, recent order, exact workspace groups and installed agent choices passed');

// Exercise the real discovery transport owner. Two UI consumers must not
// launch two listing adapters; another machine remains an independent source.
const requests=[],events=[];
globalThis.window={dispatchEvent:event=>events.push(event.detail)};
globalThis.__importRequest=(home,action)=>new Promise((resolve,reject)=>requests.push({home,action,resolve,reject}));
const transport=await build({entryPoints:['src/lib/session-import-source.ts'],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent',plugins:[{name:'isolated-import-transport',setup(build){
 build.onResolve({filter:/^@\/api$/},()=>({path:'api',namespace:'fixture'}));
 build.onResolve({filter:/^@\/gen\/catalog$/},()=>({path:'words',namespace:'fixture'}));
 build.onLoad({filter:/.*/,namespace:'fixture'},args=>({contents:args.path==='api'?'export const sessionImport=(home,action)=>globalThis.__importRequest(home,action);':'export const gui={import_source_changed:"source changed"};',loader:'js'}));
}}]});
const {refreshImportCatalog,readImportCatalog}=await import('data:text/javascript;base64,'+Buffer.from(transport.outputFiles[0].text).toString('base64'));
const first=refreshImportCatalog('A','opaque'),joined=refreshImportCatalog('A','opaque'),other=refreshImportCatalog('B','opaque');
assert.equal(first,joined);assert.equal(requests.length,2);
requests[0].resolve({kind:'catalog',value:{home:'A',rows:[]}});requests[1].resolve({kind:'catalog',value:{home:'B',rows:[]}});
await Promise.all([first,other]);assert.deepEqual(events.map(event=>event.home),['A','B']);
const bad=refreshImportCatalog('A','opaque');requests[2].resolve({kind:'catalog',value:{home:'B',rows:[]}});await assert.rejects(bad,/source changed/);assert.equal(events.length,2);
const retry=readImportCatalog('A');requests[3].reject(new Error('offline'));await assert.rejects(retry,/offline/);
console.log('Session import transport: per-source coalescing, identity validation, publication and failed-read feedback passed');
