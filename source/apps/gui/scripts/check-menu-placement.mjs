// Actual App: SDK single-value menus overlap their entry; actions stay adjacent.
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
 try{for(const width of (process.env.WIDTHS??'390,760,1280').split(',').map(Number)){
  const ctx=await browser.newContext({viewport:{width,height:900},isMobile:width===390,hasTouch:width===390,colorScheme:'dark'}),page=await ctx.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',e=>errors.push(e.message));
  const geometry=async(trigger,menu,selection=false,align,current=true)=>{
   await menu.evaluate(async el=>{await Promise.allSettled(el.getAnimations().map(a=>a.finished));await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));});
   const a=await trigger.evaluate(el=>{const button=el.matches('[data-slot=app-menu]')?el.querySelector(':scope > button'):el,source=button;const r=source.getBoundingClientRect();return{x:r.x,y:r.y,width:r.width,height:r.height};}),b=await menu.boundingBox();assert(a&&b);
   if(selection){
    const chosen=current?await menu.locator('[role=menuitemradio][aria-checked=true]').boundingBox():null;if(current)assert(chosen,'A current value remains marked');
    assert(b.y<=a.y+1&&b.y+b.height>=a.y+a.height-1,'SDK selection covers its own entry: '+JSON.stringify({a,b,chosen}));
    if(chosen)assert(chosen.y>=b.y-1&&chosen.y+chosen.height<=b.y+b.height+1,'Current value stays visible in the menu');
   }else assert(b.y>=a.y+a.height-1||b.y+b.height<=a.y+1,'Action menu stays beside its entry: '+JSON.stringify({a,b}));
   const edge=width===390?20:8,left=Math.min(edge,a.x),right=Math.min(edge,width-a.x-a.width);
   assert(b.x>=left-1&&b.x+b.width<=width-right+1,'Menu stays inside horizontal safe edges: '+JSON.stringify(b));
   assert(b.width>=Math.min(width===390?224:192,width-left-right)-1,'Short menus retain comfortable pointer/touch width: '+JSON.stringify(b));
   if(align==='end')assert(Math.abs(b.x+b.width-a.x-a.width)<1,'Right-side actions keep their right anchor and grow left: '+JSON.stringify({a,b}));
   const hit=await menu.evaluate(el=>{const row=el.querySelector('.lg-menu-item:not(:disabled)'),r=row?.getBoundingClientRect();if(!row||!r)return false;return row.contains(document.elementFromPoint(r.right-12,r.top+r.height/2));});
   assert(hit,'The right-side whitespace belongs to the selectable row');
   const foot=await page.evaluate(()=>window.visualViewport?window.visualViewport.offsetTop+window.visualViewport.height:innerHeight);
   assert(b.y>=Math.min(edge,a.y)-1&&b.y+b.height<=foot-Math.min(edge,foot-a.y-a.height)+1,'Menu stays inside vertical safe edges: '+JSON.stringify(b));
   return {a,b};
  };
  try{
   await page.goto(origin+'/?data=fixture&scene=workspaces&machines=1');await page.locator('[data-ws-row]:visible').first().waitFor();assert(await page.evaluate(()=>'__KHOR_LAB__'in window));
   await page.locator('[data-ws-row]:visible').first().click();
   const branch=page.locator('[data-workspace-branch-picker]:not([aria-hidden=true]):not([inert]):visible');await branch.waitFor();
   const header=await page.locator('[data-workspace-navigation]:visible').boundingBox();await branch.click();
   const list=page.locator('[data-popup-menu]:visible');await list.waitFor();await geometry(branch,list,true);
   assert((await branch.boundingBox()).width>=143,'Short branch values retain a useful resting width');
   assert((await list.boundingBox()).width>=(await branch.boundingBox()).width-1,'Branch choices have at least the entry width');
   assert(Math.abs((await page.locator('[data-workspace-navigation]:visible').boundingBox()).y-header.y)<1,'Opening leaves the header in place');
   await page.screenshot({path:path.join(report,`${engine}-${width}-branch.png`)});
   const unchanged=await branch.getAttribute('value');
   await list.locator('[role=menuitemradio][aria-checked=true]').click();await list.waitFor({state:'hidden'});
   assert.equal(await branch.getAttribute('value'),unchanged,'Choosing the current value only dismisses');
   assert.equal(await branch.evaluate(el=>getComputedStyle(el).opacity),'1','The original selector returns after dismissal');
   await branch.click();await list.waitFor();await list.locator('[data-popup-option="refs/heads/feat/workspace-preview"]').click();await list.waitFor({state:'hidden'});
   await branch.click();await list.waitFor();await geometry(branch,list,true);
   assert.equal(await list.locator('[data-popup-option="refs/heads/feat/workspace-preview"]').getAttribute('aria-checked'),'true','The selected version remains marked on reopen');
   await page.screenshot({path:path.join(report,`${engine}-${width}-branch-selected.png`)});
   await page.keyboard.press('Escape');await list.waitFor({state:'hidden'});
   await page.waitForFunction(()=>document.querySelector('[data-workspace-branch-picker]')===document.activeElement);
   // A snapshot version is read-only and intentionally has no New actions.
   // Return to the live workspace before checking its ordinary action menu.
   await branch.click();await list.waitFor();await list.locator('[data-popup-option=""]').click();await list.waitFor({state:'hidden'});
   const sdk=page.locator('[data-slot="app-menu"]:visible').first();
   if(await sdk.count()){
    const root=await sdk.elementHandle(),source=await root.$(':scope > button');await source.click();const menu=await root.waitForSelector('.lg-menu-card[data-phase="open"]',{state:'visible'});
    await page.waitForFunction(el=>!el.hasAttribute('data-morphing')&&getComputedStyle(el.querySelector('.lg-menu-surface')).opacity==='1',menu);
    await geometry(root,menu,false,'end');sdkCases++;await page.keyboard.press('Escape');await menu.waitForElementState('hidden');
    await page.waitForFunction(el=>el.querySelector(':scope > button')===document.activeElement,root);
   }
   await page.goto(origin+'/?data=fixture&scene=gui&machines=1');const input=page.locator('[data-chat-input]:visible');await input.fill('菜单打开保留草稿');
   const scroll=page.locator('[data-chat-scroll]:visible'),position=await scroll.evaluate(el=>el.scrollTop);
   for(const [triggerSelector,panelSelector,name]of [['[data-chat-mode-menu]','[data-chat-mode-list]','permission'],['[data-lab-dock-settings]','[data-lab-preferences]','model']]){
    const trigger=page.locator(triggerSelector+':visible');await trigger.click();const panel=page.locator(panelSelector+':visible');await panel.waitFor();await geometry(trigger,panel,true,name==='model'?'end':undefined);
    if(name==='model'&&await panel.locator('[data-session-effort]').count()){
     await panel.locator('[data-session-effort]').click();await geometry(trigger,panel,true);
     await panel.locator('[data-session-menu-back]').click();await geometry(trigger,panel,true);
    }
    if(name==='model'){
     await panel.locator('[data-session-more-settings]').click();await geometry(trigger,panel,true,undefined,false);
     await panel.locator('[data-session-model-details]').click();await geometry(trigger,panel,true,undefined,false);
     await panel.locator('[data-session-menu-back]').click();await geometry(trigger,panel,true,undefined,false);
     await panel.locator('[data-session-menu-back]').click();await geometry(trigger,panel,true);
     await page.setViewportSize({width,height:600});await page.waitForTimeout(100);await geometry(trigger,panel,true);
     await page.setViewportSize({width,height:900});await page.waitForTimeout(100);await geometry(trigger,panel,true);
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
