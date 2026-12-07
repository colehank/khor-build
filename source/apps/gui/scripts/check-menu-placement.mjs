// Actual frontend App: all menu faces share source overlap and viewport rules.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {chromium,webkit} from 'playwright-core';
const origin=process.env.LAB_ORIGIN??'http://127.0.0.1:23918';
assert(['localhost','127.0.0.1'].includes(new URL(origin).hostname),'Use an isolated frontend Lab');
const report=process.env.LAB_REPORT??'/Volumes/disk0/Khor/caches/tmp/menu-placement';await mkdir(report,{recursive:true});
const results=[];let sdkCases=0;
for(const [engine,driver] of [['chromium',chromium],['webkit',webkit]]){
 if(process.env.ENGINE&&process.env.ENGINE!==engine)continue;
 const browser=await driver.launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of [390,760,1280]){
  const ctx=await browser.newContext({viewport:{width,height:900},isMobile:width===390,hasTouch:width===390,colorScheme:'dark'}),page=await ctx.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',e=>errors.push(e.message));
  const geometry=async(trigger,menu)=>{
   await menu.evaluate(async el=>{await Promise.allSettled(el.getAnimations().map(a=>a.finished));await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));});
   const a=await trigger.evaluate(el=>{const button=el.matches('[data-slot=app-menu]')?el.querySelector(':scope > button'):el,source=button.closest('[data-menu-expanded]')??button;const r=source.getBoundingClientRect();return{x:r.x,y:r.y,width:r.width,height:r.height};}),b=await menu.boundingBox();assert(a&&b);
   assert(b.x<=a.x+1&&b.x+b.width>=a.x+a.width-1&&b.y<=a.y+1&&b.y+b.height>=a.y+a.height-1,'Menu fully covers its source: '+JSON.stringify({a,b}));
   const edge=width===390?20:8,left=Math.min(edge,a.x),right=Math.min(edge,width-a.x-a.width);
   assert(b.x>=left-1&&b.x+b.width<=width-right+1,'Menu stays inside horizontal safe edges: '+JSON.stringify(b));
   const foot=await page.evaluate(()=>window.visualViewport?window.visualViewport.offsetTop+window.visualViewport.height:innerHeight);
   assert(b.y>=Math.min(edge,a.y)-1&&b.y+b.height<=foot-Math.min(edge,foot-a.y-a.height)+1,'Menu stays inside vertical safe edges: '+JSON.stringify(b));
   return {a,b};
  };
  try{
   await page.goto(origin+'/app/?scene=workspaces&machines=1');await page.locator('[data-ws-row]:visible').first().waitFor();assert(await page.evaluate(()=>'__KHOR_LAB__'in window));
   await page.locator('[data-ws-row]:visible').first().click();
   const branch=page.locator('[data-workspace-branch-picker]:not([aria-hidden=true]):not([inert]):visible');await branch.waitFor();
   const header=await page.locator('[data-workspace-navigation]:visible').boundingBox();await branch.click();
   const list=page.locator('[data-popup-menu]:visible');await list.waitFor();await geometry(branch,list);
   assert((await branch.boundingBox()).width>=143,'Short branch values retain a useful resting width');
   assert((await list.boundingBox()).width>=279,'Branch choices have room beyond the trigger width');
   assert(Math.abs((await page.locator('[data-workspace-navigation]:visible').boundingBox()).y-header.y)<1,'Opening leaves the header in place');
   await page.screenshot({path:path.join(report,`${engine}-${width}-branch.png`)});await page.keyboard.press('Escape');await list.waitFor({state:'hidden'});
   await page.waitForFunction(()=>document.querySelector('[data-workspace-branch-picker]')===document.activeElement);
   const sdk=page.locator('[data-slot="app-menu"]:visible').first();
   if(await sdk.count()){
    const root=await sdk.elementHandle(),source=await root.$(':scope > button');await source.click();const menu=await root.waitForSelector('.lg-menu-card[data-phase="open"]',{state:'visible'});
    await page.waitForFunction(el=>!el.hasAttribute('data-morphing')&&getComputedStyle(el.querySelector('.lg-menu-surface')).opacity==='1',menu);
    await geometry(root,menu);sdkCases++;await page.keyboard.press('Escape');await menu.waitForElementState('hidden');
    await page.waitForFunction(el=>el.querySelector(':scope > button')===document.activeElement,root);
   }
   await page.goto(origin+'/app/?scene=gui&machines=1');const input=page.locator('[data-chat-input]:visible');await input.fill('菜单打开保留草稿');
   const scroll=page.locator('[data-chat-scroll]:visible'),position=await scroll.evaluate(el=>el.scrollTop);
   for(const [triggerSelector,panelSelector,name]of [['[data-chat-mode-menu]','[data-chat-mode-list]','permission'],['[data-lab-dock-settings]','[data-lab-preferences]','model']]){
    const trigger=page.locator(triggerSelector+':visible');await trigger.click();const panel=page.locator(panelSelector+':visible');await panel.waitFor();await geometry(trigger,panel);
    if(name==='model'&&await panel.locator('[data-session-effort]').count()){
     await panel.locator('[data-session-effort]').click();await geometry(trigger,panel);
     await panel.locator('[data-session-menu-back]').click();await geometry(trigger,panel);
    }
    if(name==='model'){
     await page.setViewportSize({width,height:600});await page.waitForTimeout(100);await geometry(trigger,panel);
     await page.setViewportSize({width,height:900});await page.waitForTimeout(100);await geometry(trigger,panel);
    }
    assert.equal(await input.inputValue(),'菜单打开保留草稿');assert(Math.abs(await scroll.evaluate(el=>el.scrollTop)-position)<2,'Menus never move transcript scroll');
    await page.screenshot({path:path.join(report,`${engine}-${width}-${name}.png`)});await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});
    assert(await trigger.evaluate(el=>el===document.activeElement),'Escape restores '+name+' trigger');
   }
   assert.deepEqual(errors,[]);results.push({engine,width,passed:true});
  }catch(error){results.push({engine,width,passed:false,error:String(error)});await page.screenshot({path:path.join(report,`${engine}-${width}-failed.png`)}).catch(()=>{});}
  finally{console.log(JSON.stringify(results.at(-1)));await ctx.close();}
 }}finally{await browser.close();}
}
await writeFile(path.join(report,'results.json'),JSON.stringify({results,sdkCases},null,2));assert(sdkCases>0,'Actual App SDK menus must be covered');assert(results.every(r=>r.passed),'Menu placement failures; see '+report);
