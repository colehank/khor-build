// Real App paths with the private bridge; no supplier requests.
import assert from 'node:assert/strict';
import {mkdirSync} from 'node:fs';
import {chromium} from 'playwright-core';
import {checkFanBackdrop} from "./backdrop.mjs";
const base=process.env.LAYOUT_LAB_URL??'http://localhost:23805',shots=process.env.SESSION_NAV_EVIDENCE??'/Volumes/disk0/Khor/caches/session-production-proof/fan';
mkdirSync(shots,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:process.env.PW_HEADLESS==='1'});let page;
try{
 page=await browser.newPage();const errors=[];page.on('pageerror',e=>errors.push(e.message));let checks=0;
 await page.request.get(`${base}/__ai_preview/reset`);
 const selected=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')).active);
 const settle=()=>page.evaluate(()=>Promise.all(document.getAnimations().filter(a=>Number.isFinite(a.effect?.getComputedTiming().endTime)).map(a=>a.finished.catch(()=>{}))));
 const open=async(session='gui/ai-elements-review',theme='light',keyboard='0',width=390,height=844)=>{
  await page.setViewportSize({width,height});await page.goto(`${base}/?${new URLSearchParams({bridge:new URL(base).port,labSession:session,theme,keyboard,phone:width<760?'1':'0',deck:'fan'})}`);
  await page.locator('[data-composer-text]').waitFor();if(width<760)await page.locator('[data-session-identity]').waitFor();await settle();
 };
 for(const session of ['gui/ai-elements-review','gui/codex-review','wide/all'])for(const theme of ['light','dark'])for(const keyboard of ['0','1']){
  await open(session,theme,keyboard);
  const header=page.locator('[data-session-header]'),title=header.locator('[data-session-header-title]');
  const identity=header.locator('[data-session-avatar]'),model=page.locator('[data-chat-box] [data-lab-dock-settings]');
  assert.equal(await header.locator('[data-session-identity]').getAttribute('aria-label'),'打开会话底栏：'+await title.innerText());
  assert.equal(await header.locator('[data-lab-session-settings]').count(),0);
  const material=await model.evaluate(el=>({background:getComputedStyle(el).backgroundColor,shadow:getComputedStyle(el).boxShadow}));assert.equal(material.background,'rgba(0, 0, 0, 0)');assert.equal(material.shadow,'none');
  const head=await header.boundingBox(),content=await page.locator('[data-session-content]').boundingBox(),cap=await page.locator('[data-chat-box]').boundingBox();
  const transcript=page.locator('[data-session-content] [data-band-scroll]:visible');
  const padding=await transcript.evaluate(node=>parseFloat(getComputedStyle(node).paddingTop));
  const bottomPadding=await transcript.evaluate(node=>parseFloat(getComputedStyle(node).paddingBottom));
  const pill=header.locator('[data-deck-pill]'),create=header.locator('[data-session-new]');
  const pillRect=await pill.boundingBox(),controlRect=await create.boundingBox();
  assert.equal(await header.locator('[data-lab-model-back]').count(),1,'Conversation header provides Back');
  assert(Math.abs(pillRect.height-controlRect.height)<=1,'Header identity and New share the control geometry');
  assert(Math.abs(head.y-content.y)<=1 && padding>=head.height && content.y+content.height>=cap.y+cap.height-1 && bottomPadding>=cap.height,
    'The thread scrolls behind both glass controls while its ends keep their measured clearance');
  assert.equal(await transcript.evaluate(el=>getComputedStyle(el.closest('[data-scroll-viewport]')??el).maskImage),'none','The glass header samples unmasked text behind its capsule');
  const a=await identity.boundingBox(),label=await title.boundingBox(),plus=await page.locator('[data-lab-add]').boundingBox(),field=await page.locator('[data-composer-text]').boundingBox();
  assert(a.x+a.width<=label.x&&Math.abs(a.y+a.height/2-label.y-label.height/2)<1,'Avatar and title align vertically');
  assert(field.width>cap.width*.85 && field.y+field.height<=plus.y+1,'The writing row spans the composer above its controls');
  await page.locator('[data-composer-text]').fill('这是一段换行后仍应独占完整文字空间的草稿。\n第二行继续输入。');
  await page.locator('[data-lab-compose-expanded]').waitFor();
  const expanded=await page.locator('[data-chat-box]').boundingBox(),text=await page.locator('[data-composer-text]').boundingBox(),avatar=await identity.boundingBox(),send=await page.locator('[data-chat-send]:not([inert]):visible').boundingBox(),picker=await model.boundingBox();
  const controlsTop=(await page.locator('[data-composer-actions]').boundingBox()).y;
  assert(text.y+text.height<=controlsTop+1&&text.width>expanded.width*.85,'Full-width text above controls');
  assert(picker.x+picker.width<=send.x+1&&send.x+send.width<=expanded.x+expanded.width,'Model precedes Send inside the composer');
  assert(Math.abs(avatar.y-a.y)<1&&Math.abs(cap.y+cap.height-expanded.y-expanded.height)<2,'A growing draft leaves the header and composer bottom anchored');
  await page.locator('[data-composer-text]').fill('');await page.locator('[data-lab-compose-expanded]').waitFor({state:'hidden'});
  await page.locator('[data-lab-dock-settings]').click();await page.locator('[data-session-choice="model"]').waitFor();
  assert.equal(await page.locator('[data-tab-sheet]').count(),0,'model menu is independent of navigation');
  const menu=await page.locator('[data-lab-preferences]').boundingBox(),visible=await page.evaluate(()=>visualViewport.height);assert(menu.y>=0&&menu.y+menu.height<=visible+1);
  await page.keyboard.press('Escape');await page.locator('[data-lab-preferences]').waitFor({state:'hidden'});
  await page.screenshot({animations:'disabled',path:`${shots}/${session==='wide/all'?'khor':session.includes('codex')?'codex':'claude'}-${theme}-${keyboard}.png`});checks++;
 }
 for(const [width,height] of [[320,844],[430,932],[667,375]]){
  await open('gui/codex-review','dark','1',width,height);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
  await page.locator('[data-composer-text]').fill('长草稿'.repeat(40));await page.locator('[data-lab-compose-expanded]').waitFor();
  const composer=await page.locator('[data-chat-box]').boundingBox(),visible=await page.evaluate(()=>visualViewport.height);assert(composer.y>=0&&composer.y+composer.height<=visible+1);
  await page.screenshot({animations:'disabled',path:`${shots}/width-${width}.png`});checks++;
 }
 await page.setViewportSize({width:1280,height:800});await page.locator('[data-lab-compose-input]').waitFor({state:'hidden'});
 assert.equal(await page.locator('[data-chat-box]').evaluate(el=>getComputedStyle(el).display),'flex');assert.equal(await page.locator('[data-session-header]').count(),0);assert.equal(await page.locator('[data-composer-text]').inputValue(),'长草稿'.repeat(40));checks++;
 await open('gui/codex-review','light','0',1280,800);assert.equal(await page.locator('[data-session-header], [data-lab-compose-input]').count(),0,'wide sessions omit the mobile navigation seats');
 await page.locator('[data-chat-box] [data-lab-dock-settings]').waitFor();checks++;
 await open('wide/all','dark','0',1280,800);
 const khorActions=page.locator('[data-chat-box] [data-composer-actions]');
 const policy=khorActions.getByRole('button',{name:'执行权限：逐项确认',exact:true});
 await policy.press('Enter');
 const policyInfo=page.getByRole('dialog',{name:'逐项确认',exact:true});
 await policyInfo.waitFor();await page.keyboard.press('Escape');await policyInfo.waitFor({state:'hidden'});
 assert(await khorActions.locator('[data-lab-dock-settings]').isVisible());checks++;
 await open();assert.equal(await page.locator('[data-lab-effort]').textContent(),'标准');
 await page.locator('[data-lab-dock-settings]').click();await page.getByRole('menuitem',{name:/推理强度/}).click();await page.locator('[data-option-value="deep"]').click();await page.locator('[data-lab-preferences]').waitFor({state:'hidden'});
 await page.waitForFunction(()=>document.querySelector('[data-lab-effort]')?.textContent==='深入');checks++;
 await open('wide/all');await page.waitForFunction(()=>document.querySelector('[data-lab-effort]')?.textContent==='中');
 await page.locator('[data-lab-dock-settings]').click();await page.getByRole('menuitem',{name:/推理强度/}).click();await page.locator('[data-option-value="high"]').click();await page.keyboard.press('Escape');
 await page.waitForFunction(()=>document.querySelector('[data-lab-effort]')?.textContent==='高');checks++;
 assert.equal(await page.locator('[data-session-header] [data-lab-new-session]').count(),0);checks++;



 await open();await page.locator('[data-composer-text]').fill('保留 Claude 草稿');
 const identity=()=>page.locator('[data-session-identity]'),fan=()=>page.locator('[data-lab-left-fan][data-fan-placement="bottom"]');
 const pick=async id=>{
  await identity().press('ArrowDown');await page.locator('[data-tab-sheet-open="'+id+'"]').click();
  await page.waitForFunction(id=>JSON.parse(localStorage.getItem('khor.sessions.tabs')).active===id,id);
  await page.locator('[data-tab-sheet]').waitFor({state:'hidden'});
 };
 const hold=async()=>{
  const a=await identity().boundingBox(),point={x:a.x+a.width/2,y:a.y+a.height/2};
  await page.mouse.move(point.x,point.y);await page.mouse.down();await fan().waitFor();
  await checkFanBackdrop(page);
  const held=await identity().boundingBox();
  assert.deepEqual(held,a,'Previewing leaves the identity anchored');
  assert.equal(await fan().getAttribute('data-fan-selected'),await selected(),'A hold starts on the opened session');
  return point;
 };
 const steerTo=async id=>{
  const {tabs,active}=await page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')));
  const forward=(tabs.indexOf(id)-tabs.indexOf(active)+tabs.length)%tabs.length;
  const direction=forward<=tabs.length-forward?-1:1;
  const origin=await hold();
  await page.mouse.move(origin.x+direction*36,origin.y);
  await page.waitForFunction(id=>document.querySelector('[data-lab-left-fan]')?.dataset.fanSelected===id,id);
  assert.equal(await selected(),active,'Previewing keeps the current draft open');
  await page.mouse.up();await fan().waitFor({state:'hidden'});
  await page.waitForFunction(id=>JSON.parse(localStorage.getItem('khor.sessions.tabs')).active===id,id);
 };
 await pick('gui/codex-review');await page.locator('[data-composer-text]').fill('保留 Codex 草稿');await pick('gui/ai-elements-review');
 await steerTo('gui/codex-review');
 assert.equal(await page.locator('[data-composer-text]').inputValue(),'保留 Codex 草稿');checks++;
 await steerTo('gui/ai-elements-review');
 assert.equal(await page.locator('[data-composer-text]').inputValue(),'保留 Claude 草稿');checks++;
 for(const interruption of ['stationary','return','escape','pointer','multi','resize','blur']){
  const origin=await hold();
  if(interruption!=='stationary')await page.mouse.move(origin.x-36,origin.y);
  if(interruption==='return')await page.mouse.move(origin.x,origin.y);
  if(interruption==='escape')await page.keyboard.press('Escape');
  if(interruption==='pointer')await identity().dispatchEvent('pointercancel',{pointerId:1,isPrimary:true});
  if(interruption==='multi')await identity().dispatchEvent('pointerdown',{pointerId:9,isPrimary:false,pointerType:'touch',button:0});
  if(interruption==='resize')await page.setViewportSize({width:430,height:844});
  if(interruption==='blur')await page.evaluate(()=>window.dispatchEvent(new Event('blur')));
  await page.mouse.up();await fan().waitFor({state:'hidden'});
  assert.equal(await selected(),'gui/ai-elements-review');assert.equal(await page.locator('[data-mobile-content-sheet],[data-tab-sheet]').count(),0);
  assert(await identity().isVisible());checks++;
 }
 const sheet=page.locator('[data-mobile-content-sheet]');
 for(const activate of [()=>page.locator('[data-session-avatar]').click(),()=>page.locator('[data-session-header-title]').click(),()=>identity().press('Enter'),()=>identity().press('Space')]){
  await activate();await sheet.locator('[data-content-panel]').waitFor();
  assert.equal(await fan().count(),0);
  await page.keyboard.press('Escape');await sheet.waitFor({state:'hidden'});checks++;
 }
 const known=['gui/ai-elements-review','gui/codex-review','wide/all','gui/ai-elements-plan','gui/ai-elements-stream'];
 for(const count of [1,2,3,4,5]){
  await page.goto(base+'/?'+new URLSearchParams({bridge:new URL(base).port,labSession:known[0],labTabs:known.slice(0,count).join(','),phone:'1',theme:'dark'}));
  await identity().waitFor();await settle();await hold();
  const ids=await fan().locator('[data-lab-fan-session]').evaluateAll(rows=>rows.map(r=>r.dataset.labFanSession));
  assert.equal(ids.length,count);assert.equal(new Set(ids).size,count);
  assert.equal(await fan().locator('[data-selected]').getAttribute('data-lab-fan-session'),known[0]);
  assert.equal(await fan().locator('[data-lab-fan-new],[data-lab-fan-overview]').count(),2);
  await page.mouse.up();assert.equal(await selected(),known[0]);checks++;
 }
 for(const [width,height] of [[320,844],[430,932],[667,375]]){
  await open('gui/ai-elements-review','dark','1',width,height);
  await page.locator('[data-composer-text]').fill('很长的多行草稿'.repeat(60));
  const origin=await hold(),bounds=await fan().boundingBox(),header=await page.locator('[data-session-header]').boundingBox();
  const composer=await page.locator('[data-session-composer]').boundingBox();
  assert(bounds.y>=header.y+header.height-1 && bounds.x>=0 && bounds.x+bounds.width<=width+1);
  const screen=await identity().evaluate(el=>el.closest('[data-session-screen]').getBoundingClientRect().bottom);
  const candidate=await fan().locator('[data-selected]').boundingBox();
  assert(candidate.y>=bounds.y-1 && candidate.y+candidate.height<=bounds.y+bounds.height+1,'The current candidate fits above the keyboard');
  const near=await fan().locator('[data-lab-fan-new]').boundingBox(),far=await fan().locator('[data-lab-fan-overview]').boundingBox();
  const guide=await fan().locator('[data-lab-fan-neutral]').boundingBox();
  assert(candidate.y+candidate.height<=guide.y+1 && guide.y+guide.height<=Math.min(near.y,far.y)+1,'The guide and actions fit below the candidate even with the keyboard open');
  if(height>width)assert(Math.abs(bounds.y+bounds.height-composer.y)<=1,'The fan follows the top of a multiline composer');
  assert(bounds.y+bounds.height<=screen+1);
  await page.mouse.move(origin.x,Math.min(origin.y+230,screen-16));
  await fan().locator('[data-lab-fan-overview][data-active]').waitFor();
  await page.screenshot({path:shots+'/header-fan-'+width+'.png'});
  await page.mouse.move(origin.x,origin.y);await page.mouse.up();
  assert.equal(await page.locator('[data-composer-text]').inputValue(),'很长的多行草稿'.repeat(60));checks++;
 }
 await page.setViewportSize({width:1450,height:1050});await page.goto(`${base}/lab/gui-session-layout.html`);const frame=page.frameLocator('iframe');await frame.locator('[data-session-identity]').waitFor();await frame.locator('[data-composer-text]').fill('比较时保留草稿');
 for(const count of ['3','4','5']){await page.getByLabel('窗口数量',{exact:true}).selectOption(count);await frame.locator('[data-session-identity]').waitFor();assert.equal(await frame.locator('[data-composer-text]').inputValue(),'比较时保留草稿');}checks++;
 // Production layout is active without the Lab activation parameters.
 await page.setViewportSize({width:390,height:844});await page.goto(`${base}/?bridge=${new URL(base).port}&phone=1`);await page.locator('[data-session-avatar]').waitFor();assert(await page.locator('[data-session-avatar]').evaluate(e=>!e.closest('[data-chat-box]')));checks++;
 await open('wide/all');await page.locator('[data-lab-dock-settings]').click();await page.locator('[data-session-more-settings]').click();await page.getByRole('menuitem',{name:'当前会话模型',exact:true}).click();await page.locator('[data-khor-agent-config]').waitFor();assert.equal(await page.locator('[data-khor-agent-save]').isEnabled(),true);await page.locator('[data-khor-agent-save]').click();await page.locator('[data-khor-agent-config]').waitFor({state:'hidden'});await page.locator('[data-session-avatar]').waitFor();checks++;
 assert.deepEqual(errors,[]);console.log(`${checks} conversation header, held selection, cancellation, drafts and layout checks passed. Screenshots: ${shots}`);
}catch(error){if(page)await page.screenshot({path:`${shots}/failure.png`});throw error;}finally{await browser.close();}
