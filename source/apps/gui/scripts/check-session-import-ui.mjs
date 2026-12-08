import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import {chromium} from 'playwright-core';
const base=new URL(process.env.IMPORT_BASE??'http://127.0.0.1:25000');
assert(['127.0.0.1','localhost','[::1]'].includes(base.hostname));
assert(process.env.CHECK_OUT,'CHECK_OUT names the private evidence directory');
const out=path.resolve(process.env.CHECK_OUT);await fs.mkdir(out,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:true});
const results=[];
for(const [index,width]of (process.env.IMPORT_WIDTHS??'1200,390,320').split(',').map(Number).entries()){
 const context=await browser.newContext({viewport:{width,height:850},isMobile:width<600,hasTouch:width<600,colorScheme:index===2?'light':'dark'});
 const page=await context.newPage(),errors=[];page.setDefaultTimeout(7000);page.on('pageerror',error=>errors.push(error.message));

 const picker=page.locator('[data-import-page]');
 const open=async()=>{const launcher=page.locator('button[aria-label="新建"]:visible');await page.locator('button[aria-label="新建"]:visible, button[aria-label="返回"]:visible').first().waitFor();if(!await launcher.count())await page.locator('button[aria-label="返回"]:visible').first().click();await launcher.first().click();await page.getByRole('menuitem',{name:'导入',exact:true}).click();await page.locator('[data-import-machine]').first().waitFor();};
 const segment=key=>picker.locator('.lg-tab').filter({has:page.locator(`[data-segment="${key}"]`)});
 try{
  const url=new URL(base);url.searchParams.set('scene','list');url.searchParams.set('data','fixture');await page.goto(url.href);await page.locator('[data-row]').first().waitFor();
  await page.evaluate(()=>{const original=window.fetch;window.__importProbe={calls:[],replies:[],longHome:null};window.fetch=async(input,init)=>{
   const request=new Request(input,init),url=new URL(request.url);if(!url.pathname.endsWith('/session_import'))return original(input,init);
   const body=await request.clone().json(),probe=window.__importProbe;probe.calls.push(body);
   if(probe.longHome===body.home&&['read','refresh'].includes(body.action.kind))return new Response(JSON.stringify({kind:'catalog',value:{home:body.home,at_ms:Date.now(),agents:[{agent:'custom',at_ms:Date.now(),status:'sessions',read:false,load:false,resume:false,fork:false,archive:false,reason:null}],rows:Array.from({length:2000},(_,i)=>({agent:'custom',native_id:'long-'+i,title:'History '+i,cwd:'/long/project',updated_at:new Date(Date.now()-i*1000).toISOString(),intent:null,reason:'owner_unknown',execution:'unknown',existing_id:null}))}}),{headers:{'Content-Type':'application/json'}});
   const response=await original(input,init);probe.replies.push({body,ok:response.ok,value:await response.clone().json()});return response;
  };});
  await open();assert((await page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')).active)).startsWith('new-tab:import:'),'dedicated import task has its own transient tab');assert.equal(await picker.locator('[data-import-row][data-import-agent]').count(),0,'choose a machine before showing sessions');
  await page.waitForTimeout(500);await page.screenshot({path:`${out}/machines-${width}.png`});
  const machines=await picker.locator('[data-import-machine]').evaluateAll(nodes=>nodes.map(node=>node.dataset.importMachine));const home=machines[index%machines.length];
  await picker.locator(`[data-import-machine="${home}"]`).click();await picker.locator('[data-import-row][data-import-agent]').first().waitFor();
  assert.equal(await page.getByRole('dialog').count(),0,'history browsing is a focused page, never an overlay');
  const rows=picker.locator('[data-import-row][data-import-agent]');
  assert((await rows.count())>=6,'all provider histories remain visible');
  await picker.getByRole('button',{name:'智能体: 所有智能体',exact:true}).click();await page.getByRole('menuitemradio',{name:'Claude',exact:true}).click();
  assert.equal(await rows.count(),2,'optional agent filter');
  await segment('workspace').click();await picker.locator('[data-import-workspace="/preview/project"]').click();assert.equal(await rows.count(),1,'exact workspace, not basename grouping');
  await picker.locator('[data-import-workspace-back]').click();assert.equal(await picker.locator('[data-import-workspace]').count(),2);
  await segment('recent').click();
  await picker.getByRole('searchbox',{name:'搜索可导入的会话'}).fill('项目讨论');assert.equal(await rows.count(),2,'same titles do not merge different source identities');
  await page.waitForTimeout(500);await page.screenshot({path:`${out}/recent-${width}.png`});
  const candidate=rows.filter({hasText:'/preview/project'});assert.equal(await candidate.getAttribute('data-import-intent'),'import','read capability does not override a resumable offer');
  assert.equal(await picker.locator('[data-import-preview-open]').count(),await rows.count(),'every source row has a read-only preview');
  const beforePreview=(await page.evaluate(()=>window.__importProbe.calls)).filter(call=>['observe','apply'].includes(call.action.kind)).length;
  await candidate.locator('..').locator('[data-import-preview-open]').click();
  await picker.locator('[data-import-preview]').getByText('这是原会话的只读预览，不会导入或接管。',{exact:true}).waitFor();
  assert.equal((await page.evaluate(()=>window.__importProbe.calls)).filter(call=>['observe','apply'].includes(call.action.kind)).length,beforePreview,'preview does not import or take control');
  assert.equal(await picker.locator('[data-chat-input]').count(),0,'preview has no editable input');
  await page.waitForTimeout(500);await page.screenshot({path:`${out}/preview-${width}.png`});
  await picker.getByRole('button',{name:'返回',exact:true}).click();
  assert.equal(await picker.getByRole('searchbox',{name:'搜索可导入的会话'}).inputValue(),'项目讨论','leaving preview keeps the source query');

  await candidate.click();await page.waitForFunction(()=>window.__importProbe.replies.some(reply=>reply.body.action.kind==='apply'));const response=await page.evaluate(()=>window.__importProbe.replies.find(reply=>reply.body.action.kind==='apply'));assert(response.ok);const reply=response.value;assert.equal(reply.kind,'imported');assert.equal(reply.intent,'import');
  await picker.waitFor({state:'detached'});
  await page.waitForFunction(id=>JSON.parse(localStorage.getItem('khor.sessions.tabs'))?.active===id,reply.id);
  await page.getByText('保留已有的项目上下文。',{exact:true}).waitFor();
  await page.waitForTimeout(500);await page.screenshot({path:`${out}/opened-${width}.png`});
  await open();await picker.locator(`[data-import-machine="${home}"]`).click();const existing=picker.locator('[data-import-row][data-import-agent]').filter({hasText:'已在 Khor'});await existing.first().waitFor();
  const applied=(await page.evaluate(()=>window.__importProbe.calls)).filter(call=>call.action.kind==='apply').length;await existing.first().click();await picker.waitFor({state:'detached'});assert.equal((await page.evaluate(()=>window.__importProbe.calls)).filter(call=>call.action.kind==='apply').length,applied,'existing history opens without another admission');
  await open();await picker.locator(`[data-import-machine="${home}"]`).click();const running=picker.locator('[data-import-row][data-import-agent="codex-acp"]');await running.waitFor();assert((await running.innerText()).includes('其他宿主运行中 · 只读'));
  await page.setViewportSize({width,height:460});
  const liveEye=running.locator('..').locator('[data-import-preview-open]');await liveEye.scrollIntoViewIfNeeded();
  const listView=picker.locator('.lg-scroll-view[data-import-scroll], [data-import-scroll] .lg-scroll-view');
  await listView.evaluate(node=>{node.scrollTop=Math.max(node.scrollTop,40);});await liveEye.scrollIntoViewIfNeeded();
  const scrollBefore=await listView.evaluate(node=>node.scrollTop);
  await liveEye.click();await picker.locator('[data-import-preview]').getByText('这是原会话的只读预览，不会导入或接管。',{exact:true}).waitFor();
  await picker.getByRole('button',{name:'返回',exact:true}).click();
  assert(Math.abs(await listView.evaluate(node=>node.scrollTop)-scrollBefore)<=1,'preview preserves the native list scroll position');
  await page.setViewportSize({width,height:850});
  await running.click();await page.waitForFunction(()=>window.__importProbe.replies.some(reply=>reply.body.action.kind==='observe'));const observed=await page.evaluate(()=>window.__importProbe.replies.find(reply=>reply.body.action.kind==='observe').value);assert.equal(observed.kind,'observed');await picker.waitFor({state:'detached'});
  await page.getByText('正在观看其他宿主中的原会话。',{exact:true}).waitFor();assert.equal((await page.evaluate(()=>window.__importProbe.calls)).filter(call=>call.home===home&&call.action.kind==='apply'&&call.action.intent==='fork').length,0,'watching never creates a silent fork');
  await open();await picker.locator(`[data-import-machine="${home}"]`).click();await picker.locator('[data-import-row][data-import-agent="dsh"]').click();await picker.locator('[data-import-error]').waitFor();assert(await picker.isVisible(),'unsupported source has explicit feedback, not a silent close');
  // Real controller against a long source catalog: one shared native viewport
  // and the existing virtualizer, no eager rendering of thousands of histories.
  await page.evaluate(home=>{window.__importProbe.longHome=home;},home);
  await picker.getByRole('button',{name:'刷新会话',exact:true}).click();await picker.locator('[data-import-row][data-import-agent="custom"]').first().waitFor();
  assert((await picker.locator('[data-import-row]').count())<80,'long catalog is windowed');
  const scroll=picker.locator('.lg-scroll-view[data-import-scroll], [data-import-scroll] .lg-scroll-view');await scroll.evaluate(node=>{node.scrollTop=node.scrollHeight;});await picker.getByText('History 1999',{exact:true}).waitFor();
  const bounds=await picker.boundingBox();assert(bounds&&bounds.x>=0&&bounds.x+bounds.width<=width+1);
  await page.waitForTimeout(500);await page.screenshot({path:`${out}/long-${width}.png`});assert.deepEqual(errors,[]);
  results.push({width,ok:true,checks:['machine first','optional agent','recent order','workspace groups','same titles remain separate','no modal or sheet','every-row read-only preview without import','preview returns to retained query and native scroll','immediate imported tab and history','reopen exact existing identity','live read-only history','no implicit fork','explicit unsupported feedback','2000-row virtualization','viewport bounds']});
 }catch(error){await page.waitForTimeout(500);await page.screenshot({path:`${out}/failed-${width}.png`});await fs.writeFile(`${out}/failed-dom-${width}.json`,JSON.stringify(await page.evaluate(()=>[...document.querySelectorAll('[data-import-preview], [data-chat-scroll], [data-chat-surface], [data-chat-timeline], [data-virtual-list], [data-chat-message], [data-chat-row]')].map(el=>({tag:el.tagName,data:{...el.dataset},rect:el.getBoundingClientRect().toJSON(),h:el.clientHeight,sh:el.scrollHeight,st:el.scrollTop,display:getComputedStyle(el).display,visibility:getComputedStyle(el).visibility,text:el.textContent.slice(0,180)}))),null,2));results.push({width,ok:false,error:error.message,errors});console.error(width,error.message);}
 await context.close();
}
await browser.close();await fs.writeFile(out+'/ui-results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(result=>!result.ok))process.exitCode=1;
