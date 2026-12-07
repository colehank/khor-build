// Menus take over a local control group; titles and navigation stay legible.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {chromium,webkit} from 'playwright-core';
const origin=process.env.LAB_ORIGIN??'http://127.0.0.1:23918';
assert(['localhost','127.0.0.1'].includes(new URL(origin).hostname),'Use an isolated frontend Lab');
const report=process.env.LAB_REPORT??'/Volumes/disk0/Khor/caches/tmp/menu-expansion';await mkdir(report,{recursive:true});
const results=[];
for(const [engine,driver]of [['chromium',chromium],['webkit',webkit]]){
 if(process.env.ENGINE&&process.env.ENGINE!==engine)continue;
 const browser=await driver.launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of [390,760,1280]){
  const ctx=await browser.newContext({viewport:{width,height:844},isMobile:width===390,hasTouch:width===390,colorScheme:'dark'}),page=await ctx.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',e=>errors.push(e.message));
  const rect=handle=>handle.evaluate(el=>{const r=el.getBoundingClientRect();return{x:r.x,y:r.y,width:r.width,height:r.height};});
  const contains=(a,b)=>b.x<=a.x+1&&b.y<=a.y+1&&b.x+b.width>=a.x+a.width-1&&b.y+b.height>=a.y+a.height-1;
  try{
   await page.goto(origin+'/app/?scene=workspaces&machines=3&theme=dark');
   const first=page.locator('[data-ws-row]:visible').first();await first.waitFor();assert(await page.evaluate(()=>'__KHOR_LAB__'in window));
   await page.evaluate(async()=>await Promise.allSettled(document.getAnimations().filter(a=>a.effect?.getTiming().iterations===1).map(a=>a.finished)));
   const header=await page.locator('[data-pane-bar]:visible').first().elementHandle(),source=await header.$('[data-pane-filter]'),search=await header.$('[data-search-open]'),group=await source.evaluateHandle(el=>el.closest('[data-pane-actions]')??el.closest('[data-glass-capsule]')??el),at=await rect(group),row=await first.boundingBox();
   await source.click();const panel=page.locator('[data-slot=dropdown-menu-content]:visible');await panel.waitFor();
   await panel.evaluate(async el=>await Promise.allSettled(el.getAnimations().map(a=>a.finished)));
   assert(contains(at,await panel.boundingBox()),'Filter covers its local action group: '+JSON.stringify({at,panel:await panel.boundingBox()}));
   assert((await panel.boundingBox()).width<=await header.evaluate(el=>parseFloat(getComputedStyle(el).getPropertyValue('--menu-wide')))+1,'Menu remains within the shared menu width instead of taking over the full header');
   assert.equal(await header.evaluate(el=>getComputedStyle(el).visibility),'visible','The page header stays in place and visible');
   assert.equal(await group.evaluate(el=>getComputedStyle(el).visibility),'hidden','Only the local source group is taken over');
   assert.equal(await header.evaluate(el=>getComputedStyle(el.querySelector('[data-list-title]')).visibility),'visible','The title remains available for orientation');
   assert(Math.abs((await first.boundingBox()).y-row.y)<1,'Opening does not move list content');
   await page.screenshot({path:path.join(report,`${engine}-${width}-header.png`)});
   await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});await page.waitForFunction(el=>document.activeElement===el,source);
   assert.equal(await header.evaluate(el=>getComputedStyle(el).visibility),'visible');
   await first.click();await page.locator('[data-workspace-branch-picker]:not([aria-hidden=true]):not([inert]):visible').waitFor();
   const host=await page.locator('[data-ws-side-head] [data-pane-bar]:visible').elementHandle(),action=await host.$('[data-pane-new]');
   const sdk=await action.evaluate(el=>el.matches('[data-slot=app-menu]')),button=sdk?await action.$(':scope > button'):action,local=await action.evaluateHandle(el=>el.closest('[data-pane-actions]')??el.closest('[data-glass-capsule]')??el),box=await rect(local);
   const back=page.locator('[data-ws-list-back]:visible,[data-screen-head] [data-back]:visible').first();assert(await back.count());const backBox=await back.boundingBox();
   await button.click();const card=page.locator(sdk?'.lg-menu-card[data-phase=open]:visible':'[data-sidebar-actions]:visible');await card.waitFor();
   await page.waitForFunction(el=>el.hasAttribute('data-menu-expanded'),local);
   if(sdk)await page.waitForFunction(()=>{const card=document.querySelector('.lg-menu-card[data-phase=open]');return card&&!card.hasAttribute('data-morphing')&&getComputedStyle(card.querySelector('.lg-menu-surface')).opacity==='1';});
   else await card.evaluate(async el=>await Promise.allSettled(el.getAnimations().map(a=>a.finished)));
   assert(await card.evaluate(el=>[...el.querySelectorAll('[role=menuitem]')].every(row=>{const r=row.getBoundingClientRect(),hit=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);return hit===row||row.contains(hit);})), 'Every New action stays above adjacent header controls and is directly clickable');
   assert(contains(box,await card.boundingBox()),'SDK and clipped-sidebar actions share the same container policy');
   assert.equal(await host.evaluate(el=>getComputedStyle(el).visibility),'visible','The header itself is not replaced');
   assert.equal(await local.evaluate(el=>getComputedStyle(el).visibility),'hidden','The local control group stays hidden while expanded');
   assert((await card.boundingBox()).width<=await host.evaluate(el=>parseFloat(getComputedStyle(el).getPropertyValue('--menu-wide')))+1,'New actions use a bounded local menu');
   assert.equal(await back.evaluate(el=>getComputedStyle(el).visibility),'visible','Back stays independent');
   assert(!contains(backBox,await card.boundingBox()),'Menu does not take over Back');
   await page.screenshot({path:path.join(report,`${engine}-${width}-sdk.png`)});
   await page.keyboard.press('Escape');await card.waitFor({state:'hidden'});await page.waitForFunction(el=>document.activeElement===(el.matches('[data-slot=app-menu]')?el.querySelector(':scope > button'):el),action);
   await page.goto(origin+'/app/?scene=gui&machines=1');const input=page.locator('[data-chat-input]:visible');await input.fill('保留草稿');
   await page.locator('[data-lab-dock-settings]:visible').click();await page.locator('[data-lab-preferences]:visible').waitFor();assert.equal(await input.inputValue(),'保留草稿');
   assert.equal(await input.evaluate(el=>getComputedStyle(el).visibility),'visible','Composer stays independent of its settings selector');
   assert.deepEqual(errors,[]);results.push({engine,width,passed:true});
  }catch(error){results.push({engine,width,passed:false,error:String(error.stack??error)});await page.screenshot({path:path.join(report,`${engine}-${width}-failed.png`)}).catch(()=>{});}
  finally{console.log(JSON.stringify(results.at(-1)));await ctx.close();}
 }}finally{await browser.close();}
}
await writeFile(path.join(report,'results.json'),JSON.stringify(results,null,2));assert(results.every(r=>r.passed),'Menu container failures; see '+report);
