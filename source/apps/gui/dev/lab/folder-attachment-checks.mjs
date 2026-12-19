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
  assert.equal(await picker.locator('section[aria-label="本机"]').getAttribute('aria-label'),'本机');
  assert.equal(await picker.locator('section[aria-label="其他设备"]').getAttribute('aria-label'),'其他设备');
  await picker.locator('[data-files-machine]').first().click();
  const sheet=picker,directory=picker.locator('[data-files-directory-body]'),project=directory.locator('[data-files-select="project"]');
  await sheet.waitFor();await sheet.evaluate(node=>Promise.all(node.getAnimations().map(animation=>animation.finished.catch(()=>{}))));
  const frame=await directory.boundingBox();assert(frame.x>=0&&frame.x+frame.width<=width+1,'The directory stays within the selector without horizontal overflow');
  await project.waitFor();assert.equal(await project.isDisabled(),false,'Network folders can be selected as complete directories');
  await project.click();assert.equal(await project.getAttribute('aria-pressed'),'true');await project.click();
  await sheet.locator('[data-files-directory-back]:not([aria-hidden="true"])').click();await directory.waitFor({state:'hidden'});
  await mkdir(report,{recursive:true});source=await mkdtemp(path.join(report,name+'-source-'));
  const folder=path.basename(source);await mkdir(path.join(source,'nested'));
  await writeFile(path.join(source,'root.txt'),'root original bytes');await writeFile(path.join(source,'nested','child.txt'),'nested original bytes');
  const choosing=page.waitForEvent('filechooser');await picker.locator('[data-files-pick="folder"]').click();
  await (await choosing).setFiles(source);
  const chip=page.locator('[data-composer-attachment-preview]');
  await picker.locator('[data-files-selected]').filter({hasText:folder}).waitFor();
  assert.equal(await chip.count(),0,'The picker selection does not change the composer before Confirm');
  assert.deepEqual((await api('__ai_preview/attachment-events')).filter(event=>event.operation!=='term_drop_forget'||event.paths?.length),[],'Directory selection and browsing never stage or upload');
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
  await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'hidden'});
  const send=page.locator('[data-chat-box] [data-chat-send]');
  await page.locator('[data-composer-attachment-preview][data-attachment-failed]').waitFor();
  const failed=await api('__ai_preview/attachment-events');
  assert(failed.some(event=>event.operation==='term_drop_forget'),'A partial directory stage releases its temporary tree');
  assert.equal(failed.filter(event=>['run','khor_prompt'].includes(event.operation)).length,0,'A partial tree is never delivered or prompted');
  await chip.click();const row=page.locator(`[data-composer-attachment-details][data-expanded] [data-files-selected="${folder}"]`);
  await row.getByRole('button',{name:'重试',exact:true}).click();await chip.click();await send.click();await chip.waitFor({state:'hidden'});
  const sent=await api('__ai_preview/attachment-events'),trees=sent.filter(event=>event.operation==='term_drop_folder'),files=sent.filter(event=>event.operation==='term_drop_stage_into');
  assert.equal(trees.length,2,'Retry restages the retained original folder');assert(trees.every(event=>event.dirs.includes('nested')));
  assert(files.some(event=>event.path==='root.txt'&&event.content==='root original bytes'));
  assert(files.some(event=>event.path==='nested/child.txt'&&event.content==='nested original bytes'),'All nested bytes survive, not only the first file');
  const delivered=sent.filter(event=>event.operation==='run');
  assert.equal(delivered.length,1);assert.deepEqual(delivered[0].items.map(item=>item.path),[`/preview/staging/${folder}`],'Delivery uses one complete tree root');
  assert.equal(sent.filter(event=>event.operation==='term_drop_forget'&&event.paths?.length).length,2,'Both failed and successful browser staging trees are released');
  const prompts=scene==='khor'?sent.filter(event=>event.operation==='khor_prompt'):await api('__ai_preview/says');
  assert.equal(prompts.length,1);assert(JSON.stringify(prompts).includes(folder));
  observed={folder,stagedFiles:files.map(({path,content})=>({path,content})),delivered:delivered[0].items.map(item=>item.path)};
  await page.screenshot({path:path.join(report,name+'.png')});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
 finally{await context.close();if(source)await rm(source,{recursive:true,force:true});}
 return{name,observed,errors};
}
