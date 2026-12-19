// Actual content pill and shared Combobox. A capsule owns one material.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {chromium,webkit} from 'playwright-core';
assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});const results=[];
for(const [engine,type] of [['chromium',chromium],['webkit',webkit]]){
 const browser=await type.launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of [390,430,1200])for(const theme of ['dark','light']){
  const page=await browser.newPage({viewport:{width,height:900},isMobile:width<600,hasTouch:width<600,colorScheme:theme});page.setDefaultTimeout(10000);const errors=[];page.on('pageerror',e=>errors.push(e.message));
  try{
   await page.goto('http://127.0.0.1:25000/?scene=content&data=fixture');
   const shown=page.locator('[data-session-content][data-content-visible=true]');
   await shown.locator('[data-file-back]:visible,[data-content-back]:visible').first().click();
   const picker=page.locator('[data-content-picker]:visible');await picker.waitFor();
   if(width<600)await picker.locator('[data-band-seg=cur] button:visible').tap();else await picker.locator('[data-content-location-edit]').click();
   const editor=picker.locator('[data-content-path-editor]'),input=editor.locator('[data-path-field]');await input.waitFor();
   const shape=()=>editor.evaluate(el=>{const pill=el.closest('.mobile-content-pill,.content-location-pill'),input=el.querySelector('input'),style=getComputedStyle(el.querySelector('.lg-combobox-field'));return {nested:el.querySelectorAll('.lg-input.lg-glass').length,outer:!!pill?.matches('.lg-glass')||!!pill?.querySelector('[data-navigation-glass-decoration]'),pill:pill?.getBoundingClientRect().height,input:input.getBoundingClientRect().height,background:style.backgroundColor,shadow:style.boxShadow,filter:style.backdropFilter||style.webkitBackdropFilter};});
   let geometry=await shape();assert.equal(geometry.nested,0,'embedded path must not draw another glass input');assert(geometry.outer,'the capsule retains its own material');assert(Math.abs(geometry.input-geometry.pill)<1,'the native field uses the pill height');assert.equal(geometry.background,'rgba(0, 0, 0, 0)');assert.equal(geometry.shadow,'none');assert.equal(geometry.filter,'none');
   await page.screenshot({path:process.env.CHECK_OUT+`/${engine}-${width}-${theme}-path.png`});
   const typing=await input.evaluate(el=>{const combo=el.closest('.lg-combobox'),box=combo.getBoundingClientRect(),toggle=combo.querySelector('.lg-combobox-toggle')?.getBoundingClientRect(),end=toggle?.left??box.right,x=box.left+(end-box.left)*.9,y=box.top+box.height/2,hit=document.elementFromPoint(x,y);return {x,y,hit:hit===el,cursor:hit?getComputedStyle(hit).cursor:null,reserved:parseFloat(getComputedStyle(el).paddingInlineEnd),toggleRoom:toggle?box.right-toggle.left:0};});assert(typing.hit&&typing.cursor==='text','the right-hand typing area must hit the input and show an I-beam');assert(typing.reserved>=typing.toggleRoom,'text must stop before the separate toggle');
   await input.blur();await page.mouse.click(typing.x,typing.y);assert(await input.evaluate(el=>document.activeElement===el),'the right-hand typing area focuses the real input');
   await input.fill('/');const root=page.locator('[data-path-completion=preview]:visible');await root.waitFor();assert.equal(await input.getAttribute('aria-expanded'),'true','a single slash offers the target root');
   if(width===430)await page.screenshot({path:process.env.CHECK_OUT+`/${engine}-${width}-${theme}-root.png`});
   await input.press('Tab');assert.equal(await input.inputValue(),'/preview/','Tab enters the root candidate');
   await input.fill('/preview/project/d');await page.locator('[data-path-completion=docs]:visible').click();assert.equal(await input.inputValue(),'/preview/project/docs/');assert.equal(await editor.count(),1,'completion retains its editor');
   await editor.locator('[data-content-path-machine]').click();const machine=editor.locator('input');await machine.waitFor();geometry=await shape();assert.equal(geometry.nested,0,'machine selection uses the same bare field');
   assert(await machine.evaluate(el=>{const r=el.closest('.lg-combobox').getBoundingClientRect(),hit=document.elementFromPoint(r.right-1,r.top+r.height/2);return hit===el&&getComputedStyle(hit).cursor==='text';}),'the no-toggle machine field has no dead strip either');
   await page.getByRole('option').first().waitFor();assert(await page.locator('.lg-combobox-card [data-menu-frame]').count(),'the portaled menu keeps its own material');
   await page.screenshot({path:process.env.CHECK_OUT+`/${engine}-${width}-${theme}.png`});
   await page.goto('http://127.0.0.1:25000/?scene=list&data=fixture');await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item=new]').click();
   await page.locator('[data-new-session-name]').waitFor();assert.equal(await page.locator('[data-path-field]:visible').evaluate(el=>!!el.closest('.lg-input.lg-glass')),true,'standalone paths retain SDK glass');
   assert.deepEqual(errors,[]);results.push({engine,width,theme,ok:true});
  }catch(error){results.push({engine,width,theme,ok:false,error:error.message,errors});await page.screenshot({path:process.env.CHECK_OUT+`/${engine}-${width}-${theme}-failed.png`});}
  finally{await page.close();}
 }}finally{await browser.close();}
}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(row=>!row.ok))process.exitCode=1;
