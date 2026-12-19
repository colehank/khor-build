// Unified C on the actual App: browser frosting, no SVG/canvas refraction.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {chromium,webkit} from 'playwright-core';
const origin=process.env.LAB_ORIGIN??'http://127.0.0.1:24999';
assert(['localhost','127.0.0.1'].includes(new URL(origin).hostname),'Use an isolated frontend Lab');
const report=process.env.LAB_REPORT??'/Volumes/disk0/Khor/caches/tmp/glisse-native';
await mkdir(report,{recursive:true});
const results=[];
for(const [engine,driver]of [['chromium',chromium],['webkit',webkit]]){
 const browser=await driver.launch(engine==='chromium'?{channel:'chrome'}:{});
 try{for(const width of [390,1280])for(const theme of ['light','dark'])for(const scene of ['workspaces','codex']){
  const context=await browser.newContext({viewport:{width,height:844},deviceScaleFactor:width===390?3:1,isMobile:width===390,hasTouch:width===390,colorScheme:theme});
  try{
   const page=await context.newPage(),errors=[];page.on('pageerror',error=>errors.push(error.message));
   // An old diagnostic URL must not accidentally re-enable refraction in App.
   await page.goto(origin+`/app/?scene=${scene}&sample=previous&machines=60&theme=${theme}&refraction=on`);
   await page.locator(scene==='codex'?'[data-chat-input]:visible':'[data-ws-row]:visible').first().waitFor();
   assert(await page.evaluate(()=>'__KHOR_LAB__'in window));
   assert.equal(await page.locator('html').getAttribute('data-glisse-refraction'),'off','Every App surface uses native frosting, including mixed-content conversations');
   const measure=()=>page.evaluate(()=>{
    const glass=[...document.querySelectorAll('.lg-glass')].filter(el=>el.getBoundingClientRect().width&&getComputedStyle(el).visibility!=='hidden'&&!el.closest('[inert]'));
    return {canvas:document.querySelectorAll('.lg-drawn canvas,.lg-optic canvas').length,
     surfaces:glass.map(el=>{const s=getComputedStyle(el);return{filter:s.backdropFilter||s.webkitBackdropFilter,rim:el.hasAttribute('data-rim'),drawn:el.hasAttribute('data-drawn'),optic:el.hasAttribute('data-optic')}})};
   });
   const check=async()=>{const m=await measure();assert.equal(m.canvas,0,'No refraction drawing canvases');assert(m.surfaces.length,'Actual Glisse surfaces exist');assert(m.surfaces.every(x=>!x.drawn&&!x.optic&&!/url\(/.test(x.filter)),'No live-page displacement or repainted background');assert(m.surfaces.some(x=>x.rim&&/blur\(/.test(x.filter)),'Native blur and the existing rim remain');return m;};
   await page.waitForTimeout(250);await check();
   let draft;
   if(scene==='codex'){
    const field=page.locator('[data-chat-input]:visible');await field.fill('C 材质下保留的草稿\n第二行');draft=await field.elementHandle();
    await page.waitForFunction(()=>{const images=[...document.querySelectorAll('[data-chat-column] img')];return images.some(img=>img.complete&&img.naturalWidth)&&images.every(img=>img.complete)});
   }
   const port=page.locator(scene==='codex'?'[data-chat-scroll]:visible':'[data-glisse-scroll-edges]:visible').first();
   await port.evaluate(el=>{el.dispatchEvent(new WheelEvent('wheel',{deltaY:-500,bubbles:true}));el.scrollTop=Math.max(0,(el.scrollHeight-el.clientHeight)*.35)});
   await page.waitForTimeout(350);await check();
   // Portal menus inherit the root policy too; closing keeps the same draft.
   const trigger=page.locator('[aria-haspopup="menu"]:visible').first();
   let menu=false;
   if(await trigger.count()){
    await trigger.click();const popup=page.locator('[role="menu"]:visible').first();await popup.waitFor();menu=true;await check();await page.keyboard.press('Escape');await popup.waitFor({state:'hidden'});
   }
   if(draft){assert(await draft.evaluate(el=>el===document.querySelector('[data-chat-input]')));assert.equal(await page.locator('[data-chat-input]:visible').inputValue(),'C 材质下保留的草稿\n第二行');}
   const material=await check();assert.deepEqual(errors,[]);
   await page.screenshot({path:path.join(report,`${engine}-${width}-${theme}-${scene}.png`)});
   results.push({engine,width,theme,scene,menu,material,errors});console.log(`PASS native C ${engine} ${width} ${theme} ${scene}`);
  }finally{await context.close()}
 }}finally{await browser.close()}
}
await writeFile(path.join(report,'results.json'),JSON.stringify(results,null,2));
