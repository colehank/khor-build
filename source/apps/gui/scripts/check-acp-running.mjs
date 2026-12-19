import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import {chromium} from 'playwright-core';
// Uses the actual App Lab with an explicit fixture source. Never attaches a provider.
const base=new URL(process.env.ACP_RUNNING_BASE??'http://127.0.0.1:25000');
assert(['127.0.0.1','localhost','[::1]'].includes(base.hostname),'use an isolated local App Lab');
assert(process.env.CHECK_OUT,'CHECK_OUT must name the private evidence directory');
const out=path.resolve(process.env.CHECK_OUT);await fs.mkdir(out,{recursive:true});
const scene=name=>{const url=new URL(base);url.searchParams.set('scene',name);url.searchParams.set('data','fixture');return url.href;};
const browser=await chromium.launch({channel:'chrome',headless:true});const results=[];
const until=async(check,label)=>{const end=Date.now()+10000;while(Date.now()<end){if(await check())return;await new Promise(r=>setTimeout(r,80));}throw Error(label);};
for(const width of [1200,390,320]){
 const context=await browser.newContext({viewport:{width,height:850},colorScheme:'dark',hasTouch:width<600,isMobile:width<600});const page=await context.newPage();const errors=[];page.on('pageerror',e=>errors.push(String(e)));
 const api=(cmd,args={})=>page.evaluate(async({cmd,args})=>{const response=await fetch(location.origin+'/api/'+cmd,{method:'POST',body:JSON.stringify(args)});if(!response.ok)throw Error(await response.text());return response.json();},{cmd,args});
 try{
 await page.goto(scene('claude'));assert.equal(await page.locator('html').getAttribute('data-lab-source'),'fixture');const input=page.locator('[data-chat-input]');await input.waitFor();await page.waitForTimeout(500);
 const id='gui/ai-elements-review';await api('__ai_preview/runtime-hold',{hold:true});
 await input.fill('Original foreground');await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();await page.locator('[data-chat-stop]:not([inert]):not([inert] *)').waitFor();
 // Configuration still works during the running prompt, with actual receipt ownership.
 await api('__ai_preview/settings-hold',{hold:true});
 await page.locator('[data-lab-session-settings]:visible').click();
 const pick=page.locator('[data-menu-frame]:visible [data-option-value="sonnet"]');await pick.waitFor();assert.equal(await pick.isEnabled(),true);await pick.click();
 await until(async()=>await api('__ai_preview/settings-pending')===1,'running setting submitted');
 await until(async()=>(await page.locator('body').innerText()).includes('正在应用'),'setting pending waits for receipt');
 await api('__ai_preview/settings-hold',{hold:false});await until(async()=>!(await page.locator('body').innerText()).includes('正在应用'),'setting confirmed');
 assert((await page.locator('[data-lab-session-settings]:visible').innerText()).includes('Sonnet'));
 await api('__ai_preview/settings-clamp',{clamp:true});await page.locator('[data-lab-session-settings]:visible').click();await page.locator('[data-menu-frame]:visible [data-option-value="opus"]').click();
 await until(async()=>(await api('__ai_preview/control-calls')).filter(call=>call.operation==='set_option').length>=2,'clamped setting request');await page.waitForTimeout(400);
 assert(!(await page.locator('body').innerText()).includes('正在应用'));assert((await page.locator('[data-lab-session-settings]:visible').innerText()).includes('Sonnet'));
 assert(!(await page.locator('body').innerText()).includes('未能确认'));
 // Runtime send uses steering; it does not stop the original work.
 await input.fill('Immediate follow-up '+width);await page.locator('[data-chat-delivery]').waitFor();assert.equal(await page.locator('[data-chat-stop]:not([inert]):not([inert] *)').count(),0);
 await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();await until(async()=>(await api('__ai_preview/says')).length===2,'steer submitted');
 assert.equal((await api('__ai_preview/says'))[1].delivery,'steer');assert.equal(await input.inputValue(),'');await page.locator('[data-chat-stop]:not([inert]):not([inert] *)').waitFor();assert.equal(await page.locator('[data-queued-input]').count(),0);
 // Slash commands always queue on this v1 surface.
 await input.fill('/compact');await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();await page.locator('[data-queued-input]').waitFor();assert.equal((await api('__ai_preview/says')).at(-1).delivery,'queue');
 await page.locator('[data-queued-input]').getByRole('button',{name:'编辑',exact:true}).click();await until(async()=>await input.inputValue()==='/compact','queue edit restores draft');assert.equal(await page.locator('[data-queued-input]').count(),0);
 await input.fill('Queued follow-up '+width);await page.locator('[data-chat-delivery]').click();await page.getByRole('menuitemradio',{name:'本轮结束后发送',exact:true}).click();await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();await page.locator('[data-queued-input]').waitFor();
 const token=await page.locator('[data-queued-input]').getAttribute('data-queued-input');
 assert(!(await page.locator('[data-chat-scroll]').innerText()).includes('Queued follow-up '+width),'queued input must not appear as sent transcript');
 if(width===1200){
   await page.locator('[data-row="gui/ai-elements-plan"] [data-row-open]').click();await page.locator('[data-row="gui/ai-elements-review"] [data-row-open]').click();await page.locator(`[data-queued-input="${token}"]`).waitFor();
 }
 assert.equal(await input.inputValue(),'');await page.screenshot({path:`${out}/queued-${width}.png`});
 await page.locator('[data-queued-input]').getByRole('button',{name:'取消',exact:true}).click();await until(async()=>await page.locator('[data-queued-input]').count()===0,'cancel removes queued input');
 await input.fill('Dispatch once '+width);await page.locator('[data-chat-delivery]').click();await page.getByRole('menuitemradio',{name:'本轮结束后发送',exact:true}).click();await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();await page.locator('[data-queued-input]').waitFor();
 await api('__ai_preview/runtime-finish',{id});await until(async()=>await page.locator('[data-queued-input]').count()===0,'end dispatch drains queue');
 // Unknown outcome stays recoverable and is never replayed by the UI.
 await input.fill('Unknown delivery '+width);await page.locator('[data-chat-delivery]').click();await page.getByRole('menuitemradio',{name:'立即发送',exact:true}).click();await api('__ai_preview/input-outcome',{outcome:'unconfirmed'});await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();
 await page.locator('[data-chat-cancelled-draft][data-reason="unconfirmed"]').waitFor();
 const unknown=(await api('__ai_preview/says')).at(-1);await api('__ai_preview/acp',{id,frames:[{kind:'unsent',token:unknown.token,miss:{kind:'unreached',machine:null,raw:'synthetic runtime transport failure'}}]});
 await page.waitForTimeout(250);await page.locator('[data-chat-cancelled-draft][data-reason="unconfirmed"]').waitFor();const count=(await api('__ai_preview/says')).length;await page.waitForTimeout(600);assert.equal((await api('__ai_preview/says')).length,count);
 assert.equal(await page.locator('[data-chat-cancelled-draft][data-reason="unconfirmed"] [data-chat-draft-add]').count(),0);
 await page.screenshot({path:`${out}/unconfirmed-${width}.png`});
 assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'no horizontal overflow');
 await page.goto(scene('plan'));await input.waitFor({state:'visible'});const pending=page.locator('[data-chat-turn-progress="confirmation"]');await pending.waitFor();
 const before=await pending.innerText();await input.fill('Wait until I answer');await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();await page.locator('[data-queued-input]').waitFor();
 assert.equal((await api('__ai_preview/says')).at(-1).delivery,'queue');assert.equal(await pending.innerText(),before);assert.equal(await input.inputValue(),'');
 await page.screenshot({path:`${out}/approval-${width}.png`});
 await page.goto(scene('claude'));await input.waitFor();await input.fill('first');await page.locator('[data-chat-send]:not([inert]):not([inert] *)').click();await page.locator('[data-chat-stop]:not([inert]):not([inert] *)').waitFor();
 await api('__ai_preview/acp',{id:'gui/ai-elements-review',frames:[{kind:'capabilities',capabilities:{}}]});await page.waitForTimeout(250);await input.fill('retained on old host');
 assert.equal(await page.locator('[data-chat-send]:not([inert]):not([inert] *)').count(),0);assert.equal(await page.locator('[data-chat-stop]:not([inert]):not([inert] *)').count(),1);
 assert.deepEqual(errors,[]);results.push({width,ok:true,sends:count,checks:['runtime configuration','canonical clamping receipt','steering','slash queue','edit','cancel','view retention','dispatch','unknown no retry','pending approval independent input','legacy host fallback','narrow touch geometry']});
 }catch(error){await page.screenshot({path:`${out}/running-failed-${width}.png`});results.push({width,ok:false,error:String(error),errors});console.error(error);}
 await context.close();
}
await fs.writeFile(out+'/running-ui-results.json',JSON.stringify(results,null,2));await browser.close();console.log(JSON.stringify(results));if(results.some(r=>!r.ok))process.exitCode=1;
