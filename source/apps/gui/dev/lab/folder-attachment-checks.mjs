import assert from 'node:assert/strict';
import path from 'node:path';
import {mkdir,mkdtemp,writeFile,rm} from 'node:fs/promises';

/** Real browser directory selection, retained tree, failed child and full retry. */
export async function checkConversationFolders(browser,{port,report,engine,width=390,scene='gui'}){
 const name=`folder-attachments-${scene}-${engine}-${width}`,mobile=width<500;
 const context=await browser.newContext({viewport:{width,height:844},hasTouch:mobile,isMobile:mobile});
 const page=await context.newPage(),errors=[];page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error)));
 let source,observed;
 const api=(command,body={})=>page.evaluate(async({command,body})=>(await fetch('/api/'+command,{method:'POST',body:JSON.stringify(body)})).json(),{command,body});
 try{
  await page.goto(`http://127.0.0.1:${port}/app/?scene=${scene}&machines=3`);
  const add=page.locator('[data-lab-add]:visible'),picker=page.locator('[data-attachment-picker]:visible');
  await add.click();await picker.waitFor();
  assert.equal(await picker.locator('[data-files-pick="folder"]').count(),1,'GUI and Khor expose directory selection');
  assert.equal(await picker.locator('[data-files-local]').getAttribute('aria-label'),'本机');
  assert.equal(await picker.locator('[data-files-machines]').getAttribute('aria-label'),'其他设备');
  await picker.locator('[data-files-machine]').first().click();
  const sheet=page.locator('[data-attachment-directory]:visible'),directory=sheet.locator('[data-files-directory-body]'),project=directory.locator('[data-files-select="project"]');
  await sheet.waitFor();await sheet.evaluate(node=>Promise.all(node.getAnimations().map(animation=>animation.finished.catch(()=>{}))));
  if(mobile){const frame=await sheet.evaluate(node=>{const r=node.getBoundingClientRect(),s=getComputedStyle(node);return {left:r.left,right:r.right,bottom:r.bottom,border:[s.borderTopWidth,s.borderRightWidth,s.borderBottomWidth,s.borderLeftWidth],material:node.querySelector(':scope > [data-app-glass-layer]')!==null};});assert.deepEqual(frame.border,['0px','0px','0px','0px']);assert(!frame.material);assert(Math.abs(frame.left)<1&&Math.abs(frame.right-width)<1&&Math.abs(frame.bottom-844)<1,'Content sheet fills the screen width to its bottom: '+JSON.stringify(frame));}
  await project.waitFor();assert.equal(await project.isDisabled(),false,'Network folders can be selected as complete directories');
  await project.click();assert.equal(await project.getAttribute('aria-pressed'),'true');await project.click();
  await sheet.locator('[data-files-directory-back]').click();await sheet.waitFor({state:'hidden'});
  await mkdir(report,{recursive:true});source=await mkdtemp(path.join(report,name+'-source-'));
  const folder=path.basename(source);await mkdir(path.join(source,'nested'));
  await writeFile(path.join(source,'root.txt'),'root original bytes');await writeFile(path.join(source,'nested','child.txt'),'nested original bytes');
  const choosing=page.waitForEvent('filechooser');await picker.locator('[data-files-pick="folder"]').click();
  await (await choosing).setFiles(source);
  const chip=page.locator('[data-composer-attachment-preview]');
  await page.waitForFunction(()=>document.querySelector('[data-composer-attachment-preview]')?.getAttribute('data-composer-attachment-count')==='1');
  assert.match(await chip.getAttribute('aria-label'),new RegExp(folder));
  assert.deepEqual(await api('__ai_preview/attachment-events'),[],'Directory selection and browsing never stage or upload');
  await add.click();await picker.waitFor({state:'hidden'});
  // Refuse the second child once, after the first file has actually staged.
  await page.evaluate(()=>{
   const original=window.fetch;let fail=true;
   window.fetch=(input,init)=>{
    const request=new Request(input,init),url=new URL(request.url);
    if(fail&&url.pathname==='/api/term_drop_stage_into'&&url.searchParams.get('path')==='nested/child.txt'){
     fail=false;return Promise.resolve(Response.json('Controlled folder child failure',{status:503}));
    }
    return original(request);
   };
  });
  const send=page.locator('[data-chat-box] [data-chat-send]');await send.click();
  await page.locator('[data-composer-attachment-preview][data-attachment-failed]').waitFor();
  const failed=await api('__ai_preview/attachment-events');
  assert(failed.some(event=>event.operation==='term_drop_forget'),'A partial directory stage releases its temporary tree');
  assert.equal(failed.filter(event=>['chat_put_paths','khor_put_paths','khor_prompt'].includes(event.operation)).length,0,'A partial tree is never delivered or prompted');
  await chip.click();const row=page.locator(`[data-composer-attachment-details][data-expanded] [data-files-selected="${folder}"]`);
  await row.getByRole('button',{name:'重试',exact:true}).click();await chip.click();await send.click();await chip.waitFor({state:'hidden'});
  const sent=await api('__ai_preview/attachment-events'),trees=sent.filter(event=>event.operation==='term_drop_folder'),files=sent.filter(event=>event.operation==='term_drop_stage_into');
  assert.equal(trees.length,2,'Retry restages the retained original folder');assert(trees.every(event=>event.dirs.includes('nested')));
  assert(files.some(event=>event.path==='root.txt'&&event.content==='root original bytes'));
  assert(files.some(event=>event.path==='nested/child.txt'&&event.content==='nested original bytes'),'All nested bytes survive, not only the first file');
  const delivered=sent.filter(event=>event.operation===(scene==='khor'?'khor_put_paths':'chat_put_paths'));
  assert.equal(delivered.length,1);assert.deepEqual(delivered[0].paths,[`/preview/staging/${folder}`],'Delivery uses one complete tree root');
  assert.equal(sent.filter(event=>event.operation==='term_drop_forget').length,2,'Both failed and successful browser staging trees are released');
  const prompts=scene==='khor'?sent.filter(event=>event.operation==='khor_prompt'):await api('__ai_preview/says');
  assert.equal(prompts.length,1);assert(JSON.stringify(prompts).includes(folder));
  observed={folder,stagedFiles:files.map(({path,content})=>({path,content})),delivered:delivered[0].paths};
  await page.screenshot({path:path.join(report,name+'.png')});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
 finally{await context.close();if(source)await rm(source,{recursive:true,force:true});}
 return{name,observed,errors};
}
