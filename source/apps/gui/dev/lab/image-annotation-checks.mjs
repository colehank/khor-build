import assert from 'node:assert/strict';
import path from 'node:path';
import {readFile} from 'node:fs/promises';

const toolNames=['矩形','实心矩形','高亮','椭圆','实心椭圆','箭头','直线','测量','曲线','文字','标注气泡','标题框','画笔','荧光笔','多边形','笑脸','失望','哭脸','生气','感叹号','问号','对勾','叉号','爱心','赞','踩'];
const widget=page=>page.locator('mjsui-annotation-editor');
const state=page=>widget(page).evaluate(editor=>editor.markerArea.getState());
async function selectTool(page,name){
 if(await page.locator('[data-annotation-controls]').count()){
  const quick=page.locator('[data-annotation-controls]').getByRole('button',{name,exact:true});
  if(await quick.count()){await quick.click();return;}
  await page.locator('[data-annotation-more]').click();
  const menu=page.locator('[data-annotation-tool-menu]');await menu.waitFor();
  assert(await menu.evaluate(node=>{const r=node.getBoundingClientRect(),v=visualViewport,left=v?.offsetLeft??0,right=left+(v?.width??innerWidth);return r.left>=left&&r.right<=right;}),'Tool menu fits even when neither side has its preferred width');
  assert(await menu.locator('[data-menu-heading]').evaluateAll(rows=>rows.every(row=>{const range=document.createRange();range.selectNodeContents(row.querySelector('[data-menu-item-label]'));return row.getBoundingClientRect().height>=range.getBoundingClientRect().height;})),'Section titles have enough height for their text');
  await page.locator(`[data-annotation-tool-menu] [data-annotation-tool="${name}"]`).click();await menu.waitFor({state:'hidden'});return;
 }
 const editor=widget(page),buttons=editor.getByRole('button',{name,exact:true});
 for(const button of await buttons.all())if(await button.isVisible()){await button.click();return;}
 for(const menu of await editor.locator('details').all())if(await menu.isVisible()&&await menu.locator(`button[aria-label="${name}"]`).count()){
  await menu.locator('summary').click();await menu.locator(`button[aria-label="${name}"]`).click();return;
 }
 throw Error('Missing tool: '+name);
}
async function draw(page,name='箭头'){
 await selectTool(page,name);
 const box=await widget(page).evaluate(editor=>{const area=editor.markerArea,r=area.getBoundingClientRect(),width=area.targetWidth*area.zoomLevel,height=area.targetHeight*area.zoomLevel;return{x:r.x+(r.width-width)/2,y:r.y+(r.height-height)/2,width,height};});
 await page.mouse.move(box.x+box.width*.3,box.y+box.height*.35);await page.mouse.down();await page.mouse.move(box.x+box.width*.7,box.y+box.height*.65,{steps:15});await page.mouse.up();
 return box;
}
async function ready(page){await widget(page).waitFor();await page.waitForFunction(()=>document.querySelector('[data-annotation-canvas]')?.getAttribute('aria-busy')==='false');await page.waitForTimeout(650);}
const api=(page,command,body={})=>page.evaluate(async({command,body})=>(await fetch('/api/'+command,{method:'POST',body:JSON.stringify(body)})).json(),{command,body});

/** Actual App: full upstream tools, document persistence, touch coordinates, and explicit-send ownership. */
export async function checkImageAnnotations(browser,{port,report,engine,width=390}){
 const context=await browser.newContext({viewport:{width,height:900},hasTouch:width<500,isMobile:width<500}),page=await context.newPage(),errors=[],evidence={width,engine};
 page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
 const engines=[];page.on('request',request=>{if(/markerjs(?:-ui|3)\.(?:js|mjs)|@markerjs/.test(request.url()))engines.push(request.url());});
 try{
  await page.goto(`http://127.0.0.1:${port}/?scene=gui&data=fixture`);await page.locator('[data-chat-input]:visible').fill('原有草稿');assert.equal(engines.length,0,'Annotation engine stays unloaded while reading');
  const source=await page.locator('[data-chat-image]').first().getAttribute('src');
  await page.locator('[data-chat-media-preview]').first().click();
  const preview=page.locator('[data-image-resource-preview]');assert.equal(await preview.getAttribute('data-overlay-presentation'),width<760?'fullscreen':'modal');
  const previewTools=page.locator('[data-image-preview-tools]:visible');
  assert(await previewTools.evaluate(node=>!!node.closest('.lg-modal-bar')),'Image actions belong to the viewer frame');
  if(width<500){const box=await previewTools.boundingBox();assert(box.y>600&&box.x>width/2,'Narrow image actions float at the bottom right');}
  for(const label of ['标注','保存图片'])assert.equal(await previewTools.getByRole('button',{name:label,exact:true}).textContent(),'','Preview actions are icons with accessible names');
  if(width>=1000){
   const pending=page.waitForEvent('download');await previewTools.getByRole('button',{name:'保存图片',exact:true}).click();
   const file=path.join(report,`preview-${engine}-${width}-original.png`);await (await pending).saveAs(file);assert.deepEqual(await readFile(file),Buffer.from(source.slice(source.indexOf(',')+1),'base64'),'Preview save preserves the original image bytes');
   assert.equal(await page.locator('[data-composer-attachment-preview]').count(),0,'Saving an original never creates a draft');
  }
  const openLayers=await page.locator('dialog[open]').count();
  const viewerOwner=await preview.evaluateHandle(node=>node.closest('dialog'));
  await page.getByRole('button',{name:'标注',exact:true}).click();await ready(page);
  const editor=page.locator('[data-image-annotation]');
  assert.equal(await editor.getAttribute('data-overlay-presentation'),'inline');
  assert.equal(await page.locator('dialog[open]').count(),openLayers,'All widths edit in the existing viewer without adding a modal');
  assert(await editor.evaluate((node,owner)=>node.closest('dialog')===owner,viewerOwner),'Editing retains the original viewer owner');
  assert(await page.locator('[data-image-viewport]').evaluate(node=>node.inert&&getComputedStyle(node).visibility==='hidden'),'The reading surface is hidden and cannot receive input during editing');
  const canvas=await page.locator('[data-annotation-canvas]').boundingBox();assert(canvas.width>width/2&&canvas.height>200,'The editor has usable canvas space inside the existing viewer');
  assert.equal(await page.locator('[data-image-preview-tools]:visible').count(),0,'Preview tools give way to editing tools');
  await page.getByRole('button',{name:'取消',exact:true}).click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});
  await page.locator('[data-image-annotate]:visible').waitFor();assert.equal(await page.getByRole('button',{name:'放弃修改',exact:true}).count(),0,'Initialization is not an unsaved edit');
  assert(await page.locator('[data-image-viewport]').isVisible(),'Cancel returns to the original preview');
  assert(await page.locator('[data-image-annotate]:visible').evaluate(node=>node===document.activeElement),'Cancel restores focus to the annotation entry');
  await page.locator('[data-image-annotate]:visible').click();await ready(page);
  assert.equal(await widget(page).getByRole('button',{name:/^(关闭|Close|OK)$/}).count(),0,'Only Khor owns cancel/completion; the inner action is export');
  assert.equal(await widget(page).locator('[data-annotation-download]').getAttribute('aria-label'),'下载图片');
  assert.equal(await widget(page).locator('summary[aria-label="备注"],summary[aria-label="Notes"]').count(),0,'Hidden notes are not an image/AI input');
  if(width<760){
   assert.equal(await page.locator('[data-annotation-bottom] [data-annotation-attribution]').count(),0,'The tool row has no standalone attribution');
   await page.locator('[data-annotation-more]').click();const toolMenu=page.locator('[data-annotation-tool-menu]');
   const attribution=toolMenu.locator('[data-annotation-attribution] a[href^="https://markerjs.com/"]');await attribution.waitFor();assert.equal(await attribution.textContent(),'marker.js','The original backlink is labelled in the More footer');
   await page.waitForFunction(()=>document.querySelector('[data-annotation-tool-menu]')?.getAttribute('data-phase')==='open');
   await page.keyboard.press('Escape');await toolMenu.waitFor({state:'hidden'});
   assert(await widget(page).evaluate(editor=>Math.abs(editor.markerArea.getBoundingClientRect().bottom-editor.getBoundingClientRect().bottom)<1),'Canvas continues behind the floating bottom controls');
   assert(await page.locator('[data-annotation-controls] [data-glass-capsule]').evaluateAll(nodes=>nodes.every(node=>getComputedStyle(node).backdropFilter===`blur(${getComputedStyle(node).getPropertyValue('--glass-control-medium-blur').trim()})`)),'Floating capsules retain the global glass blur inside a clear modal');
  }else{
   const attribution=widget(page).locator('[data-annotation-attribution-wide] a[href^="https://markerjs.com/"]');assert.equal(await attribution.count(),1);
   assert(await attribution.evaluate(link=>{const redo=link.closest('#toolboxContainer').querySelector('[aria-label="重做"]'),a=link.getBoundingClientRect(),r=redo.getBoundingClientRect();return a.left>=r.right&&Math.abs(a.y+a.height/2-r.y-r.height/2)<1;}),'Wide attribution aligns to the right of Undo/Redo');
  }
  for(const name of toolNames)assert(await widget(page).locator(`button[aria-label="${name}"]`).count()>0,'Full upstream palette includes '+name);
  evidence.tools=toolNames.length;
  await draw(page);const initial=await state(page);assert.equal(initial.markers.length,1);
  const arrow=initial.markers[0];assert(Math.abs(arrow.x1-initial.width*.3)<2&&Math.abs(arrow.y1-initial.height*.35)<2&&Math.abs(arrow.x2-initial.width*.7)<2&&Math.abs(arrow.y2-initial.height*.65)<2,'Sheet gestures must not move the drawing coordinates');
  await page.getByRole('button',{name:'撤销',exact:true}).click();assert.equal((await state(page)).markers.length,0);
  await page.getByRole('button',{name:'重做',exact:true}).click();assert.equal((await state(page)).markers.length,1);
  if(engine==='chromium'&&width<500){
   await selectTool(page,'选择');const area=page.locator('[data-annotation-canvas]'),before=await area.boundingBox(),zoom=await widget(page).evaluate(editor=>editor.markerArea.zoomLevel),cdp=await context.newCDPSession(page);
   const y=before.y+before.height/2,cx=before.x+before.width/2;
   const touches=spread=>[{id:1,x:cx-spread,y,radiusX:1,radiusY:1,force:1},{id:2,x:cx+spread,y,radiusX:1,radiusY:1,force:1}];
   await cdp.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:touches(24)});
   for(const spread of [28,32,38,44,48])await cdp.send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:touches(spread)});
   await cdp.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});await cdp.detach();
   assert(await widget(page).evaluate(editor=>editor.markerArea.zoomLevel)>zoom,'Native touch pinch zooms the image');assert.deepEqual((await state(page)).markers,initial.markers);
   const after=await area.boundingBox();assert(Math.abs(after.y-before.y)<2,'Pinching never drags the enclosing sheet');evidence.pinch=true;
  }
  assert.equal(await page.locator('[data-annotation-note]').count(),0);assert.equal(await page.getByRole('button',{name:'保存标注',exact:true}).count(),0);
  if(width>=1000){
   const pending=page.waitForEvent('download');await widget(page).getByRole('button',{name:'下载图片',exact:true}).click();const download=await pending;await download.saveAs(path.join(report,`annotation-${engine}-${width}-export.png`));assert.equal(await widget(page).count(),1,'Upstream export keeps editing open');
   await page.getByRole('button',{name:'取消',exact:true}).click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});
   assert.equal(await page.locator('[data-composer-attachment-preview]').count(),0,'Download does not create an attachment');
   await page.getByRole('button',{name:'标注',exact:true}).click();await ready(page);assert.equal((await state(page)).markers.length,0,'Export does not bind editing state to the original');await draw(page);
  }
  await page.locator('[data-annotation-stage]').click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});await page.locator('[data-image-preview]:visible').waitFor({state:'hidden'});
  assert.equal(await page.locator('[data-chat-image]').first().getAttribute('src'),source,'Staging never rewrites the original');
  const chip=page.locator('[data-composer-attachment-preview]');assert.equal(await chip.getAttribute('data-attachment-count'),'1');assert.equal(await page.locator('[data-chat-input]:visible').inputValue(),'原有草稿');
  await chip.click();await page.locator('[data-composer-attachment-details][data-expanded] [data-files-open]').click();await page.locator('[data-attachment-file]:visible [data-image-preview]').waitFor();await page.getByRole('button',{name:'继续标注',exact:true}).click();await ready(page);assert.equal((await state(page)).markers.length,1,'Draft preview edits the original marks rather than a flattened PNG');
  if(width>=1000){
   await draw(page,'椭圆');const pending=page.waitForEvent('download');await widget(page).getByRole('button',{name:'下载图片',exact:true}).click();await (await pending).saveAs(path.join(report,`annotation-${engine}-${width}-draft-export.png`));
  }

  await page.getByRole('button',{name:'取消',exact:true}).click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});await page.locator('[data-attachment-file]:visible [data-file-back]').click();
  if(await page.locator('[data-composer-attachment-details][data-expanded]').count())await chip.click();
  if(width>=1000){
   await chip.click();await page.locator('[data-composer-attachment-details][data-expanded] [data-files-open]').click();await page.getByRole('button',{name:'继续标注',exact:true}).click();await ready(page);assert.equal((await state(page)).markers.length,1,'Downloading draft edits never changes the staged attachment');
   await page.getByRole('button',{name:'取消',exact:true}).click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});await page.locator('[data-attachment-file]:visible [data-file-back]').click();if(await page.locator('[data-composer-attachment-details][data-expanded]').count())await chip.click();
  }
  assert.equal((await api(page,'__ai_preview/says')).length,0,'Saving/staging/export never submits to the AI');
  await page.locator('[data-chat-box] [data-chat-send]').click();await chip.waitFor({state:'hidden'});const sent=await api(page,'__ai_preview/says');assert.equal(sent.length,1);assert.match(sent[0].text,/-标注\.png/);assert(!sent[0].text.includes('-标注-标注'));
  evidence.submitted=true;await page.screenshot({path:path.join(report,`annotation-${engine}-${width}.png`)});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`annotation-${engine}-${width}-failure.png`)}).catch(()=>{});}
 finally{await context.close();}
 return{name:`image-annotation-${engine}-${width}`,evidence,errors,passed:errors.length===0};
}

/** A workspace image can hand its annotation to a chosen Khor conversation. */
export async function checkAnnotationFileHandoff(browser,{port,report,engine}){
 const context=await browser.newContext({viewport:{width:1200,height:900}}),page=await context.newPage(),errors=[];page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
 try{
  await page.goto(`http://127.0.0.1:${port}/?scene=workspaces&data=fixture`);await page.getByText('project',{exact:true}).first().waitFor();
  const devices=await api(page,'devices'),sessions=await api(page,'sessions',{by:''}),target=sessions.find(row=>row.kind==='broadcast'&&row.can_control);assert(target);
  await page.evaluate(machine=>window.dispatchEvent(new CustomEvent('khor:open-path',{detail:{machine,path:'/preview/project/media/khor-icon.png',dir:false,line:null}})),devices[0].name);
  await page.locator('[data-image-annotate]:visible').click();await ready(page);await draw(page,'椭圆');
  // Leave a property panel open: the outer Khor save must settle its inputs too.
  await widget(page).locator('summary[aria-label="边线"]').click();
  const colors=widget(page).locator('details[open] button[data-color]');let changedColor;
  for(const color of await colors.all()){const value=await color.getAttribute('data-color');if(value!=='transparent'&&value!==(await state(page)).markers[0].strokeColor){changedColor=value;await color.click();break;}}
  assert(changedColor);

  await page.getByLabel('接收标注的会话',{exact:true}).selectOption(target.id);await page.locator('[data-annotation-stage]').click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});
  const input=page.locator('[data-chat-composer]:visible');await input.waitFor();assert.equal(await input.inputValue(),'','Staging never injects separate message text');
  const chip=page.locator('[data-composer-attachment-preview]');assert.equal(await chip.getAttribute('data-attachment-count'),'1');await chip.click();await page.locator('[data-composer-attachment-details][data-expanded] [data-files-open]').click();await page.getByRole('button',{name:'继续标注',exact:true}).click();await ready(page);assert.equal((await state(page)).markers[0].typeName,'EllipseFrameMarker');assert.equal((await state(page)).markers[0].strokeColor,changedColor,'Outer save commits property controls');
  await draw(page);await page.locator('[data-annotation-stage]').click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});assert.equal(await chip.getAttribute('data-attachment-count'),'1','Editing a draft attachment replaces that attachment');
  await page.screenshot({path:path.join(report,`annotation-${engine}-workspace-khor.png`)});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`annotation-${engine}-workspace-failure.png`)}).catch(()=>{});}
 finally{await context.close();}
 return{name:`image-annotation-${engine}-workspace`,errors,passed:errors.length===0};
}

/** Handoff closes the source viewer; only each output attachment owns its editable marks. */
export async function checkAnnotationTransfer(browser,{port,report,engine,width=390}){
 const context=await browser.newContext({viewport:{width,height:900},hasTouch:width<500,isMobile:width<500}),page=await context.newPage(),errors=[];page.setDefaultTimeout(8000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
 try{
  await page.goto(`http://127.0.0.1:${port}/?scene=gui&data=fixture`);await page.locator('[data-chat-input]:visible').fill('保留草稿');
  const original=page.locator('[data-chat-media-preview]').first(),source=await original.locator('img').getAttribute('src');
  for(const [index,tool]of ['箭头','椭圆'].entries()){
   await original.click();const preview=page.locator('[data-image-preview]:visible');
   await page.locator('[data-image-annotate]:visible').click();await ready(page);assert.equal((await state(page)).markers.length,0,'Original starts a fresh annotation after handoff');
   await draw(page,tool);await page.locator('[data-annotation-stage]').click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});
   await page.locator('[data-image-preview]:visible').waitFor({state:'hidden',timeout:2500});assert.equal(await page.locator('dialog[open]').count(),0,'Source preview closes when its annotation enters the draft');
   assert.equal(await page.locator('[data-composer-attachment-preview]').getAttribute('data-attachment-count'),String(index+1));
  }
  await original.click();const preview=page.locator('[data-image-preview]:visible');await page.locator('[data-image-annotate]:visible').waitFor();assert.equal(await page.getByRole('button',{name:'继续标注',exact:true}).count(),0);assert.equal(await preview.locator('img').getAttribute('src'),source,'Original still displays original bytes');await page.locator('[data-task-action="leading"] button:visible').last().click();
  const chip=page.locator('[data-composer-attachment-preview]');
  for(const [index,type]of ['ArrowMarker','EllipseFrameMarker'].entries()){
   if(!await page.locator('[data-composer-attachment-details][data-expanded]').count())await chip.click();
   await page.locator('[data-composer-attachment-details][data-expanded] [data-files-open]').nth(index).click();await page.getByRole('button',{name:'继续标注',exact:true}).click();await ready(page);
   const marks=(await state(page)).markers;assert.equal(marks.length,1);assert.equal(marks[0].typeName,type,'Each output retains its own original and editable state');
   await page.getByRole('button',{name:'取消',exact:true}).click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});await page.locator('[data-attachment-file]:visible [data-file-back]').click();
  }
  assert.equal(await page.locator('[data-chat-input]:visible').inputValue(),'保留草稿');assert.equal((await api(page,'__ai_preview/says')).length,0);
  await page.screenshot({path:path.join(report,`annotation-transfer-${engine}-${width}.png`)});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`annotation-transfer-${engine}-${width}-failure.png`)}).catch(()=>{});}
 finally{await context.close();}
 return{name:`annotation-transfer-${engine}-${width}`,errors,passed:errors.length===0};
}

/** The session content pane is a different owner from an inline image dialog. */
export async function checkAnnotationSourcePane(browser,{port,report,engine}){
 const context=await browser.newContext({viewport:{width:390,height:900},isMobile:true,hasTouch:true}),page=await context.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
 try{
  await page.goto(`http://127.0.0.1:${port}/?scene=gui&data=fixture`);await page.locator('[data-chat-input]:visible').waitFor();const devices=await api(page,'devices');
  await page.evaluate(machine=>window.dispatchEvent(new CustomEvent('khor:open-path',{detail:{session:'gui/ai-elements-review',machine,path:'/preview/project/media/khor-icon.png',dir:false,line:null}})),devices[0].name);
  const source=page.locator('[data-session-content][data-content-visible="true"] [data-image-preview]');await page.locator('[data-image-annotate]:visible').click();await ready(page);await draw(page);await page.locator('[data-annotation-stage]').click();await page.locator('[data-image-annotation]').waitFor({state:'hidden'});await source.waitFor({state:'hidden'});
  await page.locator('[data-chat-input]:visible').waitFor();assert.equal(await page.locator('[data-composer-attachment-preview]').getAttribute('data-attachment-count'),'1');assert.equal((await api(page,'__ai_preview/says')).length,0);
  await page.screenshot({path:path.join(report,`annotation-transfer-${engine}-session-pane.png`)});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`annotation-transfer-${engine}-session-pane-failure.png`)}).catch(()=>{});}
 finally{await context.close();}
 return{name:`annotation-transfer-${engine}-session-pane`,errors,passed:errors.length===0};
}
