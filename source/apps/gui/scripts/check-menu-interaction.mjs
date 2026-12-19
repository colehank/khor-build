// Production menus: a shared row language and one visible root during switches.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {chromium,webkit} from 'playwright-core';
const origin=process.env.LAB_ORIGIN??'http://127.0.0.1:23918';
assert(['localhost','127.0.0.1'].includes(new URL(origin).hostname),'Use an isolated frontend Lab');
const report=process.env.LAB_REPORT??'/Volumes/disk0/Khor/caches/tmp/menu-interaction';await mkdir(report,{recursive:true});
const results=[];
for(const [engine,driver]of [['chromium',chromium],['webkit',webkit]]){
 if(process.env.ENGINE&&process.env.ENGINE!==engine)continue;
 const browser=await driver.launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of (process.env.WIDTHS??'390,760,1280').split(',').map(Number)){
  const ctx=await browser.newContext({viewport:{width,height:844},isMobile:width===390,hasTouch:width===390,colorScheme:'dark'}),page=await ctx.newPage(),errors=[],failures=[];page.setDefaultTimeout(10000);page.on('pageerror',e=>errors.push(e.message));
  try{
   await page.goto(origin+'/?data=fixture&scene=workspaces&machines=3&theme=dark');await page.locator('[data-ws-row]:visible').first().click();assert(await page.evaluate(()=>'__KHOR_LAB__'in window));
   const branch=page.locator('[data-workspace-branch-picker]:not([aria-hidden=true]):not([inert]):visible');await branch.waitFor();
   const root=await page.locator('[data-slot=app-menu]:visible').first().elementHandle(),button=await root.$(':scope > button');await button.click();
   const card=await root.waitForSelector('.lg-menu-card[data-phase=open]',{state:'visible'});
   await page.waitForFunction(el=>!el.hasAttribute('data-morphing')&&getComputedStyle(el.querySelector('.lg-menu-surface')).opacity==='1',card);
   const metric=await card.evaluate(el=>{const row=el.querySelector('[role=menuitem]'),s=getComputedStyle(row),t=getComputedStyle(el),probe=document.createElement('span');probe.style.fontSize='var(--text-menu)';el.append(probe);const fontToken=parseFloat(getComputedStyle(probe).fontSize);probe.remove();return{font:s.fontSize,height:row.getBoundingClientRect().height,padding:s.padding,fontToken,heightToken:parseFloat(t.getPropertyValue('--menu-item')),radius:t.borderTopLeftRadius,radiusToken:parseFloat(t.getPropertyValue('--menu-r'))};});
   try{assert.equal(parseFloat(metric.font),metric.fontToken,'SDK New/More uses the same readable font as Combobox candidates');assert(Math.abs(metric.height-metric.heightToken)<1,'SDK rows use the shared pointer/touch row height');assert.equal(parseFloat(metric.radius),metric.radiusToken,'SDK menu corners use the shared menu radius');}catch(e){failures.push(String(e));}
   await page.evaluate(()=>{const state=window.__menuProbe={max:0,running:true,samples:[]};const frame=()=>{if(!state.running)return;const live=[...document.querySelectorAll('[data-slot=dropdown-menu-content][data-state=open],[data-slot=app-menu]>.lg-menu-card:is([data-phase=open],[data-phase=leaving])')].filter(el=>{const s=getComputedStyle(el),surface=el.querySelector('.lg-menu-surface');return s.visibility==='visible'&&s.display!=='none'&&(!surface||Number(getComputedStyle(surface).opacity)>.05);});state.max=Math.max(state.max,live.length);state.samples.push(live.map(el=>el.getAttribute('data-slot')??el.dataset.phase));requestAnimationFrame(frame);};requestAnimationFrame(frame);});
   const at=await branch.boundingBox();await branch.click({position:{x:8,y:at.height/2}});
   const panel=page.locator('[data-popup-menu]:visible');await panel.waitFor();await page.waitForTimeout(220);
   const probe=await page.evaluate(()=>{window.__menuProbe.running=false;return window.__menuProbe;});
   try{assert(probe.max<=1,'Switching SDK → rich picker never paints two root menus: '+JSON.stringify(probe.samples));}catch(e){failures.push(String(e));}
   try{assert.equal(await button.evaluate(el=>getComputedStyle(el).visibility),'visible','A replaced SDK menu immediately returns its source group');assert(Number(await button.evaluate(el=>getComputedStyle(el).opacity))>.99,'The source action returns while its retired menu exits');}catch(e){failures.push(String(e));}
   await page.screenshot({path:path.join(report,`${engine}-${width}-switch.png`)});
   await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});await page.waitForFunction(el=>document.activeElement===el,await branch.elementHandle());
   await page.waitForFunction(()=>!document.querySelector('[data-menu-expanded]'));
   // Switch back during an exit too: a retired SDK card must be reusable.
   await button.click();await root.waitForSelector('.lg-menu-card[data-phase=open]',{state:'visible'});
   await branch.click({position:{x:8,y:at.height/2}});await panel.waitFor();await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});
   const restored=await button.boundingBox();assert(restored);if(width===390)await page.touchscreen.tap(restored.x+restored.width/2,restored.y+restored.height/2);else await page.mouse.click(restored.x+restored.width/2,restored.y+restored.height/2);
   const reopened=await root.waitForSelector('.lg-menu-card[data-phase=open]:not([data-menu-superseded])',{state:'visible'});assert(reopened,'The same SDK menu can reopen immediately after replacement');
   await page.waitForFunction(el=>el.contains(document.activeElement),reopened);await page.keyboard.press('Escape');await reopened.waitForElementState('hidden');
   const landings=[];
   for(const scene of ['devices','list','quota']){
    await page.goto(origin+'/?data=fixture&scene='+scene+'&machines=3&theme=dark');
    const header=page.locator('[data-pane-bar]:visible').first();await header.waitFor();
    const filter=header.locator('[data-pane-filter]');assert(await filter.count(),scene+' exposes its actual header filter');
    await filter.click();const menu=page.locator('[data-slot=dropdown-menu-content]:visible');await menu.waitFor();
    assert.equal(await header.evaluate(el=>getComputedStyle(el).visibility),'visible',scene+' keeps its title/navigation context');
    assert((await menu.boundingBox()).width<=await header.evaluate(el=>parseFloat(getComputedStyle(el).getPropertyValue('--menu-wide')))+1,scene+' menu stays local');
    await page.screenshot({path:path.join(report,`${engine}-${width}-${scene}.png`)});
    await page.keyboard.press('Escape');await menu.waitFor({state:'hidden'});
    if(width===390){
     const tabs=page.locator('[data-float-nav] [role=tab]');
     await tabs.filter({has:page.locator('[data-nav-more]')}).click();
     const overflow=page.locator('[data-nav-menu]:visible');await overflow.waitFor();
     const destination=tabs.filter({hasNot:page.locator('[data-nav-more]')}).first();
     await destination.click();await overflow.waitFor({state:'hidden'});
     assert.equal(await destination.getAttribute('aria-selected'),'true','An explicit navigation destination switches with one tap');
     await page.goto(origin+'/?data=fixture&scene='+scene+'&machines=3&theme=dark');
    }
    const row=page.locator('[data-row-menu-trigger]:visible').first();
    if(await row.count()){
     await row.click({button:'right'});const context=page.locator('[data-row-menu]:visible');await context.waitFor();
     assert(await context.locator('[role=menuitem]').first().evaluate(el=>Math.abs(el.getBoundingClientRect().height-parseFloat(getComputedStyle(el).getPropertyValue('--menu-item')))<1),'Row context actions use the same pointer/touch menu scale');
     const ink=await context.evaluate(el=>{const probe=document.createElement('span');el.append(probe);probe.style.color='var(--lg-foreground)';const normal=getComputedStyle(probe).color;probe.style.color='var(--lg-destructive)';const destructive=getComputedStyle(probe).color;probe.remove();return{normal,destructive,rows:[...el.querySelectorAll('.lg-menu-item[data-menu-item]')].map(row=>({danger:row.getAttribute('data-destructive'),color:getComputedStyle(row).color}))};});
     assert(ink.rows.length>0&&!ink.rows.some(row=>row.danger==='false'),'Ordinary actions never acquire a destructive presence attribute');
     const ordinary=ink.rows.filter(row=>row.danger===null);assert(ordinary.length>0&&ordinary.every(row=>row.color===ink.normal),'Ordinary context actions use normal ink');
     assert(ink.rows.filter(row=>row.danger!==null).every(row=>row.color===ink.destructive),'Destructive context actions retain their red ink');
     await page.evaluate(()=>{window.__menuOutsideClicks=0;document.addEventListener('click',()=>window.__menuOutsideClicks++,{once:true});});
     await page.mouse.click(2,2);await context.waitFor({state:'hidden'});
     assert.equal(await page.evaluate(()=>window.__menuOutsideClicks),0,'Context-menu cancellation does not click the page');
     await row.click({button:'right'});await context.waitFor();
     const remove=context.locator('.lg-menu-item[data-destructive]:not(:disabled)').first();
     if(await remove.count()){
      await page.waitForFunction(el=>el.dataset.phase==='open',await context.elementHandle());
      await remove.click();const confirm=page.locator('[data-delete-dialog]:visible');await confirm.waitFor();
      assert(await confirm.evaluate(el=>el.closest('dialog')?.classList.contains('lg-dialog')&&!el.hasAttribute('data-action-sheet')),'Deletion is a shared Glisse Dialog on every viewport');
      await confirm.locator('[data-delete-keep]').click();await confirm.waitFor({state:'hidden'});assert(await row.isVisible(),'Cancel retains the original row');
     }else{await page.keyboard.press('Escape');await context.waitFor({state:'hidden'});}
    }
    landings.push(scene);
   }
   assert.deepEqual(errors,[]);results.push({engine,width,passed:failures.length===0,metric,landings,failures});
  }catch(error){results.push({engine,width,passed:false,failures:[...failures,String(error.stack??error)]});await page.screenshot({path:path.join(report,`${engine}-${width}-failed.png`)}).catch(()=>{});}
  finally{console.log(JSON.stringify(results.at(-1)));await ctx.close();}
 }}finally{await browser.close();}
}
await writeFile(path.join(report,'results.json'),JSON.stringify(results,null,2));assert(results.every(r=>r.passed),'Menu interaction failures; see '+report);
