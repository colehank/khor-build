// Real App screens; only the visual viewport's keyboard geometry is simulated.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {chromium} from 'playwright-core';
assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:true}),results=[];
try{for(const width of (process.env.FOCUS_WIDTHS??'390,430').split(',').map(Number)){
 const page=await browser.newPage({viewport:{width,height:900},isMobile:true,hasTouch:true,colorScheme:'dark'});page.setDefaultTimeout(10000);
 await page.addInitScript(({width})=>{const viewport=new EventTarget();Object.assign(viewport,{width,height:900,offsetLeft:0,offsetTop:0,pageLeft:0,pageTop:0,scale:1});Object.defineProperty(window,'visualViewport',{get:()=>viewport});window.__focusViewport=(height,scale=1)=>{Object.assign(viewport,{height,scale});viewport.dispatchEvent(new Event('resize'));};},{width});
 const check=async(name,run)=>{try{await run();results.push({width,name,ok:true});}catch(error){results.push({width,name,ok:false,error:error.message});await page.screenshot({path:process.env.CHECK_OUT+`/${name}-${width}.png`});}};
 const nav=()=>page.locator('[data-float-nav]:visible').count();
 await check('fold-width',async()=>{
  await page.goto('http://127.0.0.1:25000/?scene=quota&data=fixture');await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-side-group][data-group=detected]').waitFor();
  const sizes=()=>page.evaluate(()=>{const field=document.querySelector('[data-account-name]').closest('.lg-input'),registration=document.querySelector('[data-account-registration]'),page=document.querySelector('[data-quota-landing]'),style=getComputedStyle(registration);return {field:field.getBoundingClientRect().width,page:page.getBoundingClientRect().width,inset:parseFloat(style.paddingLeft)+parseFloat(style.paddingRight)};});
  const expanded=await sizes();await page.locator('[data-side-group][data-group=detected]').click();const collapsed=await sizes();
  await fs.writeFile(process.env.CHECK_OUT+`/width-${width}.json`,JSON.stringify({expanded,collapsed}));assert(Math.abs(expanded.field-collapsed.field)<1,'folding changes the form width');assert(Math.abs(collapsed.field-(collapsed.page-collapsed.inset))<1,'the shared list pane fills its page');
  await page.screenshot({path:process.env.CHECK_OUT+`/folded-${width}.png`});
  await page.locator('[data-side-group][data-group=detected]').click();await page.locator('[data-subscription-provider=codex]').click();await page.locator('[data-account-preview] [data-quota-window]').first().waitFor();assert.equal(await nav(),0,'preview also belongs to the focused task');await page.locator('[data-back]:visible').click();const returned=await sizes();assert(Math.abs(returned.field-(returned.page-returned.inset))<1,'preview return keeps the page width');

 });
 await check('task-navigation',async()=>{
  assert.equal(await nav(),0,'account import has no home navigation');await page.locator('[data-subscription-header]').getByRole('button',{name:'返回',exact:true}).click();assert.equal(await nav(),1,'return restores home navigation');
  await page.goto('http://127.0.0.1:25000/?scene=list&data=fixture');await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item=import]').click();await page.locator('[data-import-sidebar]').waitFor();assert.equal(await nav(),0,'session import has no home navigation');
  await page.locator('[data-import-header]').getByRole('button',{name:'返回',exact:true}).click();assert.equal(await nav(),1);await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item=new]').click();await page.locator('[data-new-session-name]').waitFor();assert.equal(await nav(),0,'session creation has no home navigation');
  await page.locator('[data-new-session-header]').getByRole('button',{name:'返回',exact:true}).click();assert.equal(await nav(),1);
 });
 await check('keyboard-navigation',async()=>{
  await page.goto('http://127.0.0.1:25000/?scene=quota&data=fixture');await page.locator('[data-float-nav]').waitFor();assert.equal(await nav(),1);const before=await page.locator('[data-float-nav]').boundingBox();
  const room=()=>page.locator('[data-quota-pane] [data-pane-body]').evaluate(node=>parseFloat(getComputedStyle(node).paddingBottom));const homeRoom=await room();
  await page.locator('[data-search-open]:visible').first().click();await page.locator('input[data-pane-search]:visible').waitFor();assert.equal(await nav(),1,'focus alone is not a software keyboard');
  await page.evaluate(()=>window.__focusViewport(540));await page.waitForFunction(()=>document.documentElement.hasAttribute('data-keyboard'));
  assert.equal(await nav(),0,'home navigation must not ride above the keyboard');assert((await room())<homeRoom,'hidden navigation releases its reserved reading space');
  await page.evaluate(()=>window.__focusViewport(900));await page.waitForFunction(()=>!document.documentElement.hasAttribute('data-keyboard'));assert.equal(await nav(),1);assert.equal(await room(),homeRoom);const after=await page.locator('[data-float-nav]').boundingBox();assert(Math.abs(before.y-after.y)<1,'keyboard close restores the original navigation position');
  await page.evaluate(()=>window.__focusViewport(540,1.3));assert.equal(await nav(),1,'pinch zoom is not a keyboard');
 });
 await page.close();
}}finally{await browser.close();}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(r=>!r.ok))process.exitCode=1;
