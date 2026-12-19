// Actual App regression: suggestions float, the search row and list stay put.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {chromium,webkit} from 'playwright-core';
const origin=process.env.LAB_ORIGIN??'http://127.0.0.1:23918';
assert(['localhost','127.0.0.1'].includes(new URL(origin).hostname),'Use an isolated frontend Lab');
const report=process.env.LAB_REPORT??'/Volumes/disk0/Khor/caches/tmp/search-layout';await mkdir(report,{recursive:true});
const results=[];
for(const [engine,driver]of [['chromium',chromium],['webkit',webkit]]){
 if(process.env.ENGINE&&process.env.ENGINE!==engine)continue;
 const browser=await driver.launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of [390,430,760,1280]){
  const ctx=await browser.newContext({viewport:{width,height:844},hasTouch:width<=430,isMobile:width<=430,colorScheme:'dark'}),page=await ctx.newPage(),errors=[];
  page.setDefaultTimeout(10000);page.on('pageerror',e=>errors.push(e.message));
  try{
   await page.goto(origin+'/app/?scene=workspaces&machines=1&theme=dark');
   const first=page.locator('[data-ws-row]:visible').first();await first.waitFor();assert(await page.evaluate(()=>'__KHOR_LAB__'in window));
   await page.evaluate(async()=>await Promise.allSettled(document.getAnimations().filter(a=>a.effect?.getTiming().iterations===1).map(a=>a.finished)));
   const source=page.locator('[data-search-open]:visible').first(),bar=page.locator('[data-pane-bar]:visible').first();
   const before={bar:await bar.boundingBox(),row:await first.boundingBox()};
   await source.click();const input=page.locator('[data-omni-input]:visible'),menu=page.locator('[data-omni-menu]:visible');await menu.waitFor();
   const stable=async()=>{
    const row=await first.boundingBox(),head=await bar.boundingBox(),field=await page.locator('[data-omnibox]:visible').boundingBox(),cancel=await page.locator('[data-search-close]:visible').boundingBox();
    assert(Math.abs(head.height-before.bar.height)<1,'Search keeps the original title-row height: '+JSON.stringify({before,head}));
    assert(Math.abs(row.y-before.row.y)<1,'Suggestions never push the list: '+JSON.stringify({before:before.row,row}));
    assert(Math.abs(field.y+field.height/2-cancel.y-cancel.height/2)<1,'Cancel stays centered on the field');
   };
   assert.equal(await menu.evaluate(e=>getComputedStyle(e).position),'fixed','Suggestions stay out of document flow');
   await stable();assert.match(await page.locator('[data-search-close]:visible').innerText(),/取消|Cancel/);
   assert.equal(await page.locator('[data-search-clear]:visible').count(),0,'Empty fields have no clear action');
   const candidate=menu.locator('[data-omni-item]').first();await candidate.click();
   await input.fill('project');await page.locator('[data-search-clear]:visible').click();assert.equal(await input.inputValue(),'');
   assert(await input.evaluate(e=>e===document.activeElement),'Clear keeps input focus');
   await menu.waitFor();await stable();
   await input.press('ArrowDown');await input.press('Enter');
   assert(await page.locator('[data-chip]').count()>0,'Keyboard can select a candidate');
   for(let n=0;n<2;n++){await menu.waitFor();await menu.locator('[data-omni-item]').first().click();}
   assert(Math.abs((await bar.boundingBox()).height-before.bar.height)<1,'Multiple filter tokens never grow the title row');
   assert(await input.evaluate(el=>{const a=el.getBoundingClientRect(),b=el.parentElement.getBoundingClientRect();return a.left>=b.left-1&&a.right<=b.right+1;}),'Token lane keeps the caret visible');
   await page.locator('[data-search-clear]:visible').click();await input.fill('保留中文输入');
   await input.dispatchEvent('keydown',{key:'Escape',keyCode:229,isComposing:false,bubbles:true,cancelable:true});assert.equal(await input.inputValue(),'保留中文输入','Composition Escape is left to IME');
   await page.locator('[data-search-close]:visible').click();await source.waitFor();await page.waitForFunction(()=>document.activeElement?.hasAttribute('data-search-open'));
   assert(Math.abs((await first.boundingBox()).y-before.row.y)<1,'Cancel restores the original list position');
   await source.click();await menu.waitFor();await page.setViewportSize({width,height:600});await stable();
   const bounds=await menu.boundingBox();assert(bounds.y+bounds.height<=600+1,'Suggestions fit the smaller visible viewport');
   await page.screenshot({path:path.join(report,`${engine}-${width}.png`)});
   await page.setViewportSize({width,height:width<=430?270:180});await menu.waitFor();
   await page.waitForFunction(()=>{const el=document.querySelector('[data-omni-menu]'),dock=[...document.querySelectorAll('[data-float-nav]')].find(e=>e.getClientRects().length);return el&&el.getBoundingClientRect().bottom<=(dock?dock.getBoundingClientRect().top:innerHeight)+1;});
   assert(await menu.locator('[data-menu-viewport]').evaluate(e=>e.scrollHeight>e.clientHeight),'Short viewports scroll suggestions internally');
   await page.screenshot({path:path.join(report,`${engine}-${width}-short.png`)});
   await page.keyboard.press('Escape');await page.keyboard.press('Escape');await source.waitFor();
   await page.waitForFunction(()=>document.activeElement?.hasAttribute('data-search-open'));
   await page.setViewportSize({width,height:844});await page.keyboard.press('Meta+k');
   const global=page.locator('[data-search-box]:visible');await global.waitFor();await global.fill('project');
   const globalMenu=page.locator('[data-search-rows]:visible');await globalMenu.waitFor();
   assert.equal(await globalMenu.evaluate(e=>getComputedStyle(e).position),'fixed','Global suggestions also stay out of layout');
   assert(Math.abs((await first.boundingBox()).y-before.row.y)<1,'Global search leaves the list in place');
   await page.screenshot({path:path.join(report,`${engine}-${width}-global.png`)});
   await page.locator('[data-search-close]:visible').click();await global.waitFor({state:'hidden'});
   await page.waitForFunction(()=>document.activeElement?.hasAttribute('data-search-open'));
   await page.setViewportSize({width,height:240});
   const scrolling=await first.evaluateHandle(el=>{for(let node=el.parentElement;node;node=node.parentElement)if(node.scrollHeight>node.clientHeight+20&&/auto|scroll/.test(getComputedStyle(node).overflowY))return node;return null;});
   assert(await scrolling.evaluate(el=>!!el),'The reading-position fixture must actually scroll');
   await scrolling.evaluate(el=>el.scrollTop=85);const saved=await scrolling.evaluate(el=>el.scrollTop);assert(saved>0);
   await source.click();await input.fill('zzzz不存在');await page.locator('[data-ws-row]:visible').waitFor({state:'hidden'});
   await page.locator('[data-search-close]:visible').click();await source.waitFor();await first.waitFor();
   await page.waitForFunction(()=>document.activeElement?.hasAttribute('data-search-open'));
   assert(Math.abs(await scrolling.evaluate(el=>el.scrollTop)-saved)<1,'Cancel restores reading position after a query empties the list');
   assert.deepEqual(errors,[]);results.push({engine,width,passed:true});
  }catch(error){results.push({engine,width,passed:false,error:String(error.stack??error)});await page.screenshot({path:path.join(report,`${engine}-${width}-failed.png`)}).catch(()=>{});}
  finally{console.log(JSON.stringify(results.at(-1)));await ctx.close();}
 }}finally{await browser.close();}
}
await writeFile(path.join(report,'results.json'),JSON.stringify(results,null,2));assert(results.every(r=>r.passed),'Search layout failures; see '+report);
