import assert from 'node:assert/strict';

/** Test transport is isolated; all selection, composer and cancellation UI is production. */
export async function confirmedAttachmentChecks(page,input,{machine,screenshot,send=true}){
 await page.evaluate(({machine})=>{
  const original=window.fetch,oldMode=document.documentElement.dataset.labSource;
  document.documentElement.dataset.labSource='fixture';
  const probe=window.__confirmedFiles={calls:[],jobs:{},sends:[],holdBegin:false,source:'confirmed-source'};
  window.__restoreConfirmedFiles=()=>{window.fetch=original;if(oldMode===undefined)delete document.documentElement.dataset.labSource;else document.documentElement.dataset.labSource=oldMode;};
  window.__finishConfirmedFile=(token)=>{const job=probe.jobs[token];job.state='completed';job.progress=1;job.finish?.(Response.json(['/confirmed-target/stored-'+job.name]));};
  window.fetch=async(input,init)=>{
   const request=new Request(input,init),url=new URL(request.url),command=url.pathname.split('/').at(-1);
   const body=request.method==='POST'?await request.clone().json().catch(()=>({})):{};
   if(command==='devices'){
    const rows=await (await original(input,init)).json(),base=rows[0];
    return Response.json([...rows,{...base,id:'f'.repeat(64),name:probe.source,shown:'Confirmed source',me:false,hosts:true}]);
   }
   if(command==='ls'&&body.machine===probe.source)return Response.json({path:body.path.replace(/\/$/,'')||'/remote/source',entries:(body.path.endsWith('/folder')?[['child.txt',false]]:[['folder',true],['remote.txt',false]]).map(([name,dir])=>({name,dir,size:8,at_ms:0,from:null,received_ms:null})),truncated:false});
   if(command==='term_drop_stage'){probe.calls.push({command,name:url.searchParams.get('name')});return Response.json('/stage/'+url.searchParams.get('name'));}
   if(command==='term_drop_forget'){probe.calls.push({command,body});return Response.json(null);}
   if(command==='file_transfer'){
    const args=body.request;probe.calls.push({command,...args});
    let job=probe.jobs[args.token];
    if(args.operation==='begin'){
     job=probe.jobs[args.token]={...args,state:'queued',progress:0};
     if(probe.holdBegin){probe.holdBegin=false;return new Promise(resolve=>{job.begin=()=>resolve(Response.json(null));});}
     return Response.json(null);
    }
    if(!job)return Response.json('Missing job',{status:404});
    if(args.operation==='progress')return Response.json({state:job.state,progress:job.progress});
    if(args.operation==='cancel'){
     job.state='cancelled';job.begin?.();
     // Deliberately late success: the editor must discard it after cancellation.
     job.finish?.(Response.json(['/confirmed-target/late-'+job.name]));return Response.json(null);
    }
    if(args.operation==='run'){
     job.name=args.items[0].path.split('/').at(-1);job.items=args.items;job.state='transferring';job.progress=.42;
     return new Promise(resolve=>{job.finish=resolve;});
    }
   }
   const response=await original(input,init);
   if(command==='chat_say'||command==='khor_agent'&&body.action==='prompt')probe.sends.push({ok:response.ok,body:command==='chat_say'?body:body.payload});
   return response;
  };
 },{machine});
 const picker=page.locator('[data-file-transfer-dialog]'),tokens=page.locator('[data-composer-file-reference]');
 const token=name=>tokens.filter({hasText:name});
 const open=async()=>{await page.locator('[data-lab-add]').click();await picker.waitFor();assert.equal(await picker.evaluate(el=>getComputedStyle(el).backgroundColor),'rgba(0, 0, 0, 0)','picker content shares its SDK surface');assert.equal(await picker.locator('.lg-scroll-view').first().evaluate(el=>getComputedStyle(el).backgroundColor),'rgba(0, 0, 0, 0)','picker list keeps the same frosted ground');assert(await picker.evaluate(el=>{const panel=el.closest('.lg-modal-card,.lg-sheet-panel'),style=getComputedStyle(panel);return style.getPropertyValue('--lg-glass').trim()===style.getPropertyValue('--glass-control-medium-fill').trim()&&style.getPropertyValue('--lg-blur').trim()===style.getPropertyValue('--glass-control-medium-blur').trim();}),'picker uses the shared balanced glass tokens');};
 const pickFiles=async names=>{await picker.locator('[data-files-input]').setInputFiles(names.map(name=>({name,mimeType:'text/plain',buffer:Buffer.from('isolated transfer bytes')})));};
 const details=page.locator('[data-composer-attachment-details]');
 const openDetails=async()=>{if(!await details.isVisible())await page.locator('[data-composer-attachment-preview]').click();await details.waitFor();};
 const noFiles=async()=>{await page.locator('[data-composer-attachment-count]').waitFor({state:'detached'});assert.equal(await tokens.count(),0);};
 try{
  await input.fill('');await open();await pickFiles(['cancelled.txt']);
  assert.equal((await page.evaluate(()=>window.__confirmedFiles.calls)).filter(call=>call.operation||call.command==='term_drop_stage').length,0,'selecting never stages or starts a transfer');
  await page.waitForTimeout(400);await page.screenshot({path:screenshot.replace('.png','-picker.png')});
  const left=await picker.locator('[data-file-picker-cancel]').boundingBox(),right=await picker.locator('[data-file-picker-confirm]').boundingBox();assert(left.x<right.x);
  await picker.locator('[data-file-picker-cancel]').click();await picker.waitFor({state:'detached'});await noFiles();
  // The + tree can visit another device. The same rows enter folders and select them separately.
  await open();await picker.locator('[data-files-machine="confirmed-source"]').click();
  await picker.locator('[data-files-name="remote.txt"]').waitFor();
  const avatar=await picker.locator('[data-files-directory-avatar] [data-side-face]').boundingBox(),field=await picker.locator('[data-files-search] .lg-input').boundingBox();assert(Math.abs(avatar.height-field.height)<1&&Math.abs(avatar.width-field.height)<1,'path identity matches its field height: '+JSON.stringify({avatar,field}));
  const address=await picker.locator('[data-files-directory-deck]').boundingBox(),row=await picker.locator('[data-files-name="remote.txt"]').boundingBox();
  assert(page.viewportSize().width<600?address.y>row.y:address.y<row.y,'directory address follows the responsive position');
  await picker.locator('[data-files-name="folder"] > button:first-child').click();await picker.locator('[data-files-name="child.txt"]').waitFor();
  const search=picker.locator('[data-files-search] input');await search.fill('/remote/source/');await search.press('Enter');await picker.locator('[data-files-select="remote.txt"]').click();
  await picker.locator('[data-files-destination]').waitFor();
  assert.equal((await page.evaluate(()=>window.__confirmedFiles.calls)).filter(call=>call.operation==='begin').length,0);
  await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'detached'});await token('remote.txt').waitFor();
  await page.waitForFunction(()=>Object.values(window.__confirmedFiles.jobs).some(job=>job.name==='remote.txt'));
  const remote=await page.evaluate(()=>Object.values(window.__confirmedFiles.jobs).find(job=>job.name==='remote.txt'));
  assert.equal(remote.items[0].from,'confirmed-source');assert.equal(remote.items[0].path,'/remote/source/remote.txt');
  await page.evaluate(token=>window.__finishConfirmedFile(token),remote.token);await token('remote.txt').and(page.locator('[data-transfer-state="completed"]')).waitFor();
  await openDetails();assert.equal(await details.locator('[data-attachment-save-location]').count(),0,'completed references have no transfer destination');
  assert((await details.locator('[data-attachment-location]').innerText()).includes('/confirmed-target/stored-remote.txt'));
  // Completed references delete in two presses and undo keeps their receipt.
  await input.focus();await input.press('ControlOrMeta+End');await input.press('Backspace');await input.press('Backspace');assert.equal(await token('remote.txt').getAttribute('data-selected'),'true');await input.press('Backspace');await noFiles();
  await input.press('ControlOrMeta+z');await token('remote.txt').and(page.locator('[data-transfer-state="completed"]')).waitFor();
  await input.fill('');await noFiles();
  // Two independently confirmed transfers share their exact live percentage in both places.
  await open();await pickFiles(['first.txt','second.txt']);await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'detached'});
  await page.waitForFunction(()=>Object.values(window.__confirmedFiles.jobs).filter(job=>job.state==='transferring').length===2);
  await token('second.txt').filter({hasText:'71%'}).waitFor();await openDetails();
  const firstRow=details.locator('[data-chat-pending-file="first.txt"]'),secondRow=details.locator('[data-chat-pending-file="second.txt"]');
  assert((await secondRow.locator('[data-attachment-progress]').innerText()).includes('71%'));assert.equal(await firstRow.locator('[data-attachment-remove]').innerText(),'取消');
  assert(await details.locator('[data-send-into-change]').isDisabled(),'active destination stays pinned');
  await page.waitForTimeout(400);await page.screenshot({path:screenshot.replace('.png','-progress.png')});
  if(send)assert(await page.locator('[data-chat-send]').isDisabled());
  await input.focus();await input.press('Enter');assert.equal((await page.evaluate(()=>window.__confirmedFiles.sends)).length,0,'Enter cannot bypass incomplete files');
  await input.press('ControlOrMeta+End');await input.press('Backspace');await input.press('Backspace');await tokens.filter({hasText:'再次删除取消传输'}).waitFor();
  assert.equal(await secondRow.count(),1,'first delete only selects');await input.press('Backspace');await token('second.txt').waitFor({state:'detached'});
  await page.waitForFunction(()=>Object.values(window.__confirmedFiles.jobs).find(job=>job.name==='second.txt')?.state==='cancelled');
  await openDetails();assert.equal(await secondRow.count(),0);await firstRow.locator('[data-attachment-remove]').click();await noFiles();
  await page.waitForFunction(()=>Object.values(window.__confirmedFiles.jobs).find(job=>job.name==='first.txt')?.state==='cancelled');
  // A cancelled begin ACK cannot start a late upload/run or reattach its receipt.
  await page.evaluate(()=>{window.__confirmedFiles.holdBegin=true;});await open();await pickFiles(['waiting.txt']);await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'detached'});await token('waiting.txt').waitFor();
  await openDetails();await details.locator('[data-chat-pending-file="waiting.txt"] [data-attachment-remove]').click();await noFiles();
  await page.waitForFunction(()=>Object.values(window.__confirmedFiles.jobs).some(job=>job.state==='cancelled'&&job.begin));
  assert(!(await page.evaluate(()=>window.__confirmedFiles.calls)).some(call=>call.command==='term_drop_stage'&&call.name==='waiting.txt'));
  // The final prompt gets the actual renamed destination, never a source-machine path.
  await open();await pickFiles(['ready.txt']);await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'detached'});await token('ready.txt').waitFor();
  await page.waitForFunction(()=>Object.values(window.__confirmedFiles.jobs).some(job=>job.name==='ready.txt'));
  const ready=await page.evaluate(()=>Object.values(window.__confirmedFiles.jobs).find(job=>job.name==='ready.txt'));
  await page.screenshot({path:screenshot});
  await page.evaluate(token=>window.__finishConfirmedFile(token),ready.token);await token('ready.txt').and(page.locator('[data-transfer-state="completed"]')).waitFor();
  const caret=await input.evaluate(el=>getComputedStyle(el.querySelector('.cm-cursor')??el).caretColor);assert.notEqual(caret,'rgb(0, 0, 0)');
  if(send){await input.focus();await input.press('Enter');await page.waitForFunction(()=>window.__confirmedFiles.sends.length>0);const sent=await page.evaluate(()=>window.__confirmedFiles.sends.at(-1));assert(sent.ok);assert(sent.body.text.includes('/confirmed-target/stored-ready.txt'));assert(!sent.body.text.includes('/stage/'));await noFiles();}
  else{await input.focus();await input.press('ControlOrMeta+a');await input.press('Backspace');await noFiles();}
  return {confirmedBeforeTransfer:true,perFileCancellation:true,lateReceiptsIgnored:true,twoStepDelete:true,sharedProgress:true,actualReceiptPath:send};
 }finally{await page.evaluate(()=>window.__restoreConfirmedFiles());}
}

/** Exercise the real XMLHttpRequest upload path, including its byte body and AbortSignal. */
export async function browserUploadChecks(page){
 const routePattern=/\/term_drop_stage\?/;let bytes=0,abortStarted=false;
 await page.route(routePattern,async route=>{
  if(new URL(route.request().url()).searchParams.get('name')==='abort.txt'){abortStarted=true;return;}
  bytes=route.request().postDataBuffer()?.length??0;
  await route.fulfill({contentType:'application/json',body:JSON.stringify('/staged/upload.txt')});
 });
 const old=await page.locator('html').getAttribute('data-lab-source');
 try{
  const result=await page.evaluate(async()=>{
   delete document.documentElement.dataset.labSource;
   const api=await import('/src/api.ts'),progress=[];
   const path=await api.termDropStage(new File([new Uint8Array(32768)],'upload.txt'),{onProgress:value=>progress.push(value)});
   const controller=new AbortController();window.__abortUpload=()=>controller.abort();
   window.__abortedUpload=api.termDropStage(new File(['cancel me'],'abort.txt'),{signal:controller.signal,onProgress:()=>{}}).then(()=>({ok:true}),error=>({name:error.name}));
   return {path,progress};
  });
  assert.equal(result.path,'/staged/upload.txt');assert.equal(bytes,32768);assert(result.progress.length&&result.progress.at(-1)===1);
  const end=Date.now()+5000;while(!abortStarted&&Date.now()<end)await new Promise(resolve=>setTimeout(resolve,30));assert(abortStarted);
  const aborted=await page.evaluate(async()=>{window.__abortUpload();return window.__abortedUpload;});assert.equal(aborted.name,'AbortError');
  return {realBrowserUpload:true,rawBytes:bytes,abort:true};
 }finally{await page.unroute(routePattern);await page.evaluate(old=>{if(old===null)delete document.documentElement.dataset.labSource;else document.documentElement.dataset.labSource=old;},old);}
}
