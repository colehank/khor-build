// Real FilePage/FileView; only native transport and the OS activity sheet are replaced.
import assert from 'node:assert/strict';
import {mkdirSync,mkdtempSync,readFileSync,writeFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {chromium} from 'playwright-core';
import {createServer} from 'vite';
const office=process.argv.includes('--office');
const pdf=process.argv.includes('--pdf');
const gui=fileURLToPath(new URL('..',import.meta.url)),port=Number(process.env.FILE_HANDOFF_PORT||23879);
const entry=join(gui,`scripts/.file-handoff-${process.pid}.tsx`);
const cache=mkdtempSync(join(tmpdir(),'khor-file-handoff-vite-'));
const out=process.env.FILE_HANDOFF_OUT||mkdtempSync(join(tmpdir(),'khor-file-handoff-'));mkdirSync(out,{recursive:true});
const pause=ms=>new Promise(r=>setTimeout(r,ms));
let vite,browser,page;const errors=[];
const sample=office?readFileSync(join(gui,'dev/lab/data/workspace/office/项目周报.docx')):null;
try {
 writeFileSync(entry,`import React from 'react';import {createRoot} from 'react-dom/client';import {flushSync} from 'react-dom';
import {FilePage} from '../src/views/FilePage.tsx';import {AttachmentFile} from '../src/views/AttachmentFile.tsx';import {FilePreview} from '../src/views/chat-files.tsx';import {TooltipProvider} from '../src/components/ui/tooltip.tsx';import {speakLang} from '../src/lang.ts';import {NARROW_QUERY} from '../src/hooks/use-narrow.ts';import '../src/styles/tokens.css';import '../src/styles/app.css';
speakLang('zh');document.documentElement.toggleAttribute('data-narrow',matchMedia(NARROW_QUERY).matches);
const root=createRoot(document.getElementById('root'));const no=()=>{};
window.showFile=(path='/project/large.pptx',hidden=false,here=false)=>flushSync(()=>root.render(<TooltipProvider><section className='relative flex min-h-0 flex-1 flex-col' aria-hidden={hidden||undefined} inert={hidden||undefined}><FilePage machine='remote' path={path} here={here} onBack={no} onGone={no} onMoved={no}/></section></TooltipProvider>));
window.showAttachment=(path='/project/large.pptx')=>flushSync(()=>root.render(<TooltipProvider><FilePreview machine='remote' path={path} here={false} onClose={no}/></TooltipProvider>));window.showLocalOffice=base64=>{const file=new File([Uint8Array.from(atob(base64),c=>c.charCodeAt(0))],'report.docx');flushSync(()=>root.render(<TooltipProvider><AttachmentFile devices={[]} onClose={no} entry={{key:'local-office',name:file.name,path:file.name,from:null,device:{files:[{file}]}}}/></TooltipProvider>));};window.showFile(${pdf?"'/project/three-pages.pdf'":office?"'/project/report.docx'":""});`);
 process.env.KHOR_FACE_GATE='1';
 vite=await createServer({configFile:join(gui,'vite.config.ts'),root:gui,cacheDir:cache,optimizeDeps:{entries:[entry]},server:{host:'127.0.0.1',port,strictPort:true,hmr:false},logLevel:'error'});
 await vite.listen();
 browser=await chromium.launch({channel:(process.env.PLAYWRIGHT_CHROMIUM_CHANNEL??'chrome')||undefined,executablePath:process.env.FILE_HANDOFF_CHROME_PATH,headless:true,args:['--no-proxy-server']});
 const openPage=async (desktop=false)=>{
  const context=await browser.newContext({viewport:{width:desktop?1280:390,height:844},hasTouch:!desktop,isMobile:!desktop});
  await context.addInitScript(({officeBytes,pdfPreview,desktop})=>{
   Object.defineProperty(navigator,'platform',{get:()=>desktop?'MacIntel':'iPhone'});Object.defineProperty(navigator,'maxTouchPoints',{get:()=>desktop?0:5});
   window.calls=[];window.complete=false;window.refuse=false;window.startDelay=0;window.instant=pdfPreview;
   const wait=ms=>new Promise(r=>setTimeout(r,ms));
   window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>0,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{
    window.calls.push({cmd,args});const total=130*1024*1024;
    if(cmd==='file_handoff_supported')return true;
    if(cmd==='file_preview_supported')return args.kind==='pdf'&&pdfPreview;
    if(cmd==='file_preview_open'){await wait(50);return true;}
    if(cmd==='file_handoff_start'){await wait(window.startDelay);return {moved:window.instant?total:0,total,ready:window.instant,cancelled:false,error:null};}
    if(cmd==='file_handoff_state')return {moved:window.complete?total:1048576,total,ready:window.complete,cancelled:false,error:window.refuse?'Download failed':null};
    if(cmd==='file_handoff_open'){await wait(50);return false;}
    if(cmd==='preview'&&args.path?.endsWith('report.docx')&&officeBytes)return {kind:'doc',media:'',data:args.officeBytes?officeBytes:'',html:args.officeBytes?'':'<p>Office text</p>',total:37327,cut:false,empty:false};
    if(cmd==='preview')return args.path?.endsWith('.png')?{kind:'image',media:'image/png',data:'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aXv8AAAAASUVORK5CYII=',html:'',total:68,cut:false,empty:false}:{kind:'doc',media:'',data:'',html:'',total,cut:true,empty:false};
    if(cmd==='read_text')return {text:'# Hello\n',total:8,at_ms:0,cut:false,binary:false,digest:'0'.repeat(64)};
    if(cmd==='stat_text')return {total,at_ms:0,digest:''};
    if(cmd==='about')return {hosts:false,faces:[]};
    if(cmd==='reveal_here')return desktop;
    if(cmd==='pull_temp')return '/tmp/khor-test/report.docx';
    if(cmd==='trash_here')return false;
    if(cmd==='git_diff')return {hunks:[],binary:false};
    return null;
   }};
  },{officeBytes:sample?.toString('base64'),pdfPreview:pdf,desktop});
  page=await context.newPage();page.setDefaultTimeout(7000);page.setDefaultNavigationTimeout(30_000);page.on('pageerror',e=>errors.push(e.message));
  await page.route('**/__file_handoff',r=>r.fulfill({contentType:'text/html',body:`<!doctype html><html data-theme='dark'><head><meta name='viewport' content='width=device-width,initial-scale=1'></head><body><div id='root' class='relative flex h-screen flex-col'></div><script type='module'>import R from '/@react-refresh';R.injectIntoGlobalHook(window);window.$RefreshReg$=()=>{};window.$RefreshSig$=()=>t=>t;window.__vite_plugin_react_preamble_installed__=true;</script><script type='module' src='/scripts/.file-handoff-${process.pid}.tsx'></script></body></html>`}));
  await page.goto(`http://127.0.0.1:${port}/__file_handoff`);
 };
 await openPage();
 if(pdf) {
  await page.waitForFunction(()=>window.calls.some(c=>c.cmd==='file_preview_open'));
  await page.locator('[data-file-handoff-status]').waitFor({state:'detached'});
  assert.equal(await page.locator('[data-pdf-frame]').count(),0,'a native PDF reader must not use the embedded browser PDF frame');
  assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='preview').length),0,'a native PDF reader must not load a second original through JS base64');
  assert(await page.evaluate(()=>window.calls.some(c=>c.cmd==='stat_text'&&c.args.path==='/project/three-pages.pdf')));
  await page.locator('[data-file-native-preview]').click();await page.locator('[data-file-handoff-status]').waitFor({state:'detached'});
  assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_preview_open').length),2,'a dismissed PDF reader must be available again');
  await page.evaluate(()=>window.showAttachment('/project/attachment.pdf'));
  await page.waitForFunction(()=>window.calls.filter(c=>c.cmd==='file_preview_open').length===3);
  await page.locator('[data-file-handoff-status]').waitFor({state:'detached'});
  assert.equal(await page.locator('[data-file-open-other]').count(),1,'an attachment has one original-file handoff action');
  await page.locator('[data-file-open-other]').click();await page.locator('[data-file-handoff-status]').waitFor({state:'detached'});
  assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_open').length),1,'native PDF preview must retain original-file handoff');
  assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='preview').length),0,'attachment PDFs must also avoid JS preview copies');
  assert.deepEqual(errors,[]);
  writeFileSync(join(out,'pdf-results.json'),JSON.stringify({checks:['native PDF original transport','no iframe or JS preview copies','dismiss and reopen','attachment PDF uses same reader','original handoff retained'],errors},null,2));
  console.log('native PDF transport UI: clean',out);
 } else if (office) {
  const word=page.locator('[data-office-preview="docx"][data-ready]');
  await word.locator('canvas').first().waitFor({timeout:20_000});
  assert.equal(await page.locator('[data-file-face-toggle], [data-file-native-preview], [data-look="doc"]').count(),0);
  assert.deepEqual(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='preview').map(c=>c.args.officeBytes)),[true]);
  await page.locator('[data-file-more]').click();
  assert.equal(await page.locator('[data-file-more-item="native-preview"]').count(),0);
  await page.evaluate(()=>{window.instant=true;});
  await page.locator('[data-file-more-item="open-other"]').click();
  await page.waitForFunction(()=>window.calls.some(c=>c.cmd==='file_handoff_open'));
  await page.locator('[data-file-handoff-status]').waitFor({state:'detached'});
  await page.evaluate(()=>window.showAttachment('/project/report.docx'));
  await page.locator('[data-file-preview-body] [data-office-preview="docx"][data-ready] canvas').first().waitFor({timeout:20_000});
  assert.equal(await page.locator('[data-file-preview-head] [data-segmented]').count(),0);
  await page.locator('[data-file-preview-body] [data-office-find-open]').waitFor();
  await page.evaluate(base64=>window.showLocalOffice(base64),sample.toString('base64'));
  await page.locator('[data-attachment-file] [data-office-preview="docx"][data-ready] canvas').first().waitFor({timeout:20_000});
  assert.equal(await page.locator('[data-attachment-file] [data-file-face-toggle]').count(),0);
  await page.locator('[data-attachment-file] [data-office-find-open]').waitFor();
  assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='preview').length),2,'local drafts never ask the host for Office bytes');
  assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd.startsWith('file_preview_')).length),0,'Office never uses native preview');
  await page.screenshot({path:join(out,'office-local-attachment.png')});

  await openPage(true);
  for(const here of [false,true]) {
   const path='/project/report.docx';
   await page.evaluate(({path,here})=>window.showFile(path,false,here),{path,here});
   await page.locator('[data-office-preview="docx"][data-ready]').waitFor();
   await page.locator('[data-file-more]').click();
   const action=page.locator(`[data-file-more-item="${here?'open-default':'open-copy'}"]`);
   assert.equal(await action.innerText(),here?'使用默认应用打开':'下载副本并用默认应用打开');
   assert.equal(await page.locator('[data-file-more-item="native-preview"]').count(),0);
   await action.press('Enter');
   await page.locator('[data-file-more-menu]').waitFor({state:'detached'});
   const target=here?path:'/tmp/khor-test/report.docx';
   await page.waitForFunction(target=>window.calls.some(c=>c.cmd==='launch'&&c.args.machine===''&&c.args.target===target),target);
   assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='pull_temp').length),1,'only the remote file stages a copy');
  }
  assert.deepEqual(errors,[]);
  writeFileSync(join(out,'office-results.json'),JSON.stringify({checks:['direct Office rendering','no preview switch','external app handoff','saved attachment','local draft attachment','no native preview','desktop default app for local originals and remote copies'],errors},null,2));
  console.log('Office UI: clean',out);
 } else {
 await page.locator('[data-file-open-other]').waitFor();assert.equal(await page.locator('[data-file-fallback-name]').innerText(),'large.pptx');
 assert.match(await page.locator('[data-file-body]').innerText(),/PPTX/);assert.match(await page.locator('[data-file-body]').innerText(),/130/);
 const geometry=()=>page.locator('[data-file-deck]').evaluate(e=>({height:e.getBoundingClientRect().height,folded:e.closest('[data-file-page]').dataset.folded??null}));const before=await geometry();
 // Cancel before start responds: that late response must not open a file.
 await page.evaluate(()=>window.startDelay=400);await page.locator('[data-file-open-other]').click();await page.getByRole('button',{name:'取消',exact:true}).click();await pause(700);
 assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_open').length),0);assert(await page.evaluate(()=>window.calls.some(c=>c.cmd==='file_handoff_cancel')));
 // A failed download has an explicit retry, with an independent job id.
 await page.evaluate(()=>{window.startDelay=0;window.refuse=true});await page.locator('[data-file-open-other]').click();await page.getByRole('button',{name:'重试',exact:true}).waitFor();
 const failedId=await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_start').at(-1).args.id);
 await page.evaluate(()=>{window.refuse=false;window.complete=true});await page.getByRole('button',{name:'重试',exact:true}).click();await page.locator('[data-file-handoff-status]').waitFor({state:'detached'});
 const opened=await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_open').at(-1));assert(opened);assert.notEqual(opened.args.id,failedId);assert.deepEqual(await geometry(),before,'native sheet changed the file deck');
 // Neither a new path nor an inactive retained tab may open the previous file.
 await page.evaluate(()=>{window.complete=false;window.startDelay=400});await page.locator('[data-file-open-other]').click();await page.evaluate(()=>window.showFile('/project/other.pptx'));await pause(700);
 assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_open').length),1,'old path opened after navigation');
 await page.evaluate(()=>window.startDelay=0);await page.locator('[data-file-open-other]').click();await page.evaluate(()=>{window.showFile('/project/other.pptx',true);window.complete=true});await pause(500);
 assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_open').length),1,'hidden tab opened an OS sheet');
 // Leaving the app during download cancels it without opening on return.
 await page.evaluate(()=>{window.showFile('/project/background.pptx');window.complete=false});await page.locator('[data-file-open-other]').click();
 await page.evaluate(()=>{Object.defineProperty(document,'hidden',{configurable:true,value:true});document.dispatchEvent(new Event('visibilitychange'));window.complete=true;});await pause(400);
 assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_open').length),1,'background download opened an OS sheet');
 await page.evaluate(()=>{delete document.hidden;window.complete=false;});
 // Normal files keep the same original-file action inside More.
 await page.evaluate(()=>{window.showFile('/project/notes.md');window.complete=false});await page.locator('.cm-content').waitFor();await page.locator('[data-file-more]').click();await page.locator('[data-file-more-item="open-other"]').waitFor();assert.equal(await page.locator('[data-file-more-item="open-main"]').count(),0);
 await page.locator('[data-file-more-item="open-other"]').click();await page.getByRole('progressbar').waitFor();await page.locator('[data-file-more-menu]').waitFor({state:'detached'});
 assert(await page.evaluate(()=>window.calls.some(c=>c.cmd==='file_handoff_start'&&c.args.path==='/project/notes.md')));
 assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='pull_temp').length),0,'phone used desktop temporary copies');
 assert.equal(await page.evaluate(()=>document.documentElement.clientWidth),390,'mobile viewport did not apply');
 assert(await page.locator('[data-file-handoff-status]').evaluate(e=>e.scrollWidth<=innerWidth),'transfer status overflows the phone');
 await page.screenshot({path:join(out,'progress.png')});await page.getByRole('button',{name:'取消',exact:true}).click();
 await page.evaluate(()=>window.showFile('/project/large.pptx'));await page.locator('[data-file-open-other]').waitFor();await page.screenshot({path:join(out,'large-file.png')});
 await page.setViewportSize({width:320,height:740});await page.evaluate(()=>window.showFile('/project/'+('很长的文件名_'.repeat(16))+'.pptx'));await page.locator('[data-file-open-other]').waitFor();
 assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'long file name overflows narrow screen');await page.screenshot({path:join(out,'narrow-long-name.png')});
 await page.setViewportSize({width:390,height:844});
 await page.evaluate(()=>window.showAttachment());await page.locator('[data-file-preview-body] [data-file-open-other]').waitFor();
 assert.equal(await page.locator('[data-file-preview-share]').count(),0,'attachment still shares limited preview bytes');
 const opensBefore=await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_open').length);
 await page.evaluate(()=>{window.instant=true;window.showFile('/project/cached.png');});
 await page.locator('[data-file-more]').click();await page.locator('[data-file-more-item="open-other"]').click();
 await page.waitForFunction(()=>{
  const job=window.calls.filter(c=>c.cmd==='file_handoff_start'&&c.args.path==='/project/cached.png').at(-1)?.args.id;
  return job&&window.calls.some(c=>['file_handoff_open','file_handoff_cancel'].includes(c.cmd)&&c.args.id===job);
 });
 assert.equal(await page.evaluate(()=>window.calls.filter(c=>c.cmd==='file_handoff_open').length),opensBefore+1,'an immediately ready image selected in More must reach the native presenter instead of being cancelled by menu modality');
 await page.locator('[data-file-handoff-status]').waitFor({state:'detached'});
 assert.deepEqual(errors,[]);writeFileSync(join(out,'results.json'),JSON.stringify({checks:['original fallback metadata','late start cancellation','retry','OS sheet dismissal preserves deck','path change cancellation','hidden retained tab','background cancellation','narrow long filename','normal file More','attachment original bytes'],errors},null,2));console.log('file handoff: clean',out);
 }
} catch(error){
 try {
  const state=await page?.evaluate(()=>{
   const box=element=>{const {x,y,width,height}=element.getBoundingClientRect();return {x,y,width,height};};
   const describe=element=>({tag:element.tagName,id:element.id,classes:element.getAttribute('class'),attributes:[...element.attributes].filter(({name})=>name.startsWith('data-')||name.startsWith('aria-')).map(({name,value})=>[name,value]),box:box(element)});
   const buttons=[...document.querySelectorAll('[data-file-more]')];
   const actionability=buttons.map(button=>{
    const ancestors=[];
    for(let element=button;element&&ancestors.length<16;element=element.parentElement){
     const css=getComputedStyle(element);
     ancestors.push({...describe(element),disabled:element.disabled??null,inert:element.inert??null,hidden:element.hidden,clientRects:element.getClientRects().length,scroll:{left:element.scrollLeft,top:element.scrollTop,width:element.scrollWidth,height:element.scrollHeight},css:Object.fromEntries(['display','visibility','opacity','position','transform','translate','scale','overflow','overflowX','overflowY','contentVisibility','pointerEvents','animationName','animationDuration','animationPlayState','transitionProperty','transitionDuration'].map(name=>[name,css[name]]))});
    }
    const rect=button.getBoundingClientRect(),x=rect.x+rect.width/2,y=rect.y+rect.height/2;
    const hit=document.elementFromPoint(x,y);
    return {ancestors,connected:button.isConnected,centerHit:hit?describe(hit):null,centerHitsButton:!!hit&&(hit===button||button.contains(hit))};
   });
   const animations=document.getAnimations().map(animation=>({playState:animation.playState,currentTime:animation.currentTime,playbackRate:animation.playbackRate,target:animation.effect?.target instanceof Element?describe(animation.effect.target):null,timing:animation.effect?.getComputedTiming?.(),keyframes:animation.effect?.getKeyframes?.()}));
   return {
    actionability,animations,fonts:{status:document.fonts.status,faces:[...document.fonts].map(({family,status})=>({family,status}))},viewport:{width:innerWidth,height:innerHeight,scrollX,scrollY,devicePixelRatio},media:{coarse:matchMedia('(pointer: coarse)').matches,reducedMotion:matchMedia('(prefers-reduced-motion: reduce)').matches,reducedTransparency:matchMedia('(prefers-reduced-transparency: reduce)').matches},
   calls:window.calls,
   readyState:document.readyState,
   visibility:document.visibilityState,
   body:document.body.innerText,
   preview:document.querySelector('[data-file-preview]')?.outerHTML,
   resources:performance.getEntriesByType('resource').map(({name,initiatorType,startTime,duration,responseEnd,transferSize})=>({name,initiatorType,startTime,duration,responseEnd,transferSize})),
   };});
   // Observe clocks only after the original action failed. A single rectangle
   // cannot distinguish movement from a renderer that stopped producing frames.
   let hostTimer,frameClock;
   try {
    frameClock=await Promise.race([
     page.evaluate(()=>new Promise(resolve=>{
      const began=performance.now(),frames=[],timers=[],microtasks=[];let ended=false;
      const sample=stamp=>{if(ended)return;frames.push({stamp,now:performance.now(),boxes:[...document.querySelectorAll('[data-file-more]')].map(element=>{const {x,y,width,height}=element.getBoundingClientRect();return {x,y,width,height};})});requestAnimationFrame(sample);};
      requestAnimationFrame(sample);queueMicrotask(()=>microtasks.push(performance.now()));
      for(const delay of [0,50,100])setTimeout(()=>timers.push({delay,now:performance.now()}),delay);
      setTimeout(()=>{ended=true;resolve({began,endedAt:performance.now(),frames,timers,microtasks,visibility:document.visibilityState,hidden:document.hidden,focused:document.hasFocus(),requestAnimationFrameSource:String(requestAnimationFrame).slice(0,250)});},250);
     })),
     new Promise(resolve=>{hostTimer=setTimeout(()=>resolve({hostTimeout:true,budgetMs:1000}),1000);}),
    ]);
   } finally {clearTimeout(hostTimer);}
   writeFileSync(join(out,'failed-state.json'),JSON.stringify({error:String(error),errors,state,frameClock},null,2));
 } catch(diagnosticError){console.error('File handoff failure state unavailable:',String(diagnosticError));}
 await page?.screenshot({path:join(out,'failed.png')}).catch(()=>{});throw error;
}
finally{await browser?.close().catch(()=>{});await vite?.close().catch(()=>{});rmSync(entry,{force:true});rmSync(cache,{recursive:true,force:true});}
