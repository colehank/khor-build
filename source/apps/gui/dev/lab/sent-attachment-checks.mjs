import assert from 'node:assert/strict';
import path from 'node:path';

/** Landed attachments keep their message owner and the draft disclosure UX. */
export async function checkSentAttachments(browser,{port,report,engine,width=390}){
 const errors=[],cases=[];
 for(const scene of ['gui','khor']){
  const mobile=width<500,context=await browser.newContext({viewport:{width,height:844},hasTouch:mobile,isMobile:mobile});
  const page=await context.newPage();page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error)));
  const api=(command,body={})=>page.evaluate(async({command,body})=>(await fetch('/api/'+command,{method:'POST',body:JSON.stringify(body)})).json(),{command,body});
  const chip=page.locator('[data-composer-attachment-preview]'),picker=page.locator('[data-attachment-picker]:visible');
  try{
   await page.goto(`http://127.0.0.1:${port}/app/?scene=${scene}&machines=3&data=fixture`);
   assert.equal(await page.locator('html').getAttribute('data-lab-source'),'fixture','Writable checks always use the isolated fixture');
   const input=page.locator(scene==='gui'?'[data-chat-input]:visible':'[data-chat-composer]:visible');await input.waitFor();
   const words=scene==='gui'?'检查这两个附件':'';await input.fill(words);await page.locator('[data-lab-add]:visible').click();await picker.waitFor();
   await picker.locator('[data-files-input]').setInputFiles([
    {name:'first-note.txt',mimeType:'text/plain',buffer:Buffer.from('Original attachment content')},
    {name:'second-note.txt',mimeType:'text/plain',buffer:Buffer.from('Second attachment content')},
   ]);
   await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'hidden'});
   assert.equal(await chip.getAttribute('data-attachment-count'),'2');await chip.click();
   const draft=page.locator('[data-composer-attachment-details][data-expanded]');await draft.waitFor();
   assert.equal(await draft.locator('[data-attachment-remove]').count(),2,'Draft mutation actions are retained');
   await draft.locator('[data-attachment-add]').click();await picker.waitFor();await draft.waitFor({state:'hidden'});
   assert.equal(await chip.getAttribute('data-attachment-count'),'2','Continue adding retains both GUI and Khor drafts');
   await picker.locator('[data-file-picker-cancel]').click();await picker.waitFor({state:'hidden'});await chip.click();await draft.waitFor();
   await draft.locator('[data-files-selected="first-note.txt"] [data-files-open]').click();
   const preview=page.locator('[data-attachment-file]:visible');await preview.locator('.cm-content').filter({hasText:'Original attachment content'}).waitFor();
   await preview.locator('[data-file-back]:not([aria-hidden="true"])').click();await preview.waitFor({state:'hidden'});await draft.waitFor();
   await chip.click();await draft.waitFor({state:'hidden'});assert((await input.evaluate(node=>'value' in node?node.value:node.innerText)).startsWith(words),'The original text remains before both confirmed file references');
   assert.match(await input.evaluate(node=>'value' in node?node.value:node.innerText),/first-note.txt/);assert.match(await input.evaluate(node=>'value' in node?node.value:node.innerText),/second-note.txt/);
   await page.locator('[data-chat-box] [data-chat-send]').click();await chip.waitFor({state:'hidden'});
   const message=page.locator('[data-chat-user-message]').filter({has:page.locator('[data-message-attachment-preview]')}).last(),sent=message.locator('[data-message-attachment-preview]');
   await sent.waitFor();assert.equal(await sent.getAttribute('data-attachment-count'),'2');assert.equal(await message.locator('[data-message-attachment-host]').count(),1);
   assert.equal(await message.locator('[data-chat-file]').count(),0,'Closed messages mount no old standalone cards');
   assert.equal(await page.locator('[data-message-attachment-details] [data-chat-file]').count(),0,'File facts/rows mount only after expansion');
   await sent.scrollIntoViewIfNeeded();await page.waitForTimeout(300);
   const before=await sent.boundingBox();await page.screenshot({path:path.join(report,`sent-attachments-${engine}-${width}-${scene}-closed.png`)});
   await sent.click();const details=page.locator('[data-message-attachment-details][data-expanded]');await details.waitFor();
   assert.equal(await details.locator('[data-chat-file]').count(),2);assert.equal(await details.locator('[data-attachment-remove],[data-files-send],[data-attachment-save-location]').count(),0,'Sent lists have no draft mutation or delivery actions');
   await page.waitForTimeout(300);const after=await sent.boundingBox();assert(Math.abs(before.y-after.y)<3,'Opening preserves the transcript anchor');
   const layout=await details.evaluate(node=>{
    const box=node.getBoundingClientRect(),anchor=document.getElementById(node.id)?.ownerDocument.querySelector(`[aria-controls="${node.id}"]`),scroll=anchor.closest('[data-chat-scroll],[data-machine-chat-scroll]'),r=scroll.getBoundingClientRect(),css=getComputedStyle(scroll);
    return {box:box.toJSON(),top:r.top+(parseFloat(css.scrollPaddingTop)||parseFloat(css.getPropertyValue('--band-h'))||0),bottom:r.bottom-(parseFloat(css.scrollPaddingBottom)||0)};
   });
   assert(layout.box.top>=layout.top-1&&layout.box.bottom<=layout.bottom+1,'The list clears the fixed header and composer: '+JSON.stringify(layout));
   assert(layout.box.left>=0&&layout.box.right<=width+1,'The attachment list stays within the viewport');
   await page.screenshot({path:path.join(report,`sent-attachments-${engine}-${width}-${scene}-expanded.png`)});
   await details.locator('[data-chat-file]').first().press('Escape');await details.waitFor({state:'hidden'});await page.waitForFunction(node=>node===document.activeElement,await sent.elementHandle());
   await sent.press('Enter');await details.waitFor();await page.waitForFunction(()=>document.activeElement?.matches('[data-message-attachment-details] [data-chat-file]'),'Keyboard opening focuses the first file');
   const file=details.locator('[data-chat-file]').first(),source=await file.getAttribute('data-chat-file');assert.match(source,/first-note.txt$/);
   await file.click();
   const opened=page.locator(scene==='gui'?'[data-content-visible="true"] .cm-content':'[data-file-preview] .cm-content').filter({hasText:'Original attachment content'}).first();await opened.waitFor();assert.match(await opened.textContent(),/Original attachment content/,'Sent files still open through their original source controller');
   const heights=[];
   for(let i=0;i<4;i++){await page.waitForTimeout(200);heights.push(await opened.evaluate(node=>node.closest('.cm-scroller').scrollHeight));}
   assert(Math.max(...heights)-Math.min(...heights)<=1,'Opening sent text retains a stable reading viewport');
   cases.push({scene,source,before:before.y,after:after.y,layout,opened:true});
  }catch(error){errors.push({scene,error:String(error.stack??error)});await page.screenshot({path:path.join(report,`sent-attachments-${engine}-${width}-${scene}-failure.png`)}).catch(()=>{});}
  finally{await context.close();}
 }
 return{name:`sent-attachments-${engine}-${width}`,cases,errors,passed:errors.length===0};
}
