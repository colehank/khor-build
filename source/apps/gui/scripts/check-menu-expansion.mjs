// Menus stay next to their entries; opening never hides the controls.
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
 try{for(const width of (process.env.WIDTHS??'390,760,1280').split(',').map(Number)){
  const ctx=await browser.newContext({viewport:{width,height:844},isMobile:width===390,hasTouch:width===390,colorScheme:'dark'}),page=await ctx.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',e=>errors.push(e.message));
  const rect=handle=>handle.evaluate(el=>{const r=el.getBoundingClientRect();return{x:r.x,y:r.y,width:r.width,height:r.height};});
  const contains=(a,b)=>b.x<=a.x+1&&b.y<=a.y+1&&b.x+b.width>=a.x+a.width-1&&b.y+b.height>=a.y+a.height-1;
  const steadyOpen=async button=>{
   await page.evaluate(()=>{const probe=window.__menuOpening={frames:[],done:false},start=performance.now();const sample=()=>{const card=document.querySelector('.lg-menu-card[data-phase=open]:not([inert] *)');if(card&&Number(getComputedStyle(card).opacity)>.1){const r=card.getBoundingClientRect();probe.frames.push({x:r.x,y:r.y});}if(performance.now()-start<600)requestAnimationFrame(sample);else probe.done=true;};requestAnimationFrame(sample);});
   const at=await button.boundingBox();await page.mouse.move(at.x+at.width/2,at.y+at.height/2);await page.mouse.down();await page.waitForTimeout(80);await page.mouse.up();
   await page.waitForFunction(()=>window.__menuOpening.done);const frames=await page.evaluate(()=>window.__menuOpening.frames);
   assert(frames.length>5,'Observe the menu during its actual opening');
   for(const axis of ['x','y']){const values=frames.map(frame=>frame[axis]);assert(Math.max(...values)-Math.min(...values)<.75,'Opening menu stays anchored during button press/release: '+JSON.stringify(frames));}
  };
  try{
   await page.goto(origin+'/?data=fixture&scene=workspaces&machines=3&theme=dark');
   const first=page.locator('[data-ws-row]:visible').first();await first.waitFor();assert(await page.evaluate(()=>'__KHOR_LAB__'in window));
   await page.evaluate(async()=>await Promise.allSettled(document.getAnimations().filter(a=>a.effect?.getTiming().iterations===1).map(a=>a.finished)));
   const header=await page.locator('[data-pane-bar]:visible').first().elementHandle(),source=await header.$('[data-pane-filter]'),search=await header.$('[data-search-open]'),group=await source.evaluateHandle(el=>el.closest('[data-pane-actions]')??el.closest('[data-glass-capsule]')??el),row=await first.boundingBox();
   await steadyOpen(source);const panel=page.locator('[data-slot=dropdown-menu-content]:visible');await panel.waitFor();
   await panel.evaluate(async el=>await Promise.allSettled(el.getAnimations().map(a=>a.finished)));
   const entry=await rect(source),menu=await panel.boundingBox();assert(menu.y>=entry.y+entry.height-1||menu.y+menu.height<=entry.y+1,'Filter menu stays beside its entry: '+JSON.stringify({entry,menu}));
   assert((await panel.boundingBox()).width<=await header.evaluate(el=>parseFloat(getComputedStyle(el).getPropertyValue('--menu-wide')))+1,'Menu remains within the shared menu width instead of taking over the full header');
   assert.equal(await header.evaluate(el=>getComputedStyle(el).visibility),'visible','The page header stays in place and visible');
   assert.equal(await group.evaluate(el=>getComputedStyle(el).visibility),'visible','The original controls remain visible');
   for(const button of [source,search])assert(await button.evaluate(el=>{const r=el.getBoundingClientRect(),hit=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);return getComputedStyle(el).visibility==='visible'&&Number(getComputedStyle(el).opacity)>.99&&(hit===el||el.contains(hit));}),'Entry and neighbour stay directly clickable');
   assert.equal(await header.evaluate(el=>getComputedStyle(el.querySelector('[data-list-title]')).visibility),'visible','The title remains available for orientation');
   assert(Math.abs((await first.boundingBox()).y-row.y)<1,'Opening does not move list content');
   await page.screenshot({path:path.join(report,`${engine}-${width}-header.png`)});
   await source.click();await panel.waitFor({state:'hidden'});await source.click();await panel.waitFor();await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});await page.waitForFunction(el=>document.activeElement===el,source);
   await first.evaluate(el=>{window.__menuOutsideHits=0;el.addEventListener('pointerdown',()=>window.__menuOutsideHits++);el.addEventListener('click',()=>window.__menuOutsideHits++);});
   await source.click();await panel.waitFor();const outside=await first.boundingBox();
   assert(await first.evaluate(el=>{const r=el.getBoundingClientRect();return el.contains(document.elementFromPoint(r.x+12,r.y+r.height/2));}),'The cancellation point targets actual row content');
   if(width===390)await page.touchscreen.tap(outside.x+12,outside.y+outside.height/2);else await page.mouse.click(outside.x+12,outside.y+outside.height/2);
   await panel.waitFor({state:'hidden'});assert.equal(await page.evaluate(()=>window.__menuOutsideHits),0,'Outside dismissal never activates the row underneath');
   assert.equal(await header.evaluate(el=>getComputedStyle(el).visibility),'visible');
   await first.click();await page.locator('[data-workspace-branch-picker]:not([aria-hidden=true]):not([inert]):visible').waitFor();
   const host=await page.locator('[data-ws-side-head] [data-pane-bar]:visible').elementHandle(),action=await host.$('[data-pane-new]');
   const sdk=await action.evaluate(el=>el.matches('[data-slot=app-menu]')),button=sdk?await action.$(':scope > button'):action,local=await action.evaluateHandle(el=>el.closest('[data-pane-actions]')??el.closest('[data-glass-capsule]')??el);
   const back=page.locator('[data-ws-list-back]:visible,[data-screen-head] [data-back]:visible').first();assert(await back.count());const backBox=await back.boundingBox();
   await steadyOpen(button);const card=page.locator(sdk?'.lg-menu-card[data-phase=open]:visible':'[data-sidebar-actions]:visible');await card.waitFor();
   assert.equal(await local.evaluate(el=>el.hasAttribute('data-menu-expanded')),false,'New leaves its source group visible');
   if(sdk)await page.waitForFunction(()=>{const card=document.querySelector('.lg-menu-card[data-phase=open]');return card&&!card.hasAttribute('data-morphing')&&getComputedStyle(card.querySelector('.lg-menu-surface')).opacity==='1';});
   else await card.evaluate(async el=>await Promise.allSettled(el.getAnimations().map(a=>a.finished)));
   assert(await card.evaluate(el=>[...el.querySelectorAll('[role=menuitem]')].every(row=>{const r=row.getBoundingClientRect(),hit=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);return hit===row||row.contains(hit);})), 'Every New action stays above adjacent header controls and is directly clickable');
   const add=await rect(button),newMenu=await card.boundingBox();assert(newMenu.y>=add.y+add.height-1||newMenu.y+newMenu.height<=add.y+1,'New menu stays beside its entry');
   assert.equal(await host.evaluate(el=>getComputedStyle(el).visibility),'visible','The header itself is not replaced');
   assert.equal(await local.evaluate(el=>getComputedStyle(el).visibility),'visible','The local controls remain visible while expanded');
   assert((await card.boundingBox()).width<=await host.evaluate(el=>parseFloat(getComputedStyle(el).getPropertyValue('--menu-wide')))+1,'New actions use a bounded local menu');
   assert.equal(await back.evaluate(el=>getComputedStyle(el).visibility),'visible','Back stays independent');
   assert(!contains(backBox,await card.boundingBox()),'Menu does not take over Back');
   await page.screenshot({path:path.join(report,`${engine}-${width}-sdk.png`)});
   await button.click();await card.waitFor({state:'hidden'});await button.click();await card.waitFor();
   const branch=page.locator('[data-workspace-branch-picker]:not([aria-hidden=true]):not([inert]):visible');
   await branch.click({position:{x:8,y:18}});const choice=page.locator('[data-popup-menu]:visible');await choice.waitFor();
   assert.equal(await page.locator('.lg-menu-card[data-phase=open]:not([data-menu-superseded])').count(),1,'Switching to another entry leaves one root menu');
   await page.keyboard.press('Escape');await choice.waitFor({state:'hidden'});assert(await branch.evaluate(el=>el===document.activeElement),'Escape restores the selected entry');
   await button.click();await card.waitFor();
   await page.keyboard.press('Escape');await card.waitFor({state:'hidden'});await page.waitForFunction(el=>document.activeElement===(el.matches('[data-slot=app-menu]')?el.querySelector(':scope > button'):el),action);
   await page.goto(origin+'/?data=fixture&scene=gui&machines=1');const input=page.locator('[data-chat-input]:visible');await input.fill('保留草稿');
   await page.locator('[data-lab-dock-settings]:visible').click();await page.locator('[data-lab-preferences]:visible').waitFor();assert.equal(await input.inputValue(),'保留草稿');
   assert.equal(await input.evaluate(el=>getComputedStyle(el).visibility),'visible','Composer stays independent of its settings selector');
   assert.deepEqual(errors,[]);results.push({engine,width,passed:true});
  }catch(error){results.push({engine,width,passed:false,error:String(error.stack??error)});await page.screenshot({path:path.join(report,`${engine}-${width}-failed.png`)}).catch(()=>{});}
  finally{console.log(JSON.stringify(results.at(-1)));await ctx.close();}
 }}finally{await browser.close();}
}
await writeFile(path.join(report,'results.json'),JSON.stringify(results,null,2));assert(results.every(r=>r.passed),'Menu container failures; see '+report);
