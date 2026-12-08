import assert from 'node:assert/strict';
import path from 'node:path';
import {readFile} from 'node:fs/promises';

/** Session drafts use real FilePage/Office readers, not a screenshot mock. */
export async function checkSessionFilePreviews(browser,{port,report,engine,width=1200}){
 const mobile=width<500,name=`session-file-preview-${engine}-${width}`;
 const context=await browser.newContext({viewport:{width,height:900},hasTouch:mobile,isMobile:mobile});
 const page=await context.newPage(),errors=[],evidence={width,office:[]};page.setDefaultTimeout(15000);
 page.on('pageerror',error=>errors.push(String(error.stack??error)));
 page.on('response',response=>{if(response.status()>=400&&/render-worker|_parser_bg\.wasm/.test(response.url()))errors.push(`${response.status()} ${response.url()}`);});
 const details=page.locator('[data-composer-attachment-details][data-expanded]');
 const preview=page.locator('[data-attachment-file]:visible');
 const showDetails=async()=>{if(!await details.count())await page.locator('[data-composer-attachment-preview]').click();};
 const stable=async()=>{
  const samples=[];
  for(let i=0;i<4;i++){
   await page.waitForTimeout(200);
   samples.push(await preview.locator('.cm-scroller').evaluate(node=>{
    const owner=node.closest('.lg-modal-body')??node.closest('[data-content-overlay]');
    return {height:node.clientHeight,scroll:node.scrollHeight,ownerHeight:owner.clientHeight,ownerScroll:owner.scrollHeight};
   }));
  }
  assert(samples.every(sample=>sample.height>100&&sample.ownerScroll<=sample.ownerHeight+1),'The reader owns a bounded viewport, without a second outer scrollbar');
  assert(Math.max(...samples.map(sample=>sample.scroll))-Math.min(...samples.map(sample=>sample.scroll))<=1,`Four text lines cannot keep lengthening the scrollbar: ${JSON.stringify(samples)}`);
  return samples.at(-1);
 };
 try{
  await page.goto(`http://127.0.0.1:${port}/?scene=gui&data=fixture`);
  await page.locator('[data-chat-input]:visible').fill('保留草稿');
  await page.locator('[data-chat-file-input]').setInputFiles({name:'four-lines.txt',mimeType:'text/plain',buffer:Buffer.from('one\ntwo\nthree\nfour')});
  await showDetails();await details.locator('[data-attachment-add]').click();
  await page.locator('[data-attachment-picker]:visible').waitFor();
  assert.equal(await details.count(),0,'Continue adding closes the disclosure before opening the shared picker');
  const plus=page.locator('[data-lab-add]:visible');assert.equal(await plus.getAttribute('aria-expanded'),'true');
  assert.equal(await page.locator('[data-composer-attachment-preview]').getAttribute('data-attachment-count'),'1');
  assert.equal(await page.locator('[data-chat-input]:visible').inputValue(),'保留草稿');
  await plus.click();await page.locator('[data-attachment-picker]:visible').waitFor({state:'hidden'});
  await showDetails();await details.getByRole('button',{name:'预览 four-lines.txt',exact:true}).click();await preview.locator('.cm-content').waitFor();
  assert.equal(await preview.locator('[data-file-viewer-toolbar]').count(),mobile?0:1,'Desktop readers use a top toolbar');
  assert.equal(await preview.locator('[data-file-deck]').count(),mobile?1:0,'Only narrow readers retain the bottom deck');
  assert.equal(await preview.locator('.cm-line').count(),4);
  evidence.text=await stable();
  await page.setViewportSize({width,height:650});await page.waitForTimeout(300);evidence.shortWindow=await stable();
  await page.setViewportSize({width,height:900});await page.waitForTimeout(300);
  await preview.locator('[data-file-back]:not([inert])').click();
  for(const file of ['项目周报.docx','阶段汇报.pptx','验收台账.xlsx']){
   const format=file.split('.').at(-1),buffer=await readFile(new URL('./data/workspace/office/'+file,import.meta.url));
   await page.locator('[data-chat-file-input]').setInputFiles({name:file,mimeType:'application/octet-stream',buffer});
   await showDetails();await details.getByRole('button',{name:'预览 '+file,exact:true}).click();
   const office=preview.locator(`[data-office-preview="${format}"][data-ready]`);await office.waitFor();
   const canvas=office.locator('canvas').first();await canvas.waitFor({state:'visible'});
   await page.waitForFunction(format=>{
    const canvas=document.querySelector(`[data-office-preview="${format}"] canvas`);
    return canvas?.width>0&&canvas?.height>0;
   },format);
   const bounds=await office.boundingBox();assert(bounds.height>100&&bounds.y+bounds.height<=901,'Office stays within its preview viewport');
   evidence.office.push({format,width:Math.round(bounds.width),height:Math.round(bounds.height)});
   await page.screenshot({path:path.join(report,`${name}-${format}.png`)});
   await preview.locator('[data-file-back]:not([inert])').click();await preview.waitFor({state:'hidden'});
  }
  await showDetails();await details.getByRole('button',{name:'预览 four-lines.txt',exact:true}).click();await preview.locator('.cm-content').waitFor();
  evidence.reopened=await stable();await preview.locator('[data-file-back]:not([inert])').click();
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`${name}-failure.png`)}).catch(()=>{});}
 finally{await context.close();}
 return {name,evidence,errors,passed:errors.length===0};
}
