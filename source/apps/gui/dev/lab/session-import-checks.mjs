import assert from 'node:assert/strict';
import path from 'node:path';
import {readFile} from 'node:fs/promises';
import ts from 'typescript';

/** Current sidebar discovery, temporary preview and explicit batch admission.
 * The standalone UI check imports this same scenario to avoid two UI contracts. */
export async function checkSessionImport(browser,{port,report,engine,width,theme='dark',base}){
 const name=`session-import-${engine}-${width}-${theme}`,context=await browser.newContext({viewport:{width,height:850},isMobile:width<600,hasTouch:width<600,colorScheme:theme});
 const page=await context.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(error.message));
 const out=report;
 let passed=false;
 const list=page.locator('[data-import-sidebar]'),header=page.locator('[data-import-header]:visible');
 const rows=list.locator('[data-import-row]');
 const row=id=>rows.filter({has:page.locator(`[data-import-select*='${id}']`)});
  const pendingFirst=async()=>{
   const states=await rows.evaluateAll(nodes=>nodes.map(node=>node.dataset.importIntent==='open'));
   assert(states.some(Boolean)&&states.some(value=>!value),'both pending and imported sessions are visible');
   const first=states.indexOf(true);assert(states.slice(first).every(Boolean),'unimported sessions precede the imported tier');
  };
 const tabs=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')));
 const back=async()=>{if(width<600)await page.getByRole('button',{name:'返回',exact:true}).filter({visible:true}).first().click();};
 const segment=key=>header.locator('.lg-tab').filter({has:page.locator(`[data-segment="${key}"]`)});
 try{
  if(port&&width>=1200&&theme==='dark'){
    // The token uses origin storage. Reload it on a static page so the
    // browser doesn't abort outstanding App bootstrap requests mid-check.
    await page.goto(`http://127.0.0.1:${port}/lab/example`);
    const source=await readFile(new URL('../../src/lib/session-import-intent.ts',import.meta.url),'utf8');
    const compiled=ts.transpile(source,{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS});
    const install=()=>page.evaluate(code=>{window.__importRetry=Function('exports',code+'\nreturn exports;')({});},compiled);
    await install();
    const tokens=await page.evaluate(()=>Promise.all([0,1].map(()=>window.__importRetry.claimImportIntent('test-home','test-agent','full-native','fork'))));
    assert.equal(tokens[0],tokens[1],'Concurrent callers serialize one unresolved action token');
    await page.reload();await install();
    const retry=await page.evaluate(()=>window.__importRetry.claimImportIntent('test-home','test-agent','full-native','fork'));
    assert.equal(retry,tokens[0],'A reload retries exactly the same token');
    assert(await page.evaluate(async()=>{try{await window.__importRetry.claimImportIntent('test-home','test-agent','full-native','import');return false;}catch{return true;}}),'Changing action cannot overwrite an unresolved fork');
    await page.evaluate(token=>window.__importRetry.settleImportIntent('test-home','test-agent','full-native','fork',token),retry);
    const next=await page.evaluate(()=>window.__importRetry.claimImportIntent('test-home','test-agent','full-native','fork'));assert.notEqual(next,retry,'A confirmed result permits a later independent action');
  }
  const url=new URL(base??`http://127.0.0.1:${port}/app/`);url.searchParams.set('scene','list');url.searchParams.set('data','fixture');await page.goto(url.href);await page.locator('[data-row]').first().waitFor();
  await page.evaluate(()=>{const original=window.fetch;window.__importProbe={calls:[],replies:[],longHome:null,offline:null};window.fetch=async(input,init)=>{
   const request=new Request(input,init),url=new URL(request.url),probe=window.__importProbe;
   if(url.pathname.endsWith('/devices')){const response=await original(input,init),devices=await response.clone().json();return new Response(JSON.stringify(devices.map(device=>device.id===probe.offline?{...device,paused:true}:device)),{headers:{'Content-Type':'application/json'}});}
   if(!url.pathname.endsWith('/session_import'))return original(input,init);
   const body=await request.clone().json();probe.calls.push(body);
   if(probe.longHome===body.home&&['read','refresh'].includes(body.action.kind))return new Response(JSON.stringify({kind:'catalog',value:{home:body.home,at_ms:Date.now(),agents:[{agent:'custom',at_ms:Date.now(),status:'sessions',read:false,load:false,resume:false,fork:false,archive:false,reason:null}],rows:Array.from({length:2000},(_,i)=>({agent:'custom',native_id:'long-'+i,title:'History '+i,cwd:'/long/project',updated_at:new Date(Date.now()-i*1000).toISOString(),intent:null,reason:'owner_unknown',execution:'unknown',existing_id:null}))}}),{headers:{'Content-Type':'application/json'}});
   const response=await original(input,init);probe.replies.push({body,ok:response.ok,value:await response.clone().json()});return response;
  };});
  const before=(await tabs()).tabs;
  await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item="import"]').click();await list.waitFor();await rows.first().waitFor();
  assert.deepEqual((await tabs()).tabs,before,'opening import changes only the sidebar, never creates a task tab');
  assert.equal(await page.getByRole('dialog').count(),0);
  const controls=await header.evaluate(node=>[node.querySelector('[data-import-search-toggle]'),node.querySelector('[data-import-refresh]'),node.querySelector('[data-import-detect]'),node.querySelector('[data-import-machines]'),node.querySelector('[data-import-confirm]')].map(control=>control.getBoundingClientRect().height));
  assert(controls.every(height=>Math.abs(height-controls[0])<1),'search, machine/agent menus and Import share the same capsule height: '+controls);

  assert.equal(await header.locator('[data-segment="workspace"][data-on="true"]').count()>0,true,'directory grouping is the default');
  assert.equal(await list.locator('[data-side-group]').count(),2);
  assert.equal(await header.locator('[data-import-confirm]').textContent(),'导入 0');
  assert((await header.locator('[data-import-detect]').textContent()).includes('所有智能体'));
  assert.equal(await header.locator('[data-import-field]').count(),0,'list filter starts behind the search action');
  await header.locator('[data-import-detect]').click();
  const detected=await page.locator('[data-import-detected-agent]').count();assert.equal(detected,4);assert((await page.locator('[data-import-agent-count]').textContent()).includes(String(detected)),'count and detected-agent disclosure share the same source');
  assert.equal(await page.getByRole('menuitem',{name:'重新识别',exact:true}).count(),0,'refresh lives beside arrangement, outside the agent menu');
  assert.equal(await page.locator('[data-import-all-agents]').count(),1,'one menu owns both All and detected-agent choices');
  await page.locator('[data-import-detected-agent="claude-acp"]').click();assert.equal(await rows.count(),2);
  await header.locator('[data-import-detect]').click();await page.locator('[data-import-all-agents]').click();
  await segment('recent').click();assert.equal(await list.locator('[data-side-group]').count(),0,'recent mode has no collapse headings');
  await header.locator('[data-import-search-toggle]').click();const find=header.getByRole('searchbox');assert.equal(await find.getAttribute('type'),'search');assert.equal(await header.locator('[data-path-browse]').count(),0,'import search filters rows and is not a path picker');await find.fill('/preview/other');assert.equal(await rows.count(),1,'search matches complete directories');
  await find.fill('项目讨论');assert.equal(await rows.count(),2,'same titles remain distinct');
  await page.waitForFunction(()=>[...document.querySelectorAll('[data-import-message]')].some(el=>el.textContent.includes('撤销和重做')));
  await page.screenshot({path:`${out}/${name}-recent.png`});
  const admitted=()=>page.evaluate(()=>window.__importProbe.calls.filter(call=>['observe','apply'].includes(call.action.kind)).length);
  const admissionBefore=await admitted();
  await row('original-a').locator('[data-side-open]').click();await page.locator('[data-import-preview]').getByText('撤销和重做的浏览器测试已通过。',{exact:true}).waitFor();
  const previewId='new-tab:import-preview';assert.equal((await tabs()).active,previewId);
  assert.equal(await page.locator('[data-import-preview] [data-composer-box], [data-import-preview] [data-chat-input], [data-import-preview] [data-composer-column]').count(),0,'preview has no composer');
  assert.equal(await admitted(),admissionBefore,'preview does not import or take control');
  await page.screenshot({path:`${out}/${name}-preview.png`});await back();
  assert.equal(await find.inputValue(),'项目讨论');
  await row('original-b').locator('[data-side-open]').click();await page.locator('[data-import-preview]').getByText('准备整理另一个项目的目录。',{exact:true}).waitFor();
  assert.equal((await tabs()).tabs.filter(id=>id===previewId).length,1,'another source reuses the single ephemeral preview');await back();
  await row('original-a').locator('[data-import-select]').click();await row('original-b').locator('[data-import-select]').click();
  await find.fill('');await header.locator('[data-import-search-toggle]').click();await segment('workspace').click();assert.equal(await header.locator('[data-import-confirm]').textContent(),'导入 2','selection survives filtering and arrangement changes');
  await header.locator('[data-import-confirm]').click();await page.waitForFunction(()=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='apply').length===2);
  await header.getByText('已导入 2 个会话',{exact:true}).waitFor();assert(await header.locator('[data-import-confirm]').isDisabled());
  assert(!(await tabs()).tabs.includes(previewId),'importing the preview converts it to a normal tab');
  assert((await tabs()).tabs.some(id=>id.includes('lab-import-')));
  assert.equal(await list.locator('[data-side-group]').first().getAttribute('data-group'),'/preview/project');
  assert((await rows.last().getAttribute('data-import-row')).includes('original-b'),'fully imported directory follows the mixed directory');
  await pendingFirst();await segment('recent').click();await pendingFirst();await segment('workspace').click();
  assert(await row('external-running').locator('[data-import-select]').isDisabled(),'external writers remain preview-only');
  await row('external-running').locator('[data-side-open]').click();await page.locator('[data-import-preview]').waitFor();await back();
  await segment('recent').click();await pendingFirst();
  const reads=await page.evaluate(()=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='read').length);
  await header.locator('[data-import-refresh]').click();await page.waitForFunction(n=>window.__importProbe.replies.filter(reply=>reply.body.action.kind==='read').length>n,reads);
  assert.equal(await row('external-running').getAttribute('data-import-intent'),'preview','read capability never becomes a saved observation');
  assert.equal((await page.evaluate(()=>window.__importProbe.calls)).filter(call=>call.action.kind==='observe'||call.action.kind==='apply'&&call.action.intent==='fork').length,0,'import has no silent readonly admission or fork');
  await segment('workspace').click();
  // This source never advertised read. The production row explains that
  // limitation before a click and deliberately has no preview callback;
  // it is not a failed read that should raise an alert in the seated header.
  const unavailable=row('dsh-history'),beforeUnavailableTabs=await tabs();
  await unavailable.getByText('智能体尚未提供只读历史接口',{exact:true}).waitFor();
  assert(await unavailable.locator('[data-import-select]').isDisabled(),'unsupported source cannot be selected for import');
  const dshPreviews=()=>page.evaluate(()=>window.__importProbe.calls.filter(call=>call.action.kind==='preview'&&call.action.native_id==='dsh-history').length);
  const beforeUnavailableReads=await dshPreviews();assert.equal(beforeUnavailableReads,0,'unsupported rows never read eagerly');
  await unavailable.locator('[data-side-open]').click();
  assert.equal(await dshPreviews(),beforeUnavailableReads,'known unsupported source never starts a speculative preview');
  assert.deepEqual(await tabs(),beforeUnavailableTabs,'unsupported source does not open or replace a conversation');
  assert(await list.isVisible(),'the capability limitation remains visible in the source list');
  await header.locator('[data-import-machines]').click();const machines=await page.locator('[data-import-machine]').evaluateAll(nodes=>nodes.map(el=>el.dataset.importMachine));assert(machines.length>0);const home=machines[0];
  await page.locator(`[data-import-machine="${home}"]`).click();
  if(width>=1200){
   await page.evaluate(home=>{window.__importProbe.offline=home;window.dispatchEvent(new Event('focus'));},home);
   await page.waitForFunction(()=>document.querySelector('[data-import-sidebar] [data-empty]')?.textContent.includes('离线'),{},{timeout:20000});
   assert.equal(await rows.count(),0,'offline source does not show cached discovery rows');assert(await header.locator('[data-import-confirm]').isDisabled());
   await page.evaluate(()=>{window.__importProbe.offline=null;window.dispatchEvent(new Event('focus'));});await rows.first().waitFor({timeout:20000});
  }
  await page.evaluate(home=>{window.__importProbe.longHome=home;},home);await header.locator('[data-import-refresh]').click();await list.getByText('History 0',{exact:true}).waitFor();
  assert(await rows.count()<80,'canonical SideList windows the long source');
  const viewport=list.locator('.lg-scroll-view');await viewport.evaluate(node=>{node.scrollTop=node.scrollHeight;});await list.getByText('History 1999',{exact:true}).waitFor();
  const materials=await header.evaluate(el=>[...el.querySelectorAll('.lg-input,.lg-button[data-khor-button]:not([data-variant=filled]),[data-glass-circle],.lg-tab-bar-glass')].map(node=>({blur:getComputedStyle(node).backdropFilter,glass:getComputedStyle(node).getPropertyValue('--lg-glass').trim(),expected:getComputedStyle(node).getPropertyValue('--glass-control-medium-fill').trim()})));
  assert(materials.length>=3);assert(materials.every(item=>item.blur.includes('blur(6px)')&&item.glass===item.expected),'standalone header controls retain the same frost as the workspace branch pill');
  const bounds=await header.boundingBox();assert(bounds&&bounds.x>=0&&bounds.x+bounds.width<=width+1,'three-row header stays inside the viewport');
  await page.screenshot({path:`${out}/${name}-long.png`});
  await header.getByRole('button',{name:'返回',exact:true}).click();await list.waitFor({state:'detached'});assert.equal((await tabs()).tabs.filter(id=>id===previewId).length,0);
  assert.deepEqual(errors,[]);passed=true;
 }catch(error){await page.screenshot({path:`${out}/${name}-failed.png`});errors.push(error.stack??error.message);console.error(width,error.message);}
 await context.close();
 return{name,width,passed,errors};
}

/** Watching is a connection role: same conversation chrome, no composer and
 * no execution-changing request, even while the source reports a live writer. */
export async function checkSessionWatch(browser,{port,report,engine,width,theme}){
 const name=`session-watch-${engine}-${width}-${theme}`,context=await browser.newContext({viewport:{width,height:900},isMobile:width<500,hasTouch:width<500}),page=await context.newPage(),errors=[];
 page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(String(error)));
 try{
  const environment=JSON.stringify({platform:width<500?'ios':'desktop',theme,material:'frost',opacity:20,keyboard:0,safeTop:0,safeBottom:0,background:theme});
  await page.goto(`http://127.0.0.1:${port}/app/?scene=list&machines=3&data=fixture&environment=${encodeURIComponent(environment)}`);
  await page.locator('html[data-lab-source="fixture"]').waitFor();
  assert.equal(await page.locator('html').getAttribute('data-lab-source'),'fixture');
  await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item="import"]:visible').click();
  const list=page.locator('[data-import-sidebar]'),row=list.locator('[data-import-row*="legacy-readonly"]').first();await row.waitFor();
  assert.equal(await row.getAttribute('data-import-intent'),'open');assert(await row.locator('[data-import-select]').isDisabled());
  await row.locator('[data-side-open]').click();
  await page.locator('[data-chat-scroll]:visible').filter({hasText:'正在检查后台任务的执行结果。'}).waitFor();
  if(width<500)assert.equal(await page.locator('[data-session-header]:visible').count(),1,'Readonly GUI uses the ordinary conversation header');
  assert.equal(await page.locator('[data-chat-input]:visible,[data-chat-send]:visible').count(),0);
  assert.equal(await page.locator('[data-chat-box] [data-readonly-note]:visible').count(),1,'The observation explanation lives in the shared composer');
  assert.equal(await page.locator('[data-chat-box] [data-chat-readonly]:visible').count(),1,'Read-only status uses the same input surface');
  assert.equal(await page.locator('[data-chat-scroll] [data-readonly-note]').count(),0,'Status never becomes transcript content');
  const measure=await page.locator('[data-chat-box]:visible').evaluate(box=>({box:box.clientWidth,text:box.querySelector('[data-chat-readonly]').getBoundingClientRect().width}));
  assert(measure.text>measure.box*.7,'Readonly text keeps the reading width instead of falling into the attachment grid slot');
  await page.waitForFunction(async()=>{const calls=await(await fetch('/api/__ai_preview/import-calls',{method:'POST',body:'{}'})).json();return calls.some(call=>call.action.kind==='follow');});
  const calls=await page.evaluate(async()=>await(await fetch('/api/__ai_preview/import-calls',{method:'POST',body:'{}'})).json());
  assert.equal(calls.filter(call=>call.action.kind==='observe').length,0);assert.equal(calls.filter(call=>call.action.kind==='apply').length,0);
  const tabs=await page.evaluate(()=>JSON.parse(localStorage.getItem('khor.sessions.tabs')));assert(tabs.active.startsWith('observe/lab-watch-'));
  await page.screenshot({path:path.join(report,name+'.png')});
 }catch(error){errors.push(String(error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
 finally{await context.close();}
 return {name,errors};
}
