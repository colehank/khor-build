import assert from 'node:assert/strict';
import path from 'node:path';

/** Session browsing must use the workspace's immutable Git readers. */
export async function checkSessionWorkspaceBranches(browser,{port,report,engine,width=390}){
 const name=`session-workspace-branches-${engine}-${width}`,context=await browser.newContext({viewport:{width,height:844},isMobile:true,hasTouch:true});
 const page=await context.newPage(),errors=[],calls=[];page.setDefaultTimeout(12000);
 page.on('pageerror',error=>errors.push(error.message));
 page.on('request',request=>{if(request.url().includes('/api/'))calls.push({url:new URL(request.url()).pathname,body:request.postData()});});
 try{
  await page.goto(`http://127.0.0.1:${port}/app/?scene=claude&machines=1`);
  await page.evaluate(()=>{window.__branchReadCalls=[];const original=window.fetch;window.fetch=async(input,init)=>{const request=new Request(input,init),url=new URL(request.url);if(url.pathname.startsWith('/api/'))window.__branchReadCalls.push({url:url.pathname,body:await request.clone().text()});return original(request);};});
  const input=page.locator('[data-chat-input]');await input.fill('保留会话草稿');
  await page.locator('[data-session-identity]:visible').click();
  const side=page.locator('[data-side-workspace]:visible');await side.waitFor();
  const panel=page.locator('[data-content-panel]');
  await panel.locator('.mobile-content-pill [data-deck-band]').click();
  const editor=panel.locator('[data-content-path-editor]');await editor.waitFor();
  const field=editor.locator('input');
  assert.equal(await field.evaluate(node=>!!node.closest('.lg-input')),false,'The path editor has no nested glass input');
  assert.equal(await field.evaluate(node=>getComputedStyle(node).backgroundColor),'rgba(0, 0, 0, 0)');
  await editor.locator('[data-content-path-machine]').click();
  assert.equal(await editor.getByRole('combobox').evaluate(node=>!!node.closest('.lg-input')),false,'Machine search shares the existing pill');
  await editor.getByRole('combobox').press('Escape');await panel.locator('[data-content-edit-end]').click();await editor.waitFor({state:'hidden'});
  const picker=side.locator('[data-workspace-branch-picker]');
  await picker.waitFor();assert.equal(await picker.count(),1,'Session workspace exposes the shared branch browser');
  const choose=async reference=>{await picker.click();const option=page.locator(`[data-popup-menu]:visible [data-popup-option="${reference}"]`);await option.click();};
  const topic='refs/heads/feat/workspace-preview';await choose(topic);
  const tree=side.locator('[data-git-snapshot-tree]');await tree.waitFor();
  assert.equal(await page.locator('[data-content-directory-new]:visible').count(),0,'Read-only browsing hides live-directory creation');
  await tree.locator('[data-git-snapshot-path="docs"]').click();
  await tree.locator('[data-git-snapshot-path="docs/branch-only.md"]').click();
  const file=side.locator('[data-git-snapshot-file="docs/branch-only.md"]');
  await file.locator('.cm-content').filter({hasText:'分支新增的文件'}).waitFor();
  assert.equal(await file.getAttribute('data-git-snapshot-commit'),'b'+'a'.repeat(38)+'1');
  assert.notEqual(await file.locator('.cm-content').getAttribute('contenteditable'),'true');
  await page.screenshot({path:path.join(report,name+'-file.png')});
  await side.locator('[data-session-snapshot-back]').click();await tree.waitFor({state:'visible'});
  await tree.locator('[data-git-snapshot-path="docs/branch-only.md"]').waitFor({state:'visible'});
  await side.locator('[role="radio"][data-workspace-view="history"]').click();
  const first=side.locator('[data-workspace-log-commit]').first();await first.filter({hasText:'工作区分支预览 43'}).waitFor();
  await choose('refs/tags/v0.1.0');await first.filter({hasText:'修复移动导航的松手确认'}).waitFor();
  await choose('');await first.filter({hasText:'保留工作区阅读位置'}).waitFor();
  await side.locator('[role="radio"][data-workspace-view="files"]').click();await side.locator('[data-file-tree]').waitFor();
  await page.locator('[data-content-directory-new]:visible').waitFor();
  assert.equal(await side.locator('[data-git-snapshot-tree]').count(),0);
  await picker.click();assert.equal(await page.locator('[data-popup-menu]:visible').getByRole('menuitem',{name:/切换工作|checkout|合并预演|关联工作树/}).count(),0,'Session branch menu exposes browsing only');await page.keyboard.press('Escape');
  assert.equal(await input.inputValue(),'保留会话草稿');
  calls.push(...await page.evaluate(()=>window.__branchReadCalls));
  const queries=calls.filter(call=>call.url==='/api/git_explore').map(call=>JSON.parse(call.body).query);
  for(const kind of ['references','resolve','directory','file'])assert(queries.some(query=>query.kind===kind),'Observed the real '+kind+' reader');
  assert(queries.every(query=>['references','resolve','directory','file'].includes(query.kind)),'Git exploration only uses read operations');
  // checkout/trash_here are read-only capability queries in this API.
  assert(!calls.some(call=>['/api/write_text','/api/rename_path','/api/remove','/api/mkdir','/api/touch'].includes(call.url)),'Browsing never mutates workspace files: '+JSON.stringify(calls.filter(call=>['/api/write_text','/api/rename_path','/api/remove','/api/mkdir','/api/touch'].includes(call.url))));
  await page.screenshot({path:path.join(report,name+'.png')});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
 finally{await context.close();}
 return{name,calls:calls.filter(call=>/git/.test(call.url)),errors};
}
