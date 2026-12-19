import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import {chromium,webkit} from 'playwright-core';
import {confirmedAttachmentChecks,browserUploadChecks} from './fixtures/confirmed-attachment-checks.mjs';
import {fileReferenceChecks} from './fixtures/file-reference-checks.mjs';

// Exercises the production App against explicitly isolated ACP announcements.
const base=new URL(process.env.ACP_RUNNING_BASE??'http://127.0.0.1:25000');
assert(['127.0.0.1','localhost','[::1]'].includes(base.hostname),'use the isolated local App Lab');
assert(process.env.CHECK_OUT,'CHECK_OUT must name the private evidence directory');
const out=path.resolve(process.env.CHECK_OUT);await fs.mkdir(out,{recursive:true});
const scene=name=>{const url=new URL(base);url.searchParams.set('scene',name);url.searchParams.set('data','fixture');return url.href;};
const browser=process.env.COMPLETION_BROWSER==='webkit'?await webkit.launch({headless:true}):await chromium.launch({channel:'chrome',headless:true}),results=[];
const until=async(check,label)=>{const end=Date.now()+5000;while(Date.now()<end){if(await check())return;await new Promise(resolve=>setTimeout(resolve,50));}throw Error(label);};
for(const width of process.env.COMPLETION_WIDTHS?process.env.COMPLETION_WIDTHS.split(',').map(Number):[1200,390,320]){
 const context=await browser.newContext({viewport:{width,height:850},hasTouch:width<600,isMobile:width<600,colorScheme:'dark'});
 const page=await context.newPage();page.setDefaultTimeout(4000);const errors=[];page.on('pageerror',e=>errors.push(String(e)));
 const api=(cmd,args={})=>page.evaluate(async({cmd,args})=>{const r=await fetch(location.origin+'/api/'+cmd,{method:'POST',body:JSON.stringify(args)});if(!r.ok)throw Error(await r.text());return r.json();},{cmd,args});
 const publish=commands=>api('__ai_preview/acp',{id:'gui/ai-elements-review',frames:[{kind:'note',update:{update:{sessionUpdate:'available_commands_update',availableCommands:commands}}}]});
 try{
  await page.goto(scene('claude'));assert.equal(await page.locator('html').getAttribute('data-lab-source'),'fixture');
  const input=page.locator('[data-chat-input]'),menu=page.locator('[data-slash-menu]');await input.waitFor();await input.fill('/');
  await menu.waitFor();assert.equal(await input.getAttribute('aria-expanded'),'true');
  assert.equal(await menu.getByRole('option').count(),2);
  const initialBounds=await menu.boundingBox();assert(initialBounds&&initialBounds.x>=0&&initialBounds.y>=0&&initialBounds.x+initialBounds.width<=width+1);await page.screenshot({path:`${out}/initial-commands-${width}.png`});
  await input.press('ArrowDown');await input.press('ArrowUp');await input.press('Enter');
  assert.equal(await input.inputValue(),'/compact ');assert.equal(await menu.count(),0);assert.equal((await api('__ai_preview/says')).length,0,'choosing a command must not execute it');
  await input.fill('/RE');await page.locator('[data-slash-item="review"]').waitFor();await input.press('Tab');assert.equal(await input.inputValue(),'/review ');
  await input.fill('/co');await page.locator('[data-slash-item="compact"]').click();assert.equal(await input.inputValue(),'/compact ');assert(await input.evaluate(el=>el===document.activeElement));
  await input.fill('/compact recent changes');assert.equal(await menu.count(),0);await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();
  assert.equal((await api('__ai_preview/says')).at(-1).text,'/compact recent changes');assert.equal((await api('__ai_preview/says')).at(-1).delivery,undefined);
  await publish([{name:'session',description:'示例：会话信息'}]);await input.fill('/');await page.locator('[data-slash-item="session"]').waitFor();assert.equal(await menu.getByRole('option').count(),1);
  if(width===1200){
   await page.locator('[data-row="gui/ai-elements-plan"] [data-row-open]').click();await input.fill('/');await page.locator('[data-slash-item="compact"]').waitFor();assert.equal(await page.locator('[data-slash-item="session"]').count(),0);
   await page.locator('[data-row="gui/ai-elements-review"] [data-row-open]').click();await input.fill('/');await page.locator('[data-slash-item="session"]').waitFor();assert.equal(await page.locator('[data-slash-item="compact"]').count(),0,'reattach uses the current announcement');
  }
  const bounds=await menu.boundingBox();assert(bounds&&bounds.x>=0&&bounds.y>=0&&bounds.x+bounds.width<=width+1);await page.screenshot({path:`${out}/commands-${width}.png`});
  await publish([]);await menu.waitFor({state:'detached'});assert.equal(await input.getAttribute('aria-expanded'),'false');
  await page.goto(scene('codex'));await input.waitFor();await input.fill('/');await page.locator('[data-slash-item="review"]').waitFor();assert.equal(await menu.getByRole('option').count(),1);assert.equal(await page.locator('[data-slash-item="compact"]').count(),0);
  await input.fill('$');await page.locator('[data-slash-item="$build"]').waitFor();assert.equal(await menu.getByRole('option').count(),2);assert(!(await menu.innerText()).includes('/$'));
  await input.fill('$bu');await input.press('Tab');assert.equal(await input.inputValue(),'$build ');assert.equal((await api('__ai_preview/says')).length,0);
  await input.fill('先用 $bu 再检查');await input.evaluate(el=>el.setSelectionRange(5,5));await input.press('ArrowRight');await page.locator('[data-slash-item="$build"]').click();
  assert.equal(await input.inputValue(),'先用 $build 再检查');assert.equal(await input.evaluate(el=>el.selectionStart),10);assert.equal((await api('__ai_preview/says')).length,0);
  await input.evaluate(el=>el.setSelectionRange(5,5));await input.press('ArrowRight');await page.locator('[data-slash-item="$build"]').click();
  assert.equal(await input.inputValue(),'先用 $build 再检查');assert.equal(await input.evaluate(el=>el.selectionStart),10,'unchanged completion still restores the caret');
  await input.fill('$bu');await menu.waitFor();await input.press('Escape');assert.equal(await input.inputValue(),'$bu');await menu.waitFor({state:'detached'});
  await input.fill('@browser');assert.equal(await input.inputValue(),'@browser','unselected references remain literal text');
  await input.fill('$bu');await menu.waitFor();assert.equal(await menu.getByRole('option').count(),1,'editing reopens a dismissed query');
  // The live Codex review entry can be mounted to an intentionally read-only
  // imported snapshot. Exercise the shared sender on a writable fixture.
  await page.goto(scene('claude'));await input.waitFor();await publish([{name:'$build',description:'示例：已公告技能'}]);
  await input.fill('$bu');await page.locator('[data-slash-item="$build"]').click();assert.equal(await input.inputValue(),'$build ');
  // A locally mounted snapshot may own the fixture send route. Observe its
  // actual HTTP admission instead of assuming that route's diagnostic array.
  await page.evaluate(()=>{window.__commandSends=[];const fetch=window.fetch;window.fetch=async(input,init)=>{
   const request=new Request(input,init),response=await fetch(input,init);
   if(new URL(request.url).pathname==='/api/chat_say')window.__commandSends.push({body:await request.json(),ok:response.ok});
   return response;
  };});
  await input.fill('$build 检查构建');await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();await until(()=>page.evaluate(()=>window.__commandSends.some(say=>say.ok&&say.body.text==='$build 检查构建')),'skill invocation reaches the actual send route');
  await page.goto(scene('claude'));await input.waitFor();
  const referenceSession=(await api('sessions',{by:'recent'})).find(row=>row.id==='gui/ai-elements-review');assert(referenceSession);
  const referenceProof=await fileReferenceChecks(page,input,{machine:referenceSession.source?referenceSession.home:'',root:referenceSession.doing?.cwd||referenceSession.place||'',screenshot:`${out}/file-references-${width}.png`});
  const transferProof=await confirmedAttachmentChecks(page,input,{machine:referenceSession.source?referenceSession.home:'',screenshot:`${out}/confirmed-transfer-${width}.png`});
  const browserUploadProof=width===1200?await browserUploadChecks(page):undefined;
  await page.goto(scene('plan'));await input.waitFor();const pending=page.locator('[data-chat-turn-progress="confirmation"]');await pending.waitFor();const question=await pending.innerText();
  await input.fill('/');await menu.waitFor();await page.locator('[data-slash-item="compact"]').click();assert.equal(await pending.innerText(),question);assert.deepEqual(await api('__ai_preview/answers'),[]);
  await page.screenshot({path:`${out}/pending-commands-${width}.png`});assert.deepEqual(errors,[]);
  results.push({width,ok:true,referenceProof,transferProof,browserUploadProof,checks:['initial publication','prefix filtering','keyboard and pointer completion without send','arguments via normal prompt','replacement and clear','provider-specific announcement','$ skills preserve invocation','inline caret replacement','Escape preserves draft','explicit @ file fallback','quoted paths and folder deduplication','bounded listing reuse and stale replies','listing failure and literal @ text',...(width===1200?['reattach and session isolation']:[]),'pending approval independent completion','menu viewport bounds']});
 }catch(error){await page.screenshot({path:`${out}/failed-${width}.png`});results.push({width,ok:false,error:String(error),errors});console.error(String(error));}
 await context.close();
}
await fs.writeFile(out+'/command-ui-results.json',JSON.stringify(results,null,2));await browser.close();console.log(JSON.stringify(results));if(results.some(r=>!r.ok))process.exitCode=1;
