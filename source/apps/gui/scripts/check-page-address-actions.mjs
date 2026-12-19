// Real App address editors, in a session and on the Browser landing.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {chromium,webkit} from 'playwright-core';
assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});
const results=[];
for(const [engine,type] of [['chromium',chromium],['webkit',webkit]]){
 const browser=await type.launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of [390,430])for(const owner of ['session','browser'])for(const action of ['clear-touch','clear-focus','cancel-draft']){
  const page=await browser.newPage({viewport:{width,height:900},isMobile:true,hasTouch:true,colorScheme:'dark'});page.setDefaultTimeout(10000);
  await page.addInitScript(({width})=>{const viewport=new EventTarget();Object.assign(viewport,{width,height:900,offsetLeft:0,offsetTop:0,pageLeft:0,pageTop:0,scale:1});Object.defineProperty(window,'visualViewport',{get:()=>viewport});window.__addressKeyboard=on=>{viewport.height=on?540:900;viewport.dispatchEvent(new Event('resize'));};},{width});
  const errors=[];page.on('pageerror',e=>errors.push(e.message));
  try{
   await page.goto('http://127.0.0.1:25000/?scene='+(owner==='session'?'page':'browser')+'&data=fixture');
   const band=()=>page.locator('[data-band-seg=cur] button:visible');
   if(owner==='browser'){
    await page.locator('[data-pane-new]:visible').click();const field=page.locator('[data-page-address]:visible');await field.waitFor();
    const machine=page.locator('[data-omni-item^="m:"]:visible').first();if(await machine.count())await machine.tap();
    await field.fill('https://example.test/original');await field.press('Enter');
   }
   await band().waitFor();await band().tap();const input=page.locator('[data-page-address]:visible');await input.waitFor();
   await page.waitForFunction(()=>{const el=document.querySelector('[data-page-address]');return el===document.activeElement&&el.selectionStart===0&&el.selectionEnd===el.value.length;});
   const original=await input.inputValue();assert(original);
   await page.evaluate(()=>window.__addressKeyboard(true));await page.waitForFunction(()=>document.documentElement.hasAttribute('data-keyboard'));
   const clear=page.locator('[data-page-address-clear]:visible');
   if(action==='clear-touch'){
    await clear.tap();assert.equal(await input.inputValue(),'');assert(await input.evaluate(el=>document.activeElement===el),'clearing keeps the address caret');
    await input.fill('https://example.test/new-draft');await clear.tap();assert.equal(await input.inputValue(),'');
   }else if(action==='clear-focus'){
    await clear.focus();assert.equal(await clear.count(),1,'moving focus to the field action must not dismiss its editor');
    await clear.press('Enter');assert.equal(await input.inputValue(),'');assert(await input.evaluate(el=>document.activeElement===el));
   }else{
    await input.fill('https://example.test/not-submitted');
    await page.locator(owner==='session'?'[data-content-edit-end]:visible':'[data-deck-edit-cancel]:visible').tap();
    await page.evaluate(()=>window.__addressKeyboard(false));await page.waitForFunction(()=>!document.documentElement.hasAttribute('data-keyboard'));
    await band().waitFor();assert.equal(await page.locator('[data-page-address]:visible').count(),0,'cancel returns to the original page');
    await band().tap();await input.waitFor();assert.equal(await input.inputValue(),original,'cancel discards the unsent address instead of restoring it on the next edit');
   }
   assert.deepEqual(errors,[]);results.push({engine,width,owner,action,ok:true});
   if(width===430&&action!=='clear-focus')await page.screenshot({path:process.env.CHECK_OUT+`/${engine}-${width}-${owner}-${action}.png`});
  }catch(error){results.push({engine,width,owner,action,ok:false,error:error.message,errors});await page.screenshot({path:process.env.CHECK_OUT+`/${engine}-${width}-${owner}-${action}.png`});}
  finally{await page.close();}
 }}finally{await browser.close();}
}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(r=>!r.ok))process.exitCode=1;
