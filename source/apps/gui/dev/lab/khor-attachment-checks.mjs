import {assertComposerAlignment} from './composer-alignment-checks.mjs';
import assert from 'node:assert/strict';
import path from 'node:path';
import {checkConversationFolders} from './folder-attachment-checks.mjs';
export async function checkKhorAttachments(browser,{port,report,engine,width=390}){
 const name=`khor-attachments-${engine}-${width}`,mobile=width<500;
 const context=await browser.newContext({viewport:{width,height:844},hasTouch:mobile,isMobile:mobile});
 const page=await context.newPage(),errors=[];let observed=null;page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error)));
 const api=(command,body={})=>page.evaluate(async({command,body})=>(await fetch('/api/'+command,{method:'POST',body:JSON.stringify(body)})).json(),{command,body});
 try{
  await page.goto(`http://127.0.0.1:${port}/app/?scene=khor&machines=3`);
  await page.locator('[data-machine-chat-scroll]:visible').waitFor();
  // The shared mobile BarSeat portals the composer outside the body.
  const composer=page.locator('[data-chat-composer]:visible');await composer.waitFor();await assertComposerAlignment(page);
  await page.locator('[data-lab-add]:visible').click();await page.locator('[data-attachment-picker]:visible').waitFor();assert.equal(await page.locator('[data-lab-attachments]').count(),0,'Khor plus opens the shared picker directly');
  const picker=page.locator('[data-attachment-picker]:visible');
  const input=picker.locator('[data-files-input]');
  const chip=page.locator('[data-composer-attachment-preview]');
  if(!mobile){
   await picker.locator('[data-file-picker-cancel]').click();await picker.waitFor({state:'hidden'});
   await page.locator('[data-machine-chat]:visible').evaluate(node=>{const data=new DataTransfer();data.items.add(new File(['Retained Khor attachment'],'khor-note.txt',{type:'text/plain'}));node.dispatchEvent(new DragEvent('drop',{bubbles:true,cancelable:true,dataTransfer:data}));});
   await picker.waitFor();await picker.locator('[data-file-picker-confirm]').click();
  }else{
   await input.setInputFiles({name:'khor-note.txt',mimeType:'text/plain',buffer:Buffer.from('Retained Khor attachment')});
   await picker.locator('[data-files-selected="khor-note.txt"]').waitFor();
   assert.deepEqual((await api('__ai_preview/attachment-events')).filter(event=>event.operation!=='term_drop_forget'||event.paths?.length),[],'Selection stays private before Confirm');
   await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'hidden'});
  }
  await chip.waitFor();await picker.waitFor({state:'hidden'});
  const events=await api('__ai_preview/attachment-events');
  observed={beforeSend:events};
  assert.equal(events.filter(event=>event.operation==='khor_prompt').length,0,'Confirmed delivery never prompts before Send');
  await chip.click();
  const details=page.locator('[data-chat-box] [data-composer-attachment-details][data-expanded]');
  const selected=details.locator('[data-files-selected="khor-note.txt"]');
  await selected.locator('[data-files-open]').click();
  const preview=page.locator('[data-attachment-file]:visible');await preview.locator('.cm-content').waitFor();
  assert.match(await preview.innerText(),/Retained Khor attachment/);assert.equal(await preview.locator('[data-file-more]').count(),0);
  assert.equal(await preview.evaluate(()=>!!document.activeElement?.matches('input,textarea,[contenteditable="true"]')),false);
  await preview.locator('[data-file-back]:not([aria-hidden="true"])').click();await preview.waitFor({state:'hidden'});await selected.waitFor();
  await chip.click();await details.waitFor({state:'hidden'});
  const send=page.locator('[data-chat-box] [data-chat-send]');
  await api('__ai_preview/upload-mode',{mode:'fail'});
  await page.locator('[data-lab-add]:visible').click();await picker.locator('[data-files-input]').setInputFiles({name:'failure-note.txt',mimeType:'text/plain',buffer:Buffer.from('Controlled failed delivery')});await picker.locator('[data-file-picker-confirm]').click();await page.locator('[data-composer-attachment-preview][data-attachment-failed]').waitFor();
  assert.equal((await api('__ai_preview/attachment-events')).filter(event=>event.operation==='khor_prompt').length,0,'Failed file delivery never submits a Khor prompt');
  await api('__ai_preview/upload-mode',{mode:'ok'});await chip.click();await details.locator('[data-files-selected="failure-note.txt"]').getByRole('button',{name:'重试',exact:true}).click();
  await chip.click();await details.waitFor({state:'hidden'});
  await api('__ai_preview/upload-mode',{mode:'ok'});await send.click();await chip.waitFor({state:'hidden'});
  const sent=await api('__ai_preview/attachment-events'),prompts=sent.filter(event=>event.operation==='khor_prompt');
  assert.equal(prompts.length,1);assert.match(prompts[0].text,/khor-note.txt/);assert.match(prompts[0].text,/khor-drop/);assert(!/[0-9a-f]{64}/.test(prompts[0].text),'The attachment message shows a machine label instead of its internal ID');assert.match(prompts[0].session,/^wide\/agent-/);
  assert(sent.some(event=>event.operation==='run'&&event.kind==='khor'),'The confirmed transfer uses the Khor conversation owner');
  await page.waitForFunction(()=>document.activeElement?.matches('[data-chat-composer]'));
  assert.equal(await page.locator('[data-chat-pending-file="khor-note.txt"]').count(),0);
  await page.screenshot({path:path.join(report,name+'.png')});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}finally{await context.close();}
 const folders=errors.length?null:await checkConversationFolders(browser,{port,report,engine,width,scene:'khor'});
 if(folders)errors.push(...folders.errors);
 return {name,observed,folders,errors};
}
