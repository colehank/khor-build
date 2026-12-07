// Actual App regression for the reported nested-search and phone-form flows.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {chromium,webkit} from 'playwright-core';
const origin=process.env.LAB_ORIGIN??'http://127.0.0.1:24999';
assert(['localhost','127.0.0.1'].includes(new URL(origin).hostname),'Use an isolated frontend Lab');
const report=process.env.LAB_REPORT??'/Volumes/disk0/Khor/caches/tmp/deck-flow';await mkdir(report,{recursive:true});
const results=[];
for(const [engine,driver]of [['chromium',chromium],['webkit',webkit]]){
 if(process.env.ENGINE&&process.env.ENGINE!==engine)continue;
 const browser=await driver.launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of [390,430,760,1280]){
  const mobile=width<=430,ctx=await browser.newContext({viewport:{width,height:932},isMobile:mobile,hasTouch:mobile,colorScheme:'dark'}),page=await ctx.newPage(),errors=[];
  page.setDefaultTimeout(10000);page.on('pageerror',e=>errors.push(e.message));
  try{
   await page.goto(origin+'/app/?scene=workspaces&theme=dark&machines=3');
   await page.locator('[data-ws-row]:visible').first().click();assert(await page.evaluate(()=>'__KHOR_LAB__'in window));
   await page.locator('[data-workspace-view="sessions"]:visible').click();await page.locator('[data-ws-sessions-list]:visible').waitFor();
   const search=page.locator('[data-search-open]:visible').first();await search.click();
   const input=page.locator('[data-omni-input]:visible'),menu=page.locator('[data-omni-menu]:visible');await menu.waitFor();
   // Test the covered upper edge, not only a row's unobscured center.
   const assertSurface=async()=>{
    const hits=await menu.evaluate(el=>{const r=el.getBoundingClientRect();return [4,12,24].map(d=>el.contains(document.elementFromPoint(r.x+r.width/2,r.y+d)));});
    assert(hits.every(Boolean),'The second sticky workspace row must not cover search candidates: '+hits);
   };await assertSurface();
   await menu.locator('[data-omni-item]').first().click();assert(await input.evaluate(el=>el===document.activeElement),'Candidate selection retains the input/caret');
   await input.fill('保留输入');await input.dispatchEvent('keydown',{key:'Escape',keyCode:229,isComposing:false,bubbles:true,cancelable:true});assert.equal(await input.inputValue(),'保留输入','IME Escape never dismisses or clears the search');
   await page.locator('[data-search-clear]:visible').click();
   await page.locator('[data-search-close]:visible').click();await search.waitFor();await search.click();await menu.waitFor();await assertSurface();
   // Opening a peer picker retires the candidates before its rows become live.
   const branch=page.locator('[data-workspace-branch-picker]:not([aria-hidden=true]):not([inert]):visible');
   await branch.click({position:{x:8,y:20}});await page.locator('[data-popup-menu]:visible').waitFor();await menu.waitFor({state:'hidden'});
   await page.keyboard.press('Escape');await page.locator('[data-popup-menu]:visible').waitFor({state:'hidden'});
   await page.locator('[data-search-close]:visible').click();
   await page.screenshot({path:path.join(report,`${engine}-${width}-workspace.png`)});
   await page.locator('[data-ws-new-session]:visible').click();const form=page.locator('[data-new-session-page]:visible');await form.waitFor();
   const formGeometry=await form.evaluate(el=>{
    const surface=e=>e.closest('.lg-input')??e.closest('.choice-input')?.firstElementChild;
    return{fields:[...el.querySelectorAll('[data-form-grid] input,[data-form-grid] textarea')].map(e=>{const r=surface(e).getBoundingClientRect();return{x:r.x,w:r.width,h:r.height}}),buttons:[...el.querySelectorAll('[data-new-tab-cancel],[data-new-session-create]')].map(e=>{const r=e.getBoundingClientRect();return{h:r.height,y:r.y}})};
   });
   assert.equal(formGeometry.fields.length,4,'All four production form fields are present');
   const reference=formGeometry.fields[0];for(const field of formGeometry.fields){assert(Math.abs(field.x-reference.x)<1&&Math.abs(field.w-reference.w)<1,'The form owns one field column/width: '+JSON.stringify(formGeometry));}
   assert(Math.abs(formGeometry.buttons[0].h-formGeometry.buttons[1].h)<1,'Cancel/Create use the same geometry regardless of material');
   if(mobile){
    for(const field of formGeometry.fields)assert(field.h>=44,'Touch fields have the full shared control height');
    const bar=page.locator('[data-session-deck]:visible'),row=bar.locator('[data-deck-pill-row]');await row.waitFor();
    const geometry=await row.evaluate(el=>{const r=el.getBoundingClientRect(),back=el.closest('[data-session-deck]').querySelector('[data-back]').getBoundingClientRect();return{h:r.height,back:back.height,center:r.y+r.height/2-back.y-back.height/2,left:r.x,pad:getComputedStyle(el).paddingLeft};});
    assert.equal(geometry.h,44,'New-tab capsule cannot collapse or stretch');assert.equal(geometry.back,44);assert(Math.abs(geometry.center)<1,'Pill and Back share one baseline');
    assert(await row.locator('[data-side-mark=new-tab]').count()>0,'New-tab face is actually seated in the pill');
    assert.equal(await row.locator('[data-side-mark=new-tab]').first().evaluate(el=>getComputedStyle(el).backgroundColor),'rgba(0, 0, 0, 0)','New-tab placeholder has no independent disc');
    assert.equal(await row.locator('.lg-button').count(),0,'One glass group owns the bar; its title/actions have no separate SDK springs');
    const name=page.locator('[data-new-session-name]:visible');await name.fill('保留表单草稿');await name.press('Tab');assert.equal(await name.inputValue(),'保留表单草稿');
    const before=await row.boundingBox();await page.setViewportSize({width,height:600});const after=await row.boundingBox();assert.equal(after.height,before.height,'Viewport changes never stretch the deck seats');
   }
   await page.screenshot({path:path.join(report,`${engine}-${width}-form.png`)});
   assert.deepEqual(errors,[]);results.push({engine,width,passed:true});
  }catch(error){results.push({engine,width,passed:false,error:String(error.stack??error)});await page.screenshot({path:path.join(report,`${engine}-${width}-failed.png`)}).catch(()=>{});}
  finally{console.log(JSON.stringify(results.at(-1)));await ctx.close();}
 }}finally{await browser.close();}
}
await writeFile(path.join(report,'results.json'),JSON.stringify(results,null,2));assert(results.every(r=>r.passed),'Deck/search/form flow failures; see '+report);
