// Real installed histories. Each shape runs even when a previous one missed
// a threshold. Preserve the failure in the suite and export only numeric facts.
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {openRow} from './reading-matrix.mjs';
import {checkInstalledReadingPath} from './reading-performance.mjs';
import {waitRailLayout} from './rail-layout.mjs';

const viewport=page=>page.locator('[data-chat-scroll]:visible').first();
const offset=view=>view.evaluate(node=>node.scrollTop);
async function settle(page){
 await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>resolve()))));
}
async function prepareViewport(page,source,out){
 await openRow(page,source,source.legacyId);
 const view=viewport(page);
 await view.locator('[data-history-row][data-history-entry]').first().waitFor();
 await view.getByText('RC44 '+source.shape+' paragraph '+(source.turns-1)+'.',{exact:false}).first().waitFor();
 if(source.shape==='tools')await view.locator('[data-history-tool-directory],[data-chat-activity-count]').first().waitFor();
 await page.evaluate(()=>document.fonts.ready);
 let phaseCode=0;
 const stable=async()=>{const layout=await waitRailLayout(page,{out,name:'loaded-'+source.shape,phaseCode:++phaseCode});await layout.finish();};
 await stable();
 await view.hover();
 if(source.shape!=='long'){
  // These two small, frozen fixtures fit the retained history window. Walk
  // their actual source before sampling: a nearby older tool page can add
  // height and correctly compensate scrollTop during an otherwise tiny pan.
  const first=view.getByText('RC44 '+source.provider+' '+source.shape+' prompt 0 REVISION_A',{exact:true}).first();
  for(let attempt=0;!await first.isVisible()&&attempt<source.turns+2;attempt++){
   await page.mouse.wheel(0,-Math.max(480,await view.evaluate(node=>node.clientHeight*2)));
   await stable();
  }
  assert(await first.isVisible(),'loaded fixture did not preload its first source turn');
  await page.mouse.wheel(0,await view.evaluate(node=>node.scrollHeight));
  await stable();
  await view.getByText('RC44 '+source.shape+' paragraph '+(source.turns-1)+'.',{exact:false}).first().waitFor();
 }
 await page.mouse.wheel(0,-360);
 await stable();
 const spare=await view.evaluate(node=>Math.min(node.scrollTop,node.scrollHeight-node.clientHeight-node.scrollTop));
 assert(spare>=180,'no usable loaded range around the sample');
 if(source.shape==='long'){
  // Large replies need only the loaded interior, not an entire source scan.
  // Six viewports is the production prefetch cap; reserve the full 150px
  // measured pan as well so its reverse cannot admit another older page.
  assert(await view.evaluate(node=>node.scrollTop>node.clientHeight*6+150),'loaded range is inside the older prefetch boundary');
 }
}

async function exercise(page){
 const view=viewport(page),start=await offset(view);
 const height=await view.evaluate(node=>node.scrollHeight);
 for(const direction of [1,-1]){
  for(let step=0;step<3;step++){await page.mouse.wheel(0,direction*50);await delay(100);}
  await delay(250);
  if(direction===1)assert((await offset(view))-start>=100,'wheel input did not move the history');
 }
 assert(Math.abs((await offset(view))-start)<=1,'history did not return to its original offset');
 assert.equal(await view.evaluate(node=>node.scrollHeight),height,'loaded history window height changed during measurement');
}

export async function checkLoadedPaths(page,{manifest,out,build}){
 assert(manifest.homeId&&manifest.legacyPrepared);
 assert.deepEqual(manifest.sources.map(source=>source.shape),['short','long','tools']);
 const outcomes=[];
 for(const source of manifest.sources){
  assert(source.legacyId&&source.role==='legacy'&&source.provider==='codex');
  if(source.shape==='long')assert(source.decodedBytes>16*1024*1024);
  const result={stage:0,completed:0,passed:false};
  outcomes.push(result);
  try{
   await checkInstalledReadingPath(page,{
    out,build,isolatedHomeId:manifest.homeId,name:'reading-'+source.shape,kind:'loaded',repetitions:30,
    open:async(page,{iteration})=>{
     if(iteration===0){result.stage=1;await prepareViewport(page,source,out);}
     result.stage=2;
    },
    settle,exercise,
    verify:()=>{result.completed++;result.stage=result.completed===30?3:2;},
   });
   result.passed=true;
  }catch(error){
   result.failureLine=Number(String(error.stack).match(/reading-(?:paths|metrics|performance)\.mjs:(\d+):/)?.[1]??0);
   result.timeout=error.name==='TimeoutError';
  }
  await writeFile(join(out,'reading-paths.json'),JSON.stringify(outcomes));
 }
 assert(outcomes.every(result=>result.passed),'an installed reading path failed');
}
