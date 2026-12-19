// Same idle native target, actual off/observe/export/off phases. No threshold,
// UI/clock substitution or invented process counters.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {installGlisseObserver} from './glisse-comparison.mjs';
import {installedPage,startCapture} from './sampler.mjs';
const keys=new Set(['guiCpuSeconds','treeCpuSeconds','rssBytes','treeRssBytes','workingSetBytes','privateBytes']);
async function counters(read){if(!read)return null;const value=await read();assert(value&&Object.entries(value).every(([key,number])=>keys.has(key)&&Number.isFinite(number)&&number>=0),'process hook must return anonymous numeric counters only');return value;}

export async function sampleGlisseObserverCost(page,{out,build,verifyNativeTarget,observerScript,observerSha256,seconds=20,resources}){
 assert(verifyNativeTarget&&seconds>=10&&seconds<=600);await mkdir(out,{recursive:true});
 const native=await verifyNativeTarget(page);await installGlisseObserver(page,observerScript,observerSha256);const context=await installedPage(page,build),phases=[];
 const origin=await page.evaluate(()=>performance.timeOrigin);
 try{
  for(const mode of ['off-before','observe','export','off-after']){
   assert.deepEqual(await verifyNativeTarget(page),native);
   const resourceBefore=await counters(resources),startedUtcMs=Date.now(),began=performance.now();let capture,trace;
   let initial;
   if(mode==='export')capture=await startCapture(page);else initial=await page.evaluate(mode=>mode==='observe'?window.__khorPerformance.start():window.__khorPerformance.stop(),mode);
   const startedAt=await page.evaluate(()=>performance.now());
   await delay(seconds*1000);
   const endedAt=await page.evaluate(()=>performance.now());
   if(capture)trace=await capture.stop();else trace=await page.evaluate(mode=>mode==='observe'?window.__khorPerformance.stop():window.__khorPerformance.snapshot(),mode);
   const resourceAfter=await counters(resources),durationMs=performance.now()-began;
   assert.equal(await page.evaluate(()=>performance.timeOrigin),origin,'document changed during the observer cost contrast');
   const events=trace.samples.filter(sample=>sample.at>=startedAt&&sample.at<=endedAt),stages={};
   for(const sample of events){assert(/^[a-z_.-]+$/.test(sample.stage));stages[sample.stage]=(stages[sample.stage]??0)+1;}
   const cpuPercentOfCore={};
   for(const key of ['guiCpuSeconds','treeCpuSeconds'])if(resourceBefore?.[key]!==undefined&&resourceAfter?.[key]!==undefined){assert(resourceAfter[key]>=resourceBefore[key],'process CPU generation changed');cpuPercentOfCore[key]=(resourceAfter[key]-resourceBefore[key])/(durationMs/1000)*100;}
   const written=Number.isSafeInteger(trace.cursor)&&Number.isSafeInteger(initial?.cursor)?trace.cursor-initial.cursor:null;
   phases.push({mode,startedUtcMs,durationMs,rendererElapsedMs:endedAt-startedAt,resourceBefore,resourceAfter,cpuPercentOfCore,collections:capture?.collections??0,events:events.length,stages,ringLimit:trace.limit,written,droppedEvents:written===null?null:Math.max(0,written-trace.samples.length)});
   await writeFile(join(out,'glisse-observer-cost.json'),JSON.stringify({schema:1,build,context,native,observerSha256,processCountersMeasured:!!resources,phases,scope:'idle observation overhead only; no S5 performance pass'},null,2));
  }
 }finally{await page.evaluate(()=>window.__khorPerformance?.stop()).catch(()=>{});}
 assert.deepEqual(await verifyNativeTarget(page),native);
 return{processCountersMeasured:!!resources,phases};
}
