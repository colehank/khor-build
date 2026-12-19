// Actual App: registration remains in memory until the explicit batch import.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {chromium} from 'playwright-core';
assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:true}),results=[];
const rpc=(page,path,body={})=>page.evaluate(async({path,body})=>{const r=await fetch('/api/'+path,{method:'POST',body:JSON.stringify(body)});const value=await r.json();if(!r.ok)throw Error(String(value));return value;},{path,body});
try{for(const width of (process.env.BATCH_WIDTHS??'1200,390,320').split(',').map(Number)){
 const page=await browser.newPage({viewport:{width,height:900},isMobile:width<600,hasTouch:width<600,colorScheme:width===320?'light':'dark'}),errors=[];page.setDefaultTimeout(5000);page.on('pageerror',e=>errors.push(e.message));
 try{
  await page.goto('http://127.0.0.1:25000/?scene=quota&data=fixture');await page.locator('[data-quota-list]:visible').waitFor();await rpc(page,'__ai_preview/reset');const before=await rpc(page,'quota_board');
  await page.locator('[data-pane-new]:visible').first().click();const panel=page.locator('[data-subscription-discovery]');await panel.waitFor();
  const form=panel.locator('[data-account-stage-form]');await form.waitFor();assert.equal(await page.getByRole('dialog').count(),0);
  await form.getByRole('combobox').fill('New API');await page.locator('[data-choice-option="newapi"]').click();await form.locator('[data-account-name]').fill('Batch gateway');await form.locator('[data-account-base]').fill('https://example.invalid');
  await form.locator('[data-account-enable-model]').uncheck();await form.locator('[data-account-initial-query]').fill('synthetic-query-key');await form.locator('[data-account-stage]').click();
  const staged=page.locator('[data-account-staged-row]');await staged.waitFor();assert.equal((await rpc(page,'quota_board')).length,before.length,'Register never commits an account');
  assert((await page.locator('[data-account-import]').innerText()).includes('1'),'new registration joins the selected batch');
  await staged.locator('[data-side-open]').click();await page.locator('[data-account-preview]').waitFor();assert.equal((await rpc(page,'quota_board')).length,before.length,'Preview never commits');
  if(width<600){await page.locator('[data-back]:visible').click();await form.waitFor({state:'visible'});}
  await page.locator('[data-account-import]').click();await page.waitForFunction(()=>document.querySelector('[data-account-staged-row]')?.textContent.includes('已添加'));assert.equal((await rpc(page,'quota_board')).length,before.length+1);
  assert.deepEqual(errors,[]);await page.screenshot({path:process.env.CHECK_OUT+`/batch-${width}.png`});results.push({width,ok:true});
 }catch(error){results.push({width,ok:false,error:error.message,errors});await page.screenshot({path:process.env.CHECK_OUT+`/failed-${width}.png`});}await page.close();
}}finally{await browser.close();}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(x=>!x.ok))process.exitCode=1;
