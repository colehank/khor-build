import {assertComposerAlignment} from './composer-alignment-checks.mjs';
import {backFromConversation} from './navigation-checks.mjs';
import {checkCommandTab} from './child-command-checks.mjs';
import {writeFile} from 'node:fs/promises';
import assert from 'node:assert/strict';
import path from 'node:path';
export async function checkGuiExperience(browser,{port,report,engine}){
 const context=await browser.newContext({viewport:{width:1280,height:900}});
 const page=await context.newPage();page.setDefaultTimeout(15000);
 const errors=[];let readingAnchor=null;page.on('pageerror',error=>errors.push(String(error)));
 const api=(command,body={})=>page.evaluate(async({command,body})=>(await fetch('/api/'+command,{method:'POST',body:JSON.stringify(body)})).json(),{command,body});
 try{
  await page.goto(`http://127.0.0.1:${port}/app/?scene=gui&items=3&machines=1&short-pages&handoff`);
  const input=page.locator('[data-chat-input]:visible');await input.waitFor();await assertComposerAlignment(page);
  const attachments=page.locator('[data-composer-attachment-preview]');
  const details=page.locator('[data-composer-attachment-details][data-expanded]');
  await attachments.waitFor();
  assert.match(await attachments.innerText(),/terminal.txt/);
  await page.waitForFunction(()=>{const send=document.querySelector('[data-chat-send]');return send&&!send.disabled;});
  const actions=page.locator('[data-composer-actions]');
  for(const [first,second] of [['[data-lab-add]','[data-chat-mode-menu]'],['[data-lab-dock-settings]','[data-chat-send]']]){
   const a=await actions.locator(first).boundingBox(),b=await actions.locator(second).boundingBox();
   const gap=await actions.evaluate(row=>parseFloat(getComputedStyle(row).columnGap));
   assert(Math.abs(b.x-a.x-a.width-gap)<1,'Permission and model controls sit beside their respective actions');
  }
  for(const selector of ['[data-chat-mode-menu]','[data-lab-dock-settings]']){
   assert.equal(await actions.locator(selector).evaluate(button=>getComputedStyle(button).backgroundColor),'rgba(0, 0, 0, 0)');
  }
  assert.equal(await input.evaluate(node=>'value' in node?node.value:node.innerText),'','A document alone offers Send without dummy text');
  await input.fill('Draft belongs to the original session');
  await api('__ai_preview/upload-mode',{mode:'fail'});
  await page.locator('[data-lab-add]').click();
  const picker=page.locator('[data-attachment-picker]:visible');
  await picker.locator('[data-files-input]').setInputFiles({name:'failed.txt',mimeType:'text/plain',buffer:Buffer.from('synthetic attachment')});
  await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'hidden'});
  // Confirmed transfers fail before Send and keep the whole draft blocked.
  await page.locator('[data-composer-attachment-preview][data-attachment-failed]').waitFor();
  assert.match(await attachments.innerText(),/失败/);
  assert.equal(await page.locator('[data-chat-send]').isDisabled(),true,'An upload failure blocks the entire send, including keyboard Enter');
  await input.press('Enter');assert.equal((await api('__ai_preview/says')).length,0);
  const original='gui/ai-elements-review',other='gui/ai-elements-plan';
  await page.locator(`[data-session-tabs] [data-tab-open="${other}"]`).click();
  await page.locator(`[data-session-tabs] [data-tab-open="${original}"]`).click();
  await page.locator('[data-composer-attachment-preview][data-attachment-failed]').waitFor();
  assert.match(await input.evaluate(node=>'value' in node?node.value:node.innerText),/^Draft belongs to the original session/);assert.match(await input.evaluate(node=>'value' in node?node.value:node.innerText),/failed.txt/);
  assert.equal(await details.count(),0);
  const composer=page.locator('[data-chat-box]');
  const collapsed=await composer.boundingBox();
  const collapseArrow=attachments.locator('[data-attachment-toggle-label] > svg');
  assert.equal(await collapseArrow.count(),0);
  const movingCovers=attachments.evaluate(button=>new Promise(resolve=>{
   button.addEventListener('click',()=>requestAnimationFrame(()=>{
    resolve([...button.querySelectorAll('[data-attachment-chip-face]')].map(face=>
     face.getAnimations().some(animation=>{
      const frames=animation.effect.getKeyframes();
      return frames[0]?.transform!==frames.at(-1)?.transform;
     })));
   }),{once:true});
  }));
  await attachments.click();
  assert.deepEqual(await movingCovers,[true,true],'Both original covers travel from the pile to their previews');
  assert.equal(await attachments.getAttribute('aria-expanded'),'true');
  assert(await collapseArrow.isVisible());
  assert.equal(await page.locator('[data-chat-box] [data-composer-attachment-details][data-expanded]').count(),1);
  assert.deepEqual(await composer.boundingBox(),collapsed,'Expanding attachments leaves the composer in place');
  const unfolded=await details.boundingBox();
  assert.equal(unfolded.x,collapsed.x,'Attachment details align to the left edge of the composer');
  assert(unfolded.y+unfolded.height<collapsed.y,'Attachment details unfold above the composer');
  assert.equal(await page.getByRole('dialog').count(),0,'Expanding the attachments keeps the conversation interactive');
  const rows=details.getByRole('list',{name:'已选附件'}).locator('[data-attachment-row]:not(:has([data-attachment-add]))');
  assert.equal(await rows.count(),2);assert.equal(await details.locator('[data-attachment-add]').count(),1);
  const firstRow=await rows.first().boundingBox(),secondRow=await rows.last().boundingBox();
  const destination=details.locator('[data-attachment-save-location]');
  assert.equal(firstRow.x,secondRow.x);
  assert(secondRow.y>=firstRow.y+firstRow.height,'Files unfold vertically');
  assert((await destination.boundingBox()).y>=secondRow.y+secondRow.height,'The destination follows the files');
  assert.match(await destination.innerText(),/发送到/);
  const failed=details.locator('[data-chat-pending-file="failed.txt"]');
  assert.match(await failed.innerText(),/20 B/);
  await failed.getByRole('button',{name:'重试',exact:true}).waitFor();assert.match(await failed.innerText(),/失败/);
  await details.locator('[data-chat-doc]').waitFor();
  await failed.locator('[data-files-select]').click();
  await input.click();await details.waitFor({state:'hidden'});
  assert.equal(await collapseArrow.count(),0);
  assert(await input.evaluate(field=>field===document.activeElement),'The outside click also focuses the composer');
  await page.waitForFunction(()=>{const send=document.querySelector('[data-chat-send]');return send&&!send.disabled;});
  // Read older pages using a real reader gesture, without touching Load older.
  const scroll=page.locator('[data-chat-scroll]:visible');await scroll.hover();
  for(let index=0;index<5;index++){await page.mouse.wheel(0,-1600);await page.waitForTimeout(200);}
  await page.waitForFunction(()=>!!document.querySelector('[data-chat-tool], [data-chat-activity-preview]'));
  const thumbnail=page.locator('[data-chat-media-preview]');await thumbnail.waitFor();
  const thumbnailBox=await thumbnail.boundingBox();await thumbnail.click();
  await page.getByRole('dialog').waitFor();const preview=page.getByRole('dialog').locator('img');
  assert.equal(await preview.evaluate(image=>image.complete&&image.naturalWidth>0),true);
  assert((await preview.boundingBox()).width>thumbnailBox.width,'The image viewer enlarges the thumbnail instead of using the small question-dialog width');
  const viewer=await page.getByRole('dialog').boundingBox(),viewport=page.viewportSize();
  assert(viewer.x>=0&&viewer.y>=0&&viewer.x+viewer.width<=viewport.width&&viewer.y+viewer.height<=viewport.height,'The shared preview stays inside the visible viewport');
  await page.keyboard.press('Escape');
  const anchor=await page.locator('[data-chat-scroll]').evaluate(element=>{
   const top=element.getBoundingClientRect().top,node=[...element.querySelectorAll('[data-history-key]')].find(node=>node.getBoundingClientRect().bottom>top);
   return {key:node.dataset.historyKey,top:node.getBoundingClientRect().top-top};
  });
  await page.locator(`[data-session-tabs] [data-tab-open="${other}"]`).click();
  await page.locator(`[data-session-tabs] [data-tab-open="${original}"]`).click();
  readingAnchor=anchor;
  await page.waitForFunction(anchor=>{
   const root=document.querySelector('[data-chat-scroll]'),node=[...root.querySelectorAll('[data-history-key]')].find(node=>node.dataset.historyKey===anchor.key);
   return node&&Math.abs(node.getBoundingClientRect().top-root.getBoundingClientRect().top-anchor.top)<3;
  },anchor);
  await page.locator('[data-chat-message] [data-message-actions]').first().waitFor();
  await page.locator('[data-lab-session-settings]:visible').click();
  assert.equal(await page.locator('[data-lab-preferences] [data-history-find-open],[data-lab-preferences] [data-history-readable-export]').count(),0,'Conversation menus do not contain the removed find/export entries');
  await page.keyboard.press('Escape');
  await page.locator('[data-lab-preferences]').waitFor({state:'hidden'});
  await input.press(await page.evaluate(()=>/Mac|iPhone|iPad/.test(navigator.userAgent))?'Meta+f':'Control+f');
  await page.locator('[data-history-search] input').waitFor();
  await page.waitForFunction(()=>document.activeElement?.matches('[data-history-search] input'));
  await page.screenshot({path:path.join(report,`gui-experience-${engine}.png`)});
  await page.keyboard.press('Escape');
  await api('__ai_preview/settings-hold',{hold:true});
  await page.locator('[data-lab-session-settings]:visible').click();
  await page.locator('[data-option-value="claude-opus-4-6"]').click();
  await page.getByRole('status').filter({hasText:'正在应用模型'}).waitFor();
  assert((await page.locator('[data-lab-session-settings]:visible').innerText()).includes('Sonnet'),'Queued transport does not replace the canonical model');
  assert.equal(await api('__ai_preview/settings-pending'),1,'Only one model change is in flight');
  await api('__ai_preview/settings-hold',{hold:false});
  await page.waitForFunction(()=>document.querySelector('[data-lab-session-settings]')?.textContent.includes('Opus'));
  await page.getByRole('status').filter({hasText:'正在应用模型'}).waitFor({state:'detached'});
  await page.keyboard.press('Escape');
  await api('__ai_preview/settings-refuse',{refuse:true});
  await page.locator('[data-lab-session-settings]:visible').click();
  await page.locator('[data-option-value="claude-sonnet-4-6"]').click();
  const refusal=page.getByRole('alert').filter({hasText:'未能确认模型'});await refusal.waitFor();
  assert((await page.locator('[data-lab-session-settings]:visible').innerText()).includes('Opus'),'A correlated refusal preserves the authoritative value');
  await api('__ai_preview/settings-refuse',{refuse:false});await refusal.getByRole('button',{name:'重试'}).click();
  await refusal.waitFor({state:'detached'});
  await page.waitForFunction(()=>document.querySelector('[data-lab-session-settings]')?.textContent.includes('Sonnet'));
  await page.keyboard.press('Escape');
  await api('__ai_preview/poll-mode',{mode:'fail'});
  await page.locator('[data-session-tabs] [data-tab-notice="rejoin"]').waitFor();
  assert.match(await input.evaluate(node=>'value' in node?node.value:node.innerText),/^Draft belongs to the original session/);
  await api('__ai_preview/poll-mode',{mode:'ok'});
  await page.locator('[data-session-tabs] [data-tab-notice="rejoin"]').waitFor({state:'detached'});
  assert.equal((await api('__ai_preview/says')).length,0,'Reconnect only resumes reads; it never resends a prompt');
  await api('__ai_preview/upload-mode',{mode:'ok'});
  await page.locator('[data-lab-add]').click();await picker.waitFor();await picker.locator('[data-files-input]').setInputFiles({name:'notes.txt',mimeType:'text/plain',buffer:Buffer.from('This selected file can be previewed.')});await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'hidden'});
  await attachments.click();
  const card=details.locator('[data-chat-pending-file="notes.txt"]');
  await card.waitFor();assert.equal((await api('__ai_preview/attachment-events')).filter(event=>event.operation==='chat_put'&&event.name==='notes.txt').length,0,'A picked file remains local until explicit Send');
  await card.locator('[data-files-open]').click();
  const file=page.locator('[data-attachment-file]:visible');
  await file.waitFor();
  await file.locator('.cm-content').waitFor();
  assert.equal(await file.locator('.cm-content').innerText(),'This selected file can be previewed.');
  await file.locator('[data-file-back]:not([aria-hidden="true"])').click();
  await file.waitFor({state:'hidden'});
  await card.waitFor();
  await attachments.click();await details.waitFor({state:'hidden'});
  await page.locator('[data-chat-send]').click();
  await page.waitForFunction(()=>document.activeElement?.matches('[data-chat-input]'));
  await attachments.waitFor({state:'detached'});
  assert.deepEqual(errors,[]);
  return {name:`GUI composer and reader ${engine}`,passed:true,errors};
 }catch(error){
  errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`gui-experience-${engine}-failure.png`)}).catch(()=>{});
  const reading=await page.locator('[data-chat-scroll]').evaluate(root=>({top:root.scrollTop,height:root.scrollHeight,viewport:root.clientHeight,
   items:[...root.querySelectorAll('[data-history-key]')].map(node=>({key:node.dataset.historyKey,top:node.getBoundingClientRect().top-root.getBoundingClientRect().top,text:node.textContent.slice(0,120)}))})).catch(()=>null);
  await writeFile(path.join(report,`gui-experience-${engine}-failure.json`),JSON.stringify({readingAnchor,reading,errors},null,2));
  return {name:`GUI composer and reader ${engine}`,passed:false,errors};
 }finally{await context.close();}
}

export async function checkWorkspaceSessions(browser,{port,report,engine,mobile=false,khor=false}){
 const viewport=mobile?{width:390,height:844}:{width:1500,height:900};
 const context=await browser.newContext({viewport,isMobile:mobile,hasTouch:mobile});
 const page=await context.newPage();page.setDefaultTimeout(15000);const errors=[];page.on('pageerror',error=>errors.push(String(error)));
 try{
  await page.goto(`http://127.0.0.1:${port}/app/?scene=workspace&items=3&machines=1`);
  if(mobile){await page.locator('[data-ws-mid] [data-session-bar] [data-back]:visible').waitFor();await page.locator('[data-ws-mid] [data-session-bar] [data-back]:visible').click();}
  const nav=page.locator('[data-workspace-navigation][data-seat="workspace"]');await nav.waitFor();
  await nav.locator('[role="radio"][data-workspace-view="sessions"]').click();
  const rows=page.locator('[data-ws-sessions-list] [data-row-open]');if(khor)await page.locator('[data-ws-sessions-list] [data-row="wide/all"] [data-row-open]').click();else await rows.first().click();
  if(khor){
   await page.locator('[data-ws-sessions] [data-machine-chat-scroll]:visible').waitFor();
   if(mobile)await backFromConversation(page);
   await page.locator('[data-ws-sessions-list] [data-side-disclosure="wide/all"]').click();
   await page.locator('[data-ws-sessions-list] [data-child-task-row="fixture-run/fixture-child-0"]').click();
   const child=page.locator('[data-ws-sessions] [data-child-session]:visible');
   await child.locator('[data-child-session-message]').first().waitFor();
   assert.match(await child.innerText(),/3 checks passed/);
   assert.equal(await page.locator('[role="dialog"]:visible').count(),0);
   assert.equal(await page.locator('[data-chat-input]:visible,[data-chat-send]:visible').count(),0);
   const scopes=await page.evaluate(()=>Object.entries(localStorage).filter(([key])=>key.startsWith('khor.workspace.sessions.')).map(([,value])=>JSON.parse(value)));
   assert(scopes.some(scope=>scope.tabs.includes('wide/all')&&scope.tabs.some(id=>id.startsWith('delegated-session:'))),'The readonly child joins this workspace tab scope');
   if(mobile){
    await page.locator('[data-ws-sessions] [data-session-screen][data-deck-at="bottom"] [data-session-bar]:visible').waitFor();
    assert.equal(await page.locator('[data-ws-back]:visible').count(),0,'The session frame owns mobile navigation without an extra workspace back header');
    assert.equal(await page.locator('[data-side-l0]:visible').count(),0,'Workspace session frames suppress the landing search header just like main sessions');
   }
   else assert.equal(await page.locator('[data-workspace-session-tabs] [data-tab-open^="delegated-session:"]').count(),1);
   await page.screenshot({path:path.join(report,`workspace-child-${mobile?'mobile':'desktop'}-${engine}.png`)});
   await page.locator('[data-child-session-parent]:visible').click();
   await child.waitFor({state:'detached'});
   await page.locator('[data-ws-sessions] [data-machine-chat-scroll]:visible').waitFor();
   if(mobile){
    await backFromConversation(page);
    await page.locator('[data-ws-sessions-list] [data-side-disclosure="wide/all"]').click();
   }
   await checkCommandTab(page,{report,name:`workspace-${mobile?'mobile':'desktop'}-${engine}`,mobile,workspace:true});
   if(!mobile){assert.deepEqual(errors,[]);return {name:`workspace readonly child tab ${engine}`,passed:true,errors};}
  }
  if(mobile){
   await page.locator(khor?'[data-ws-sessions] [data-machine-chat]':'[data-ws-sessions] [data-chat-input]').waitFor();
   await page.locator('[data-ws-sessions] [data-session-header]').waitFor();
   assert.equal(await page.locator('[data-workspace-session-tabs]:visible').count(),0);
   await page.evaluate(session=>window.dispatchEvent(new CustomEvent('khor:open-path',{detail:{machine:'',path:'/preview/project/README.md',dir:false,line:null,session}})),khor?'wide/all':'gui/ai-elements-review');
   await page.locator('[data-content-visible="true"] [data-file-page]').waitFor();
   const deck=page.locator('[data-content-visible="true"] [data-file-deck]');
   await deck.locator('[data-file-pill] [data-deck-band]').waitFor();
   // FilePage supplies the production file deck; it is not a second
   // SessionScreen. Wait for the sheet's entrance before checking reachability.
   await page.waitForFunction(()=>{
    const pill=document.querySelector('[data-content-visible="true"] [data-file-pill]');
    if(!pill)return false;const r=pill.getBoundingClientRect();
    return r.width>0&&r.height>0&&r.top>=0&&r.bottom<=innerHeight;
   });
   assert.equal(await deck.count(),1,'Workspace session files keep one reachable bottom content pill');
   assert.equal(await page.locator('[data-content-tabs]:visible').count(),0,'Mobile content never duplicates a desktop top tab strip');
   assert.deepEqual(page.viewportSize(),viewport);assert.deepEqual(errors,[]);
   await page.screenshot({path:path.join(report,`workspace-sessions-mobile-${engine}${khor?"-khor":""}.png`)});
   return {name:`workspace shared mobile session ${engine}${khor?" khor":""}`,passed:true,errors};
  }
  await page.locator('[data-workspace-session-tabs]').waitFor();
  const id=await page.locator('[data-workspace-session-tabs] [data-tab-open]').first().getAttribute('data-tab-open');
  await page.locator(`[data-workspace-session-tabs] [data-tab-open="${id}"]`).click();
  await page.locator('[data-session-content-head]').waitFor();
  await page.locator('[data-ws-sessions] [data-session-primary] [data-lab-session-settings]').waitFor();
  assert.equal(await page.locator('[data-ws-sessions] [data-lab-session-settings]:visible').count(),1,'Workspace settings stay in their own shared session header');
  const readGeometry=()=>page.evaluate(()=>{
   const box=element=>{const r=element.getBoundingClientRect();return {top:r.top,height:r.height,width:r.width,left:r.left,right:r.right};};
   const session=document.querySelector('[data-workspace-session-tabs]'),content=document.querySelector('[data-session-content-head]');
   return {session:box(session.closest('[data-region-head]')),content:box(content.closest('[data-region-head]')),nested:session.contains(content),titles:document.querySelectorAll('[data-ws-sessions] [data-detail-header]').length};
  });
  const oldStyle=await page.addStyleTag({content:'[data-session-primary],[data-ws-sessions]{min-width:0!important}'});
  const oldGeometry=await readGeometry();
  assert(oldGeometry.session.width<200,'Removing the two column floors reproduces the squeezed-away session');
  await oldStyle.evaluate(element=>element.remove());
  const geometry=await readGeometry();
  assert(geometry.session.width>=200&&geometry.content.width>=200,`Both workspace columns must remain usable: ${JSON.stringify(geometry)}`);
  assert(!geometry.nested&&geometry.content.left>=geometry.session.right-1);
  assert(Math.abs(geometry.session.top-geometry.content.top)<=1&&Math.abs(geometry.session.height-geometry.content.height)<=1);
  assert.equal(geometry.titles,0,'Workspace sessions use the same tab header without an extra detail title');
  assert.deepEqual(page.viewportSize(),{width:1500,height:900});assert.deepEqual(errors,[]);
  await page.screenshot({path:path.join(report,`workspace-sessions-${engine}.png`)});
  return {name:`workspace shared session frame ${engine}`,passed:true,geometry,errors};
 }catch(error){await page.screenshot({path:path.join(report,`workspace-sessions-${mobile?"mobile":"desktop"}-${engine}-failure.png`)}).catch(()=>{});throw error;}finally{await context.close();}
}
