import assert from 'node:assert/strict';

/** Both real composers use the same bounded listing and attachment owner. */
export async function fileReferenceChecks(page, input, {machine, root, screenshot}) {
 await page.evaluate(({root})=>{
  const original=window.fetch, folder=root||'/isolated/project';
  window.__fileReferences={calls:[],sends:[],copies:[],folder};
  window.__restoreFileReferences=()=>{window.fetch=original;};
  window.fetch=async(input,init)=>{
   const request=new Request(input,init),command=new URL(request.url).pathname.split('/').at(-1);
   const body=request.method==='POST'?await request.clone().json().catch(()=>({})):{};
   const probe=window.__fileReferences;
   if(command==='ls'){
    probe.calls.push(body);
    if(body.path.endsWith('/denied'))return Response.json('目录无法读取',{status:403});
    if(body.path.endsWith('/slow'))await new Promise(resolve=>{window.__releaseFileReference=resolve;});
    const entries=probe.longName?[[probe.longName,false]]:body.path.endsWith('/src')?[['code.ts',false],['tools',true]]:body.path.endsWith('/tools')?[]:body.path.endsWith('/My folder')?[['inside.md',false]]:body.path.endsWith('/slow')?[['stale.txt',false]]:[['src',true],['README.md',false],['My note.md',false],['denied',true],['slow',true],['My folder',true],...Array.from({length:70},(_,i)=>['extra-'+i+'.txt',false])];
    return Response.json({path:body.path||folder,entries:entries.map(([name,dir])=>({name,dir,size:dir?0:24,at_ms:0,from:null,received_ms:null})),truncated:false});
   }
   if(command==='chat_put_paths'||command==='pull_file'||command==='khor_agent'&&body.action==='put_paths')probe.copies.push({command,body});
   const response=await original(input,init);
   if(command==='chat_say'||command==='khor_agent'&&body.action==='prompt')probe.sends.push({ok:response.ok,body:command==='chat_say'?body:body.payload});
   return response;
  };
 },{root});
 const menu=page.locator('[data-file-reference-menu]'),chip=page.locator('[data-composer-attachment-count]');
 const option=name=>menu.getByRole('option').filter({hasText:name.split('/').filter(Boolean).at(-1)});
 const value=()=>composerValue(input),activate=async button=>(await page.evaluate(()=>matchMedia('(pointer:coarse)').matches))?button.tap():button.click();
 const tokens=page.locator('[data-composer-file-reference]');
 const material=()=>input.evaluate(el=>{const root=el.closest('[data-chat-box]'),layer=root.querySelector(':scope > [data-session-glass-decoration],:scope > [data-app-glass-layer]'),style=layer&&getComputedStyle(layer);return {after:getComputedStyle(root,'::after').content,fill:style?.getPropertyValue('--lg-glass'),blur:style?.getPropertyValue('--lg-blur')};});
 const originalMaterial=await material();

 const selected=async count=>{if(count)await page.waitForFunction(n=>document.querySelector('[data-composer-attachment-count]')?.getAttribute('data-composer-attachment-count')===String(n),count);else await chip.waitFor({state:'detached'});};
 const closePreview=async()=>{const preview=page.locator('[data-attachment-file]');await preview.waitFor();await preview.locator('[data-file-back]:visible,[data-files-directory-back]:visible').first().click();await preview.waitFor({state:'detached'});assert(await input.evaluate(el=>el===document.activeElement),'preview returns focus to the original editor');};
 const append=async text=>{await input.focus();await input.press('ControlOrMeta+End');await input.pressSequentially(text);};
 await input.fill('查看@missing@src');await option('src').waitFor();await input.press('Tab');await option('code.ts').waitFor();assert.equal(await value(),'查看@missing@src/');await input.press('Shift+Tab');await option('README.md').waitFor();await input.fill('@');await option('README.md').waitFor();assert.equal(await menu.getAttribute('aria-label'),'文件 · Khor');
 const rows=await menu.locator('[data-file-reference-row]').evaluateAll(rows=>rows.map(row=>({text:row.innerText,height:row.getBoundingClientRect().height,expected:parseFloat(getComputedStyle(row).getPropertyValue('--tree-row')),icon:row.querySelector('svg')?.getBoundingClientRect().width})));
 assert(rows.every(row=>!row.text.includes('\n')&&Math.abs(row.height-row.expected)<1),'suggestions keep compact tree rows');
 assert(rows.every(row=>Math.abs(row.icon-rows[0].icon)<1),'file and directory glyphs share one size');
 assert.equal(await menu.getByRole('option').count(),50);assert((await menu.innerText()).includes('继续输入路径筛选'));
 const originalViewport=page.viewportSize();await page.setViewportSize({width:originalViewport.width,height:420});
 const smallBounds=await menu.boundingBox();assert(smallBounds&&smallBounds.y>=0&&smallBounds.y+smallBounds.height<=420);
 await page.screenshot({path:screenshot.replace('.png','-short.png')});await page.setViewportSize(originalViewport);
 let probe=await page.evaluate(()=>window.__fileReferences);assert.equal(probe.calls[0].machine,machine);assert.equal(probe.calls[0].path,root);const folder=probe.folder;
 // Pointer navigation, selection and preview are the + picker's actual row.
 await activate(option('src'));await option('code.ts').waitFor();assert.equal(await value(),'@src/');await selected(0);
 await input.press('ArrowDown');await input.press('Tab');await menu.getByRole('status').filter({hasText:'没有匹配'}).waitFor();assert.equal(await value(),'@src/tools/');
 await input.press('Shift+Tab');await option('code.ts').waitFor();await input.press('Shift+Tab');await option('README.md').waitFor();assert.equal(await value(),'@');
 await activate(menu.locator('[data-files-name="README.md"] [data-files-open]'));await closePreview();await option('README.md').waitFor();assert.equal(await value(),'@');await selected(0);
 await input.fill('@My');await option('My folder').waitFor();await input.press('ArrowDown');await input.press('Tab');await option('inside.md').waitFor();assert.equal(await value(),'@"My folder/"');
 await input.press('Shift+Tab');await option('README.md').waitFor();assert.equal(await value(),'@');
 const beforeReopen=(await page.evaluate(()=>window.__fileReferences.calls)).length;
 await page.mouse.click(1,300);await menu.waitFor({state:'detached'});assert.equal(await value(),'@');await input.focus();await option('README.md').waitFor();
 await page.waitForFunction(count=>window.__fileReferences.calls.length===count,beforeReopen+1);
 await input.fill('@R');await option('README.md').waitFor();await input.fill('@REA');await option('README.md').waitFor();assert.equal((await page.evaluate(()=>window.__fileReferences.calls)).length,beforeReopen+1);
 // The native field becomes a rich field without losing the suffix or caret.
 await input.fill('看 @src/co 后文');await input.evaluate(el=>el.setSelectionRange(8,8));await input.press('ArrowRight');await option('code.ts').waitFor();
 await activate(menu.locator('[data-files-select="code.ts"]'));await tokens.waitFor();await selected(1);assert.equal(await value(),'看 [code.ts] 后文');assert.deepEqual(await material(),originalMaterial,'adding an attachment preserves the one composer material');
 const bounds=await tokens.boundingBox(),width=page.viewportSize().width;assert(bounds&&bounds.x>=0&&bounds.x+bounds.width<=width+1);
 await page.screenshot({path:screenshot});await activate(tokens);await closePreview();await selected(1);
 // Delete from either side is atomic. Undo/redo restores both representations.
 await input.press('ControlOrMeta+Home');await input.press('ArrowRight');await input.press('ArrowRight');await input.press('Delete');assert.equal(await tokens.getAttribute('data-selected'),'true');await selected(1);await input.press('Delete');await selected(0);
 assert.equal(await value(),'看  后文');assert.equal(await tokens.count(),0);
 await input.press('ControlOrMeta+z');await selected(1);assert.equal(await tokens.innerText(),'[code.ts]');
 await input.press('ControlOrMeta+Shift+z');await selected(0);await input.press('ControlOrMeta+z');await selected(1);
 await page.locator('[data-composer-attachment-preview]').click();await page.locator('[data-composer-attachment-details] [data-attachment-remove]').click();await selected(0);assert.equal(await tokens.count(),0);assert.equal(await value(),'看  后文');
 await input.press('ControlOrMeta+z');await selected(1);assert.equal(await tokens.count(),1);
 await input.fill('');await selected(0);
 // Browsing before an existing link maps its range and keeps undo ownership.
 await input.fill('@README');await option('README.md').waitFor();await input.press('Tab');await selected(1);
 await input.press('ControlOrMeta+Home');await input.press('Space');await input.press('ControlOrMeta+Home');await input.pressSequentially('@src');await option('src').waitFor();await input.press('Tab');await option('code.ts').waitFor();
 assert.equal(await tokens.innerText(),'[README.md]');await selected(1);assert((await value()).startsWith('@src/ '));
 await input.press('Escape');await input.press('ControlOrMeta+z');await selected(1);assert.equal(await tokens.innerText(),'[README.md]');
 await input.press('ControlOrMeta+Home');await input.press('Shift+Enter');assert((await value()).includes('\n'));await selected(1);
 await input.fill('');await selected(0);
 // The circle can deselect an already referenced source without accepting the query.
 await input.fill('@README');await option('README.md').waitFor();await input.press('Tab');await selected(1);
 await append('@README');await option('README.md').waitFor();assert.equal(await menu.locator('[data-files-select="README.md"]').getAttribute('aria-pressed'),'true');
 await activate(menu.locator('[data-files-select="README.md"]'));await selected(0);assert.equal(await tokens.count(),0);assert((await value()).endsWith('@README'));
 await input.fill('');
 // Equal-name repeats share one file; deleting one occurrence retains the other.
 await input.fill('@src/co');await option('code.ts').waitFor();await input.press('Tab');await selected(1);
 await append('@src/co');await option('code.ts').waitFor();await input.press('Tab');await selected(1);assert.equal(await tokens.count(),2);
 await input.press('Backspace');await input.press('Backspace');assert.equal(await page.locator('[data-composer-file-reference][data-selected="true"]').count(),1);await input.press('Backspace');await selected(1);assert.equal(await tokens.count(),1);
 await input.fill('');await selected(0);
 // Slow/failed metadata never replaces the current location; browsing adds nothing.
 await input.fill('@slow/');await page.waitForFunction(()=>typeof window.__releaseFileReference==='function');
 await input.fill('@src/co');await option('code.ts').waitFor();await page.evaluate(()=>window.__releaseFileReference());await page.evaluate(()=>new Promise(requestAnimationFrame));assert.equal(await menu.getByRole('option').count(),1);assert(!(await menu.innerText()).includes('stale.txt'));
 await input.fill('@denied/');await menu.getByRole('status').filter({hasText:'目录无法读取'}).waitFor();await input.press('Shift+Tab');await option('README.md').waitFor();assert.equal(await value(),'@');
 await input.fill('@denied/');await menu.getByRole('status').filter({hasText:'目录无法读取'}).waitFor();await input.press('Escape');await menu.waitFor({state:'detached'});assert.equal(await value(),'@denied/');
 await input.press('Tab');assert(!(await input.evaluate(el=>el===document.activeElement)));
 await input.fill('@/');await option('README.md').waitFor();assert.equal(await menu.locator('[data-file-reference-up]').count(),0);await input.press('Shift+Tab');assert(!(await input.evaluate(el=>el===document.activeElement)));
 // Parent selection removes old child links and folds the attached file once.
 await input.fill('@src/co');await option('code.ts').waitFor();await input.press('Tab');await selected(1);
 await append('@src');await option('src').waitFor();await input.press('Enter');await selected(1);assert.equal(await tokens.count(),1);assert.equal(await tokens.innerText(),'[src]');
 await activate(tokens);const directory=page.locator('[data-attachment-file] [data-files-directory-body]');await directory.waitFor();await directory.locator('[data-files-name="code.ts"]').waitFor();assert.equal(await directory.locator('[data-files-select]').count(),0,'directory previews browse without adding selections');await closePreview();await selected(1);
 await append('@README');await option('README.md').waitFor();await activate(menu.locator('[data-files-select="README.md"]'));await selected(2);
 await append('@"My no');await option('My note.md').waitFor();await input.press('Tab');await selected(3);assert.equal(await tokens.count(),3);
 await append('@browser');await menu.getByRole('status').filter({hasText:'没有匹配'}).waitFor();assert((await value()).endsWith('@browser'));await selected(3);
 assert.equal((await page.evaluate(()=>window.__fileReferences.sends)).length,0);
 await input.press('Enter');await page.waitForFunction(()=>window.__fileReferences.sends.length>0);
 probe=await page.evaluate(()=>window.__fileReferences);const sent=probe.sends.at(-1);assert(sent.ok);assert(sent.body.text.includes('@browser'));
 for(const path of ['/src','/README.md','/My note.md'])assert(sent.body.text.includes(folder+path),'selected source path travels through attachments');
 assert.deepEqual(probe.copies,[]);await selected(0);assert.equal(await tokens.count(),0,'confirmed send clears inline references with the draft');
 // Long names truncate inside the writing column; multiline input keeps its cap.
 await page.evaluate(()=>{window.__fileReferences.longName='a'.repeat(180)+'.md';});
 await input.fill('@/long/aaa');await menu.locator('[data-files-select]').waitFor();await activate(menu.locator('[data-files-select]'));await tokens.waitFor();await selected(1);
 const longBounds=await tokens.boundingBox();assert(longBounds&&longBounds.x>=0&&longBounds.x+longBounds.width<=width+1);assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
 await input.press('ControlOrMeta+End');await page.keyboard.insertText('\n'+Array.from({length:20},()=> '多行输入测试').join('\n'));await selected(1);assert.equal(await tokens.count(),1);
 const height=await page.locator('[data-composer-editor]').evaluate(el=>({height:el.clientHeight,cap:parseFloat(getComputedStyle(el).maxHeight),scroll:el.scrollHeight}));assert(height.height<=height.cap+1&&height.scroll>height.height);
 await input.fill('');await selected(0);
 await page.evaluate(()=>window.__restoreFileReferences());
 return {machine,root,listingRequests:probe.calls.length,files:3,ordinaryPrompt:true,inlineReferences:true,atomicDeleteAndHistory:true,sharedPickerRows:true};
}

export const composerValue=input=>input.evaluate(el=>el instanceof HTMLTextAreaElement?el.value:[...el.querySelectorAll(':scope > .cm-line')].map(line=>line.querySelector('.cm-placeholder')?'':line.textContent).join('\n'));
