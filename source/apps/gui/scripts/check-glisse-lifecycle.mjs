import assert from 'node:assert/strict';
import {mkdtemp,rm,readFile} from 'node:fs/promises';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {connect} from 'node:net';
import {once} from 'node:events';
import {serveFixtures,captureSpecials} from './installed-gui/glisse-driver.mjs';
import {glisseStages} from './installed-gui/glisse-stages.mjs';
const dir=await mkdtemp(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-glisse-lifecycle-'));
let server,socket;
try{
 server=await serveFixtures(dir);const address=new URL(server.origin);socket=connect(Number(address.port),'127.0.0.1');await once(socket,'connect');socket.write('GET /unfinished HTTP/1.1\r\nHost: local\r\n');
 socket.on('error',error=>assert.equal(error.code,'ECONNRESET','only the deliberate owned-socket reset is accepted'));
 const closed=new Promise(resolve=>socket.once('close',resolve)),began=performance.now();await server.close();await closed;assert(performance.now()-began<1500,'an unfinished owned request must not retain server.close');await server.close();
 const progress=await glisseStages(dir),first=Object.assign(Error('private fixture details must not export'),{code:'ERR_ASSERTION'});
 await assert.rejects(progress.run(12,()=>{throw first},{caseCode:2,groupCode:3,iteration:7}),error=>error===first);
 await assert.rejects(progress.run(15,()=>{throw Error('secondary private cleanup')},{cleanup:true}),/secondary/);await progress.flush();
 const evidence=JSON.parse(await readFile(join(dir,'glisse-progress.json'),'utf8'));assert.equal(evidence.firstFailure.stageCode,12);assert.equal(evidence.firstFailure.iteration,7);assert.equal(evidence.firstFailure.kindCode,2);assert(!JSON.stringify(evidence).includes('private'));
 const timed=await glisseStages(dir);await assert.rejects(timed.run(4,()=>new Promise(()=>{}),{timeoutMs:10}),error=>error.code==='ERR_GLISSE_STAGE_TIMEOUT');assert(timed.aborted);
 let resumed=false;await assert.rejects(timed.run(12,()=>{resumed=true}));assert.equal(resumed,false,'timeout cannot continue later group input');assert.equal(await timed.run(15,()=>42,{cleanup:true}),42,'capture cleanup still executes after timeout');await timed.flush();
 assert.equal(timed.snapshot().firstFailure.stageCode,4);assert.equal(timed.snapshot().firstFailure.kindCode,1);
 const originalWindow=globalThis.window;
 try{
  const snapshot={schema:1,units:'ms',timeOrigin:123,samples:[]};globalThis.window={__khorPerformance:{start:()=>snapshot,stop(){throw Error('second capture failure')}}};
  const page={evaluate:async(run,arg)=>run(arg)};
  // Skip only this unit's idle wait, never a renderer/native gate.
  await assert.rejects(captureSpecials(page,{out:dir,name:'unit-only',step:(code,work)=>code===16?undefined:work(),work:()=>{throw first}}),error=>error===first,'the actual special-input helper keeps the first interaction error');
  const special=await readFile(join(dir,'unit-only-special.json'),'utf8');assert(!special.includes('private'));assert.equal(JSON.parse(special).status,'failed');
 }finally{if(originalWindow===undefined)delete globalThis.window;else globalThis.window=originalWindow;}
 console.log('PASS real owned-socket shutdown, bounded stage failure, private numeric evidence, first-error retention and post-timeout cleanup (not native acceptance)');
}finally{socket?.destroy();await server?.close();await rm(dir,{recursive:true,force:true});}
