// Real Lab UI, read-only fixtures: moving SDK highlights and rich completion.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {chromium} from 'playwright-core';
assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:true}),results=[];
async function glide(page,panel){
 const rows=panel.locator('.lg-menu-item:not(:disabled)');assert(await rows.count()>1);
 const last=await rows.last().boundingBox();await page.mouse.move(last.x+last.width/2,last.y+last.height/2);await page.waitForTimeout(140);
 const first=await rows.first().boundingBox();await page.mouse.move(first.x+first.width/2,first.y+first.height/2);
 const frames=await panel.evaluate(card=>new Promise(resolve=>{const content=card.querySelector('.lg-menu-content'),plate=content.querySelector('.lg-menu-plate'),samples=[];function step(){const matrix=new DOMMatrixReadOnly(getComputedStyle(plate).transform);samples.push({y:matrix.m42,width:content.clientWidth,height:content.scrollHeight,top:content.scrollTop});if(samples.length<12)requestAnimationFrame(step);else resolve(samples);}requestAnimationFrame(step);}));
 assert(new Set(frames.map(frame=>frame.y.toFixed(2))).size>1,'the SDK highlight moves through intermediate frames');
 assert(new Set(frames.map(frame=>frame.width)).size===1,'hover never changes the menu viewport width');
 assert(new Set(frames.map(frame=>frame.height)).size===1,'a moving/resizing highlight never creates temporary scroll overflow');
 assert(new Set(frames.map(frame=>frame.top)).size===1,'hover retains the menu scroll position');return frames;
}
try{for(const width of [1200,390]){
 const page=await browser.newPage({viewport:{width,height:850},hasTouch:width<600,isMobile:width<600,colorScheme:'dark'}),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(error.message));
 try{
  await page.goto('http://127.0.0.1:25000/?scene=quota&data=fixture');await page.locator('[data-pane-new]:visible').first().click();const form=page.locator('[data-quota-register-page]');await form.waitFor();
  await form.getByRole('combobox').first().fill('anthropic');await page.locator('[data-choice-option="anthropic"]').click();
  await form.locator('[data-popup-button="field"]').first().getByRole('button').click();const panel=page.locator('[data-popup-menu]:visible');await panel.waitFor();await page.waitForTimeout(150);
  const space=await panel.evaluate(card=>{const content=card.querySelector('.lg-menu-content'),style=getComputedStyle(content);return {gutter:content.offsetWidth-content.clientWidth,overflow:content.scrollHeight-content.clientHeight,start:style.paddingInlineStart,end:style.paddingInlineEnd,font:getComputedStyle(content.querySelector('.lg-menu-item')).fontSize};});
  assert(space.overflow<=1&&space.gutter<=1&&space.start===space.end,'a short selector has equal insets and no reserved scrollbar lane');
  const quotaFrames=await glide(page,panel);await page.screenshot({path:process.env.CHECK_OUT+`/quota-menu-${width}.png`});await page.keyboard.press('Escape');await panel.waitFor({state:'hidden'});
  const provider=form.getByRole('combobox').first();assert(await provider.evaluate(node=>!!node.closest('.lg-combobox')));
  await provider.fill('open');const candidates=page.getByRole('listbox',{name:'服务提供商',exact:true});await candidates.waitFor();await page.waitForFunction(node=>node.closest('.lg-combobox-card').querySelector('.lg-combobox-list').style.filter==='',await candidates.elementHandle());assert.equal(await candidates.locator('[role=option]').first().evaluate(node=>getComputedStyle(node).fontSize),space.font,'Menu and Combobox use the same readable primary type');await page.screenshot({path:process.env.CHECK_OUT+`/provider-combo-${width}.png`});await page.keyboard.press('Escape');
  await page.goto('http://127.0.0.1:25000/?scene=gui&data=fixture');await page.locator('[data-chat-mode-menu]:visible').click();const permissions=page.locator('[data-chat-mode-list]:visible');await permissions.waitFor();await page.waitForTimeout(150);
  const permissionFrames=await glide(page,permissions);await page.screenshot({path:process.env.CHECK_OUT+`/permissions-${width}.png`});await page.keyboard.press('Escape');assert.deepEqual(errors,[]);results.push({width,ok:true,space,quotaFrames,permissionFrames});
 }catch(error){await page.screenshot({path:process.env.CHECK_OUT+`/failed-${width}.png`});results.push({width,ok:false,error:error.message,errors});}await page.close();
}}finally{await browser.close();}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results.map(({quotaFrames,permissionFrames,...result})=>result)));if(results.some(result=>!result.ok))process.exitCode=1;
