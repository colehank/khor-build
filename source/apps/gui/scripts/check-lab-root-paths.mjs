// The finite Lab tree can be reached from each target's real root syntax.
import assert from 'node:assert/strict';
import {build} from 'esbuild';
import {fileURLToPath} from 'node:url';
const entry=fileURLToPath(new URL('../dev/lab/navigation.ts',import.meta.url));
const built=await build({entryPoints:[entry],bundle:true,platform:'node',format:'esm',write:false});
const {navigationFixture}=await import('data:text/javascript;base64,'+Buffer.from(built.outputFiles[0].text).toString('base64'));
const cases=[['local',true,'macos','/',['preview']],['linux',false,'linux','/',['home','lab','projects']],['mac',false,'macos','/',['Users','lab','projects']],['windows',false,'windows','C:/',['Users','lab','projects']],['ios',false,'ios','/',['var','mobile','Documents','Lab']],['android',false,'android','/',['storage','emulated','0','Documents','Lab']]];
const devices=cases.map(([name,me,system])=>({id:name,name,shown:name,me,vitals:{vitals:{system}}})),results=[];
for(const [name,,system,root,children]of cases){
 try{
  const fixture=navigationFixture(devices,'http://fixture.test',false),ls=path=>fixture.request('ls',{machine:name,path});
  let path=root;
  for(const child of children){const listing=ls(path);assert.equal(listing.path,path,'root separator stays intact');assert.deepEqual(listing.entries.map(e=>[e.name,e.dir]),[[child,true]],'only the known next directory is offered');path+=(path.endsWith('/')?'':'/')+child;}
  assert(ls(path+'/').entries.some(entry=>entry.name==='project'&&entry.dir),'ancestors reach the existing generated tree');assert.equal(ls('').path,path,'empty still means the target home');
  assert.throws(()=>ls(root+'not-in-the-fixture'),/outside|No fixture/,'unknown paths do not become invented directories');
  assert.throws(()=>fixture.request('read_text',{machine:name,path:root+'not-in-the-fixture'}));
  assert.throws(()=>fixture.request('mkdir',{machine:name,path:root+'must-not-create'}),'root browsing does not grant fixture writes outside its generated tree');
  results.push({machine:name,system,root,ok:true});
 }catch(error){results.push({machine:name,system,root,ok:false,error:error.message});}
}
console.log(JSON.stringify(results));if(results.some(row=>!row.ok))process.exitCode=1;
