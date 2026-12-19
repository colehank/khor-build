import {DECK_ACTION_REACH} from '../src/lib/deck-intent.ts';
// Actual workspace/session views and tab owners; only node IO uses an isolated in-memory fixture.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdtempSync,mkdirSync,readFileSync,writeFileSync,rmSync} from 'node:fs';
import {join,basename} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url));
const output=process.env.WORKSPACE_CONTENT_DIR;assert(output,'Set WORKSPACE_CONTENT_DIR to an evidence directory');mkdirSync(output,{recursive:true});
const fixture=mkdtempSync(join(gui,'.workspace-content-check-'));
writeFileSync(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover"><link rel="icon" href="data:,"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
writeFileSync(join(fixture,'probe.tsx'),readFileSync(join(gui,'scripts/fixtures/workspace-content-ui.tsx')));
const files=['scripts/check-workspace-content-ui.mjs','src/components/SessionBar.tsx','src/components/SessionExplore.tsx','src/components/session-nav/fan.tsx','src/views/BrowserPane.tsx','src/hooks/use-session-content.ts','src/hooks/use-content-navigation.ts','src/views/SessionContent.tsx','src/views/MobileSessionContent.tsx','src/views/SideWorkspace.tsx','src/views/WorkspacePane.tsx','src/views/CommitPage.tsx','src/components/WorkspaceNavigation.tsx','src/browse/TabStrip.tsx','src/components/icons.tsx','src/styles/workspace-navigation.css','src/styles/app.css','src/lib/scroll-edge.ts','src/views/MobileContentPage.tsx','src/components/ContentToolbar.tsx','src/styles/session-content.css','src/styles/session-preferences.css','scripts/fixtures/workspace-content-ui.tsx'];
const fingerprint=()=>Object.fromEntries(files.map(file=>[file,createHash('sha256').update(readFileSync(join(gui,file))).digest('hex')]));
const before=fingerprint(),calls=[],commits=Array.from({length:82},(_,i)=>({id:(i+1).toString(16).padStart(40,'a'),subject:`Commit ${i+1}`,author:'Fixture author',when_ms:Date.UTC(2026,10,1)-i*3600000,cut:false}));
let tabs={tabs:[{id:'source',session:'session',device:'fixture',url:'',view:'workspace',pinned:false,title:'',touched:1}],active:'source'},sequence=0,server,browser;
const answer=(cmd,a)=>{
 calls.push({cmd,args:a});
 if(cmd==='tabs_list')return tabs;
 if(cmd==='tabs_open'){const known=tabs.tabs.find(t=>t.request===a.request&&t.session===a.session);if(known)return known.id;const id='tab-'+(++sequence);tabs.tabs.push({id,...a,pinned:false,title:'',touched:Date.now()});tabs.active=id;return id;}
 if(cmd==='tabs_go'){const tab=tabs.tabs.find(t=>t.id===a.id);assert(tab);Object.assign(tab,a);return tabs;}
 if(cmd==='tabs_focus'){tabs.active=a.id;return tabs;}
 if(cmd==='tabs_close'){tabs.tabs=tabs.tabs.filter(t=>t.id!==a.id);return tabs;}
 if(cmd==='tabs_pin'){tabs.tabs.find(t=>t.id===a.id).pinned=a.on;return tabs;}
 if(cmd==='tabs_reorder')return tabs;
 if(cmd==='ls')return {path:a.path||'/fixture',entries:['src','a.md','b.md'].map(name=>({name,dir:name==='src',size:100,at_ms:1,from:null,received_ms:null})),truncated:false};
 if(cmd==='checkout')return true;
 if(cmd==='git_status')return {branch:'integrate/round3',rows:[],more:false,ahead:0,behind:0,fetched_ms:0};
 if(cmd==='git_log')return {commits:[{...commits[0],body:'Commit 1\n\nReal fixture body'}],more:false};
 if(cmd==='git_history'){const start=Number(a.cursor||0),limit=a.limit||40;return {head:commits[0].id,commits:commits.slice(start,start+limit),next:start+limit<commits.length?String(start+limit):null};}
 if(cmd==='git_commit')return {commit:{...commits.find(c=>c.id===a.rev),body:'Commit body for '+a.rev.slice(-2)+'\n\nComplete metadata from node'},total:1,more:false,files:[{path:'src/long.ts',from:'',status:'M',added:1,removed:1,binary:false,big:false,capped:false,before:Array.from({length:90},(_,i)=>`const line${i} = "before";`).join('\n'),after:Array.from({length:90},(_,i)=>`const line${i} = "after";`).join('\n')}]};
 if(cmd==='read_text')return {total:100,at_ms:1,text:'# '+a.path+'\n\nA real file view fixture.\n',cut:false,binary:false,digest:'a'.repeat(64)};
 if(cmd==='dirs_begin')throw Error('native watch unavailable in browser fixture');
 if(cmd==='code_here')return {version:'',name:'',command:''};
 if(cmd==='trash_here')return false;
 if(cmd==='page_icons')return {};
 if(cmd==='open_page')return {addr:'',session:'fixture-browser'};
 if(cmd==='page_steps')return {back:false,forward:false};
 if(cmd==='git_diff')return {hunks:[]};
 if(cmd==='git_blame')return {lines:[],commits:{},more:false};
 if(cmd==='git_windows'||cmd==='recents'||cmd==='devices'||cmd==='workspaces'||cmd==='code_windows')return [];
 return null;
};
const until=async check=>{const end=Date.now()+10000;while(!await check()){assert(Date.now()<end,'Controlled IO did not settle');await new Promise(r=>setTimeout(r,20));}};
const results=[];
try{
 server=await createServer({configFile:join(gui,'vite.config.ts'),root:gui,cacheDir:join(fixture,'.vite'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port:Number(process.env.WORKSPACE_CONTENT_PORT||23834),strictPort:true,hmr:false},clearScreen:false,logLevel:'error',plugins:[{name:'private-workspace-io',configureServer(s){s.middlewares.use(async(req,res,next)=>{if(!req.url?.startsWith('/api/'))return next();try{let raw='';for await(const part of req)raw+=part;const value=answer(req.url.slice(5),raw?JSON.parse(raw):{});res.setHeader('Content-Type','application/json');res.end(JSON.stringify(value));}catch(e){res.statusCode=400;res.end(JSON.stringify(String(e)));}});}}]});
 await server.listen();const url=`http://127.0.0.1:${server.config.server.port}/${basename(fixture)}/index.html`;
 if(process.env.WORKSPACE_CONTENT_LAB==='1'){console.log('Private fixture Lab '+url);await new Promise(resolve=>{process.once('SIGINT',resolve);process.once('SIGTERM',resolve);});}
 else{
 browser=await chromium.launch({channel:(process.env.PLAYWRIGHT_CHROMIUM_CHANNEL??'chrome')||undefined,headless:true});
 const page=await browser.newPage({viewport:{width:1400,height:900},reducedMotion:'reduce'});page.setDefaultTimeout(20000);const errors=[];page.on('pageerror',e=>{errors.push(e.message);console.error('Fixture page error:',e.message);});
 await page.goto(url+(process.env.WORKSPACE_REVIEW_THEME==='light'?'?theme=light':''));const picker=page.locator('[data-content-picker]:visible');await picker.locator('[data-workspace-navigation]').waitFor();
 for(const width of [900,1400]){
   await page.setViewportSize({width,height:900});
   const edges=await page.evaluate(()=>{
     const box=el=>{const r=el.getBoundingClientRect();return {width:r.width,left:r.left,right:r.right,top:r.top,bottom:r.bottom,height:r.height};};
     const session=document.querySelector('[data-session-tabs]');
     const content=document.querySelector('[data-content-tabs]');
     return {session:box(session.closest('[data-region-head]')),content:box(content.closest('[data-region-head]')),
       nested:session.contains(content),toolbar:box(document.querySelector('[data-content-picker] [data-content-toolbar]'))};
   });
   await page.screenshot({path:join(output,`session-header-${width}.png`)});
   assert(edges.session.width>=150&&edges.content.width>=150,`both columns remain visible at ${width}: ${JSON.stringify(edges)}`);
   assert(!edges.nested&&edges.content.left>=edges.session.right-1,`content owns a separate right column at ${width}: ${JSON.stringify(edges)}`);
   assert(Math.abs(edges.session.top-edges.content.top)<1&&Math.abs(edges.session.height-edges.content.height)<1,`both headers share top and height at ${width}: ${JSON.stringify(edges)}`);
   assert(edges.toolbar.top>=edges.content.bottom-1,'content toolbar clears its own header');
   results.push({name:`independent aligned session and content headers at ${width}`,passed:true,edges});
 }
 if(process.env.WORKSPACE_REVIEW_REQUIRE==='1'){
   await picker.locator('[data-content-source="browser"]').click();
   const back=await picker.locator('[data-content-back]').count();
   results.push({name:'browser picker has no workspace return',passed:back===0,back});
   await picker.locator('[data-content-source="workspace"]').click();
   await picker.locator('[data-file-path="/fixture/a.md"]').click();await page.locator('[data-content-visible="true"] .cm-content').waitFor();
   results.push({name:'new starting tab converts into first document',passed:tabs.tabs.length===1,tabs:structuredClone(tabs)});
   const layout=await page.locator('[data-content-visible="true"] [data-file-page]').evaluate(box=>{
     const head=box.querySelector('[data-content-toolbar]'),scroll=box.querySelector('.cm-scroller'),line=box.querySelector('.cm-line'),content=box.querySelector('.cm-content');
     const rect=e=>{const r=e.getBoundingClientRect();return {top:r.top,bottom:r.bottom,height:r.height};};
     const scope=head.querySelector('[data-content-scope]'),back=head.querySelector('[data-content-back]'),location=head.querySelector('[data-content-location-layer]');
     const order=scope.getBoundingClientRect().right<=back.getBoundingClientRect().left&&back.getBoundingClientRect().right<=location.getBoundingClientRect().left;
     return {order,head:rect(head),scroll:rect(scroll),line:rect(line),scrollPadding:getComputedStyle(scroll).paddingTop,contentPadding:getComputedStyle(content).paddingTop,port:scroll.outerHTML.slice(0,450),parent:box.outerHTML.slice(0,250)};
   });results.push({name:'file first line clears original toolbar',passed:layout.line.top>=layout.head.bottom&&layout.order,layout});
   await page.screenshot({path:join(output,'review-file.png')});
   await page.evaluate(()=>window.__workspaceProbe.navigation.browse('session'));
   await picker.locator('[data-workspace-view="history"]').click();await picker.locator('[data-workspace-log-commit]').first().click();
   const scroller=page.locator('[data-content-visible="true"] [data-commit-scroll]');await scroller.locator('.cm-editor').waitFor();
   await scroller.evaluate(el=>{el.scrollTop=el.querySelector('[data-commit-file]').offsetTop+150;});
   await page.waitForTimeout(150);
   const sticky=await scroller.locator('[data-commit-file]').first().evaluate(group=>{
     const head=group.querySelector('[data-sticky-head]'),body=group.querySelector('[data-sticky-body]');const h=head.getBoundingClientRect(),b=body.getBoundingClientRect();
     return {head:{top:h.top,bottom:h.bottom},body:{top:b.top,bottom:b.bottom},held:head.hasAttribute('data-sticky-held'),fading:body.hasAttribute('data-sticky-fading'),mask:getComputedStyle(body).maskImage,start:body.style.getPropertyValue('--sticky-fade-start'),length:body.style.getPropertyValue('--sticky-fade-length'),scroller:group.parentElement.outerHTML.slice(0,200)};
   });results.push({name:'commit body fades beneath held title',passed:sticky.held&&sticky.fading,sticky});
   await page.waitForTimeout(500);
   await scroller.evaluate(el=>{el.scrollTop=Math.max(0,el.scrollHeight-el.clientHeight-12);});await page.waitForTimeout(60);
   const beforeScroll=await scroller.locator('[data-sticky-body="flush"]').first().evaluate(el=>parseFloat(el.style.getPropertyValue('--sticky-fade-start')));
   await scroller.evaluate(el=>{el.scrollTop+=8;});await page.waitForTimeout(60);
   const afterScroll=await scroller.locator('[data-sticky-body="flush"]').first().evaluate(el=>parseFloat(el.style.getPropertyValue('--sticky-fade-start')));
   results.push({name:'settled commit scroll updates shared material',passed:afterScroll-beforeScroll>6,beforeScroll,afterScroll});
   await page.screenshot({path:join(output,'review-commit.png')});
   console.log(JSON.stringify(results));assert(results.every(r=>r.passed),'review regressions reproduced');
 } else {
 const box=await picker.locator('[data-workspace-navigation]').evaluate(nav=>{const buttons=[...nav.querySelectorAll('[data-workspace-view]')].map(button=>button.getBoundingClientRect());return {widths:buttons.map(b=>b.width),heights:buttons.map(b=>b.height)};});
 assert.equal(await picker.locator('[data-content-close]').count(),0,'the tab strip owns the only Close action');assert(box.widths.every(width=>width>0),'all workspace navigation targets remain visible');assert.equal(box.heights[0],box.heights[1]);
 const source=await page.evaluate(()=>window.__workspaceProbe.content.tabs[0].id);
 const browse=()=>page.locator('[data-tab-open="session"]').click();
 const browseHistory=async()=>{
   await browse();
   await picker.locator('[data-workspace-view="history"]').click();
   const port=picker.locator('[data-workspace-log]');
   await port.locator('[data-workspace-log-commit]').first().waitFor();
   // Complete the retained place restoration before setting up a new choice.
   await until(()=>port.evaluate(el=>el.style.overflowAnchor!=='none'));
   await port.evaluate(el=>{el.scrollTop=0;});
   await port.locator(`[data-workspace-log-commit="${second}"]`).waitFor();
 };
 await picker.locator('[data-workspace-view="history"]').click();
 await picker.locator('[data-workspace-log-commit]').first().waitFor();
 await picker.locator('[data-workspace-log-older]').click();await picker.locator('[data-workspace-log-commit]').filter({hasText:'Commit 41'}).waitFor();
 await picker.locator('[data-workspace-log-newer]').click();
 const first=commits[0].id,second=commits[1].id;
 await picker.locator(`[data-workspace-log-commit="${first}"]`).click();await page.locator(`[data-content-visible="true"] [data-commit-page="${first}"]`).waitFor();
 if(process.env.WORKSPACE_PREVIEW_REQUIRE==='1'){
   const selectedTitle=page.locator('[data-content-on="true"] [data-tab-name]');
   assert.equal(await selectedTitle.evaluate(el=>getComputedStyle(el).fontStyle),'normal','single-clicked session commit is kept immediately');
   assert.equal(await page.locator('[data-tab-preview]').count(),0,'temporary title has no hollow ring');
 }
 await until(()=>tabs.tabs.find(t=>t.id===source)?.view==='commit');assert.equal(tabs.tabs.length,1,'first commit replaces the starting tab');
 const commitToolbar=page.locator('[data-content-visible="true"] [data-content-toolbar="commit"]');
 assert.equal(await commitToolbar.locator('[data-content-back]').count(),1,'session commit needs the workspace Back');
 const commitOrder=await commitToolbar.evaluate(head=>{const a=head.querySelector('[data-content-scope]').getBoundingClientRect(),b=head.querySelector('[data-content-back]').getBoundingClientRect(),c=head.querySelector('[data-content-location-layer]').getBoundingClientRect();return a.right<=c.left&&b.left>=c.left&&b.right<=c.right;});assert(commitOrder,'commit Back stays inside the content pill after the source');
 const commitPort=page.locator('[data-content-visible="true"] [data-commit-scroll]');await commitPort.locator('.cm-editor').waitFor();
 await commitPort.evaluate(el=>{el.scrollTop=el.scrollHeight;});await page.waitForTimeout(60);
 const heldTop=await commitPort.locator('[data-commit-file-bar]').first().evaluate(el=>el.getBoundingClientRect().top),toolbarBottom=await commitToolbar.evaluate(el=>el.getBoundingClientRect().bottom);
 assert(heldTop>=toolbarBottom-1,`held commit file title ${heldTop} must clear toolbar ${toolbarBottom}`);
 await commitPort.evaluate(el=>{el.scrollTop=0;});await page.screenshot({path:join(output,'session-commit-back.png')});


 await page.locator('[data-content-visible="true"] [data-commit-collapse]').click();assert.equal(await page.locator('[data-content-visible="true"] [data-commit-collapse]').getAttribute('aria-expanded'),'false');
 await commitToolbar.locator('[data-content-back]').click();await picker.locator('[data-workspace-navigation]').waitFor();
 assert.equal(tabs.tabs.find(t=>t.id===source).view,'commit','Back keeps the commit tab identity');
 const sourceTab=page.locator(`[data-tab="${source}"]`);
 assert.equal(await sourceTab.locator('[data-tab-name]').innerText(),'新会话标签页','Back displays the source scene rather than the retained commit title');
 assert.equal(await sourceTab.locator('[data-side-mark="new-tab"]').count(),1,'Back also updates the tab mark');
 await page.screenshot({path:join(output,'picker-tab-title.png')});
 await page.locator(`[data-tab-open="${source}"]`).click();await page.locator('[data-content-visible="true"] [data-commit-collapse]').waitFor();assert.equal(await page.locator('[data-content-visible="true"] [data-commit-collapse]').getAttribute('aria-expanded'),'false','Back and reopen preserves collapse state');

 await browseHistory();await picker.locator(`[data-workspace-log-commit="${second}"]`).click();await page.locator(`[data-content-visible="true"] [data-commit-page="${second}"]`).waitFor();await until(()=>tabs.tabs[0]?.url.includes(second));
 assert.equal(tabs.tabs.length,1,'another commit stays in the current tab');
 assert.equal(await page.locator('[data-content-visible="true"] [data-commit-collapse]').getAttribute('aria-expanded'),'true');
 await browseHistory();await picker.locator(`[data-workspace-log-commit="${first}"]`).click();await page.locator(`[data-content-visible="true"] [data-commit-page="${first}"]`).waitFor();
 assert.equal(await page.locator('[data-content-visible="true"] [data-commit-collapse]').getAttribute('aria-expanded'),'false','revisiting a commit preserves its state inside the tab');
 await commitToolbar.locator('[data-content-back]').click();await picker.locator('[data-workspace-view="files"]').click();await picker.locator('[data-file-tree]').waitFor();
 await page.screenshot({path:join(output,'session-workspace.png')});results.push({name:'commit Back and in-tab history navigation preserve one tab and reading state',passed:true,alignment:box});
 await picker.locator('[data-file-path="/fixture/a.md"]').click();
 const editor=page.locator('[data-content-visible="true"] .cm-content[contenteditable=true]');
 const documentText=()=>page.locator('[data-content-visible="true"] [data-code-view]').evaluate(node=>node.__view.state.doc.toString());
 await editor.waitFor();assert.equal(await documentText(),'# /fixture/a.md\n\nA real file view fixture.\n','the file is loaded before editing');
 await editor.click();await editor.press(process.platform==='darwin'?'Meta+a':'Control+a');await page.keyboard.insertText('A private unsaved draft');
 assert.equal(await documentText(),'A private unsaved draft','keyboard input replaces the full document before navigation');
 await browse();await picker.locator('[data-file-path="/fixture/b.md"]').click();await editor.waitFor();
 await until(()=>tabs.tabs[0]?.url==='/fixture/b.md');assert.equal(tabs.tabs.length,1,'commit to file to another file does not allocate');
 assert(!(await documentText()).includes('private unsaved'),'draft belongs to the old file target');
 await page.locator('[data-content-visible="true"] [data-content-toolbar="file"] [data-content-back]').click();assert.equal(tabs.tabs[0].view,'file','file Back keeps its current content identity');await picker.locator('[data-content-source="browser"]').click();const address=picker.locator('[data-page-address]');await address.fill('https://example.test/in-tab');await address.press('Enter');
 await page.locator('[data-content-visible="true"] [data-content-toolbar="page"]').waitFor();await until(()=>tabs.tabs[0]?.view==='page');assert.equal(tabs.tabs.length,1,'file to browser stays in the same tab');
 await page.locator('[data-content-visible="true"] [data-content-source="workspace"]').click();await picker.locator('[data-file-path="/fixture/a.md"]').click();await editor.waitFor();
 assert.equal(await documentText(),'A private unsaved draft','returning to the file restores its own draft');assert.equal(tabs.tabs.length,1);
 await page.screenshot({path:join(output,'in-tab-file.png')});results.push({name:'file/browser/file in-tab navigation retains destination-owned draft',passed:true});
 await page.locator('[data-content-visible="true"] [data-content-toolbar="file"] [data-content-back]').click();
 await page.locator('[data-content-tabs] [data-tab-new]').click();await picker.locator('[data-file-path="/fixture/a.md"]').click();await editor.waitFor();await until(()=>tabs.tabs.length===2);
 assert.equal(tabs.tabs.filter(t=>t.url==='/fixture/a.md').length,2,'same address stays in its explicit new tab instead of switching to another');
 assert(!(await documentText()).includes('private unsaved'),'another explicit tab does not inherit this tab draft');
 assert.equal(await sourceTab.locator('[data-tab-name]').innerText(),'新会话标签页','inactive picker tab keeps its own title while another tab shows a file');
 assert.equal(await page.locator('[data-content-on="true"] [data-tab-name]').innerText(),'a.md','active file label does not inherit another tab picker scene');
 await page.locator(`[data-tab-open="${source}"]`).click();assert.equal(await documentText(),'A private unsaved draft');
 assert.equal(await sourceTab.locator('[data-tab-name]').innerText(),'a.md','reopening content restores its current document title');
 results.push({name:'only explicit New creates a sibling, with independent draft and identity',passed:true});
 await page.goto(url+'?workspace=1&theme=light');await page.locator('[data-workspace-navigation]').waitFor();await page.screenshot({path:join(output,'workspace-light.png')});
 await page.locator('[data-workspace-navigation]').locator('[data-workspace-view="history"]').click();await page.locator('[data-workspace-log-commit]').first().waitFor();await page.locator('[data-workspace-log-commit]').first().click();await page.locator('[data-commit-page]').waitFor();await page.screenshot({path:join(output,'workspace-commit.png')});
 const standalone=page.locator('[data-ws-mid]');
 assert.equal(await standalone.locator('[data-tab][data-on="true"] [data-tab-name]').evaluate(el=>getComputedStyle(el).fontStyle),'italic','standalone single-click preview remains italic');
 await page.locator('[data-workspace-log-commit]').nth(1).click();
 assert.equal(await standalone.locator('[data-tab]').count(),1,'standalone next single click replaces preview');
 await page.locator('[data-workspace-log-commit]').nth(1).dblclick();
 assert.equal(await standalone.locator('[data-tab][data-on="true"] [data-tab-name]').evaluate(el=>getComputedStyle(el).fontStyle),'normal','standalone double click keeps preview');
 await page.locator('[data-workspace-log-commit]').first().click();assert.equal(await standalone.locator('[data-tab]').count(),2);
 results.push({name:'standalone workspace still previews on single click and keeps on double click',passed:true});
 if(process.env.WORKSPACE_RESTART_REQUIRE==='1'){
   const state=await standalone.locator('[data-tab]').evaluateAll(tabs=>tabs.map(tab=>({id:tab.getAttribute('data-tab'),active:tab.getAttribute('data-on')==='true',preview:getComputedStyle(tab.querySelector('[data-tab-name]')).fontStyle==='italic'})));
   assert.equal(state.length,2,'the reload fixture must own a kept commit and an active preview');
   await page.reload();await page.locator('[data-workspace-navigation]').waitFor();
   const restored=await page.locator('[data-ws-mid] [data-tab]').evaluateAll(tabs=>tabs.map(tab=>({id:tab.getAttribute('data-tab'),active:tab.getAttribute('data-on')==='true',preview:getComputedStyle(tab.querySelector('[data-tab-name]')).fontStyle==='italic'})));
   assert.deepEqual(restored,state,'an app restart must restore commit tabs, the active tab and its preview ownership');
   await page.locator('[data-commit-page]').waitFor();
   results.push({name:'workspace commit tabs and active preview survive an actual page reload',passed:true,state:restored});
 }
 if(process.env.WORKSPACE_PREVIEW_REQUIRE==='1'){
   await page.goto(url+'?preview-samples=1');const sample=page.locator('[data-tab="preview"]');
   assert.equal(await sample.locator('[data-tab-name]').evaluate(el=>getComputedStyle(el).fontStyle),'italic');
   assert.equal(await sample.locator('[data-tab-sub]').evaluate(el=>getComputedStyle(el).fontStyle),'normal','two-line subtitle keeps normal style');
   assert.equal(await sample.locator('[data-bell-rang]').count(),1,'unread mark remains independent');
   assert.equal(await sample.locator('[data-tab-dirty]').count(),1,'unsaved mark remains independent');
   await page.screenshot({path:join(output,'preview-two-line.png')});
   await sample.locator('[data-tab-open]').dblclick();assert.equal(await sample.locator('[data-tab-name]').evaluate(el=>getComputedStyle(el).fontStyle),'normal');
   await page.setViewportSize({width:390,height:844});await page.goto(url+'?preview-samples=1&mobile=1');
   assert.equal(await page.locator('[data-tab="preview"] [data-tab-name]').evaluate(el=>getComputedStyle(el).fontStyle),'italic');await page.screenshot({path:join(output,'preview-narrow.png')});
   results.push({name:'two-line/narrow title typography preserves subtitle, unread and unsaved marks',passed:true});
 }
 const phone=await browser.newPage({viewport:{width:390,height:844},isMobile:true,hasTouch:true,reducedMotion:'reduce'});
 phone.on('pageerror',e=>{errors.push(e.message);console.error('mobile page error',e.message);});await phone.goto(url+'?mobile=1');await phone.waitForFunction(()=>window.__workspaceProbe?.content.ready);await phone.locator('[data-content-visible="true"]').waitFor();await phone.evaluate(()=>window.__workspaceProbe.navigation.browse('session'));const mobilePicker=phone.locator('[data-content-picker]:visible');
 await mobilePicker.locator('[data-workspace-navigation]').waitFor();await mobilePicker.locator('[data-workspace-view="history"]').click();
 await mobilePicker.locator('[data-workspace-log-commit]').first().click();await phone.locator('[data-content-visible="true"] [data-commit-page]').waitFor();
 await phone.locator('[data-content-visible="true"] [data-content-deck]').waitFor();await phone.screenshot({path:join(output,'mobile-commit.png')});
 await phone.locator('[data-content-visible="true"] [data-content-deck]').getByRole('button',{name:'返回',exact:true}).click();await mobilePicker.locator('[data-workspace-navigation]').waitFor();
 assert.equal(await mobilePicker.locator('.content-new-title').innerText(),'新会话标签页','mobile picker identity follows the scene');
 await phone.evaluate(()=>window.__workspaceProbe.navigation.overview('session'));
 const overview=phone.locator('.mobile-content-overview');await overview.waitFor();
 assert.equal(await overview.locator('[data-content-overview-tab][data-on="true"] [data-tab-sheet-name]').innerText(),'新会话标签页','overview retains per-tab picker presentation');
 assert.equal(await overview.locator('[data-content-overview-tab][data-on="true"] [data-side-mark="new-tab"]').count(),1,'overview picker uses the New tab mark');
 await phone.screenshot({path:join(output,'mobile-picker-overview.png')});
 results.push({name:'mobile commit Back, deck and overview use the current scene identity',passed:true});await phone.close();
 {
 for(const mobile of [false,true]){
 const nativePhone=await browser.newPage({viewport:mobile?{width:390,height:844}:{width:1400,height:900},isMobile:mobile,hasTouch:mobile});
 nativePhone.on('pageerror',e=>errors.push(e.message));
 await nativePhone.addInitScript(()=>{
   const callbacks=new Map(),listeners=new Map(),pageStateQueries=new Map();let serial=0;
   window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main',windowLabel:'main'}},
     transformCallback:callback=>{const id=++serial;callbacks.set(id,callback);return id;},unregisterCallback:id=>callbacks.delete(id),convertFileSrc:path=>path,
     invoke:async(cmd,args={})=>{
       if(cmd==='plugin:event|listen'){const id=++serial;listeners.set(id,args);return id;}
       if(cmd==='plugin:event|unlisten'){listeners.delete(args.eventId);return null;}
       if(cmd==='page_state')pageStateQueries.set(args.tab,(pageStateQueries.get(args.tab)??0)+1);
       const response=await fetch('/api/'+cmd,{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(args)});
       const value=await response.json();if(!response.ok)throw new Error(value);return value;
     }};
   window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
   window.__fixturePageStateQueries=tab=>pageStateQueries.get(tab)??0;
   window.__fixtureNavigation=payload=>{for(const [id,listener]of listeners)if(listener.event==='page:navigation')callbacks.get(listener.handler)?.({id,event:listener.event,payload});};
 });
 await nativePhone.goto(url+(mobile?'?mobile=1':''));await nativePhone.waitForFunction(()=>window.__workspaceProbe?.content.ready);
 await nativePhone.evaluate(async()=>{const {content,navigation}=window.__workspaceProbe;await content.point('source','fixture','https://fixture.invalid/page','page');navigation.select(content.allTabs.find(t=>t.id==='source'));});
 const webpage=nativePhone.locator('[data-content-visible="true"] .mobile-content-page'),host=webpage.locator('[data-page-host]');
 await host.waitFor();await nativePhone.waitForFunction(()=>document.querySelector('[data-content-visible="true"] [data-page-host]')?.dataset.nativePageVisible==='true');
 const handle=await host.getAttribute('data-native-page-tab'),tabCount=await nativePhone.evaluate(()=>window.__workspaceProbe.content.allTabs.length);
 let previousQueries=0;
 if(mobile){
 const band=webpage.locator('[data-deck-band]'),box=await band.boundingBox();assert(box&&box.width>0);
 const touch=await nativePhone.context().newCDPSession(nativePhone),point={x:box.x+box.width/2,y:box.y+box.height/2,id:1};
 await touch.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[point]});
 await nativePhone.locator('[data-lab-left-fan]').waitFor();
 await nativePhone.waitForFunction(()=>document.querySelector('[data-content-visible="true"] [data-page-host]')?.dataset.nativePageVisible==='false');
 await until(()=>calls.some(c=>c.cmd==='hide_page'&&c.args.tab===handle));
 const reach=await band.evaluate(el=>parseFloat(getComputedStyle(el).getPropertyValue('--touch')));
 assert(reach>0,'The native page pill must expose its production touch size');
 await touch.send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[{...point,y:point.y-reach*(DECK_ACTION_REACH.bottom.overview+.6)}]});
 await nativePhone.locator('[data-lab-fan-overview][data-active]').waitFor();
 await touch.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
 const browserOverview=nativePhone.locator('[data-content-overview]:not([inert])');await browserOverview.waitFor();
 previousQueries=await nativePhone.evaluate(tab=>window.__fixturePageStateQueries(tab),handle);
 await browserOverview.locator('[data-content-overview-tab][data-on="true"]').click();await webpage.waitFor();
 assert.equal(await nativePhone.evaluate(()=>window.__workspaceProbe.content.allTabs.length),tabCount,'overview gestures preserve the current tab');
 }
 // The resumed page subscribes again before reading its native snapshot.
 await nativePhone.waitForFunction(({tab,previous})=>window.__fixturePageStateQueries(tab)>previous,
   {tab:handle,previous:previousQueries});
 await nativePhone.evaluate(tab=>window.__fixtureNavigation({tab,view:'1',navigation:'1',revision:'1',phase:'started',estimate:.6,requested_url:'https://fixture.invalid/page',url:'https://fixture.invalid/page',exit:'',proxied:false,error:null}),handle);
 const progress=webpage.locator('[data-pill-progress]');await progress.waitFor();
 assert.equal(await progress.getAttribute('data-pill-progress'),'0.6','The pill projects the actual native estimate');
 assert(await progress.evaluate(line=>{const pill=line.closest('.mobile-content-pill,.content-location-pill'),shape=pill.getBoundingClientRect();for(let p=line;p&&p!==pill.parentElement;p=p.parentElement){const s=getComputedStyle(p),r=p.getBoundingClientRect();if(s.overflowX==='hidden'&&parseFloat(s.borderBottomLeftRadius)>0&&Math.abs(r.left-shape.left)<1&&Math.abs(r.width-shape.width)<1)return true;}return false;}),'loading progress is clipped to the complete pill shape');
 await nativePhone.screenshot({path:join(output,mobile?'mobile-browser-progress.png':'desktop-browser-progress.png')});
 await nativePhone.evaluate(tab=>window.__fixtureNavigation({tab,view:'1',navigation:'1',revision:'2',phase:'failed',estimate:.6,requested_url:'https://fixture.invalid/page',url:'https://fixture.invalid/page',exit:'',proxied:false,error:{domain:'NSURLErrorDomain',code:'-1004',description:'Connection refused',url:'https://fixture.invalid/page',underlying:[],truncated:false}}),handle);
 await progress.waitFor({state:'detached'});await webpage.locator('[role=alert]').waitFor();
 if(mobile)await webpage.locator('[data-deck-title]').click();
 const address=webpage.locator('[data-page-address]');await address.click();await address.fill('http://127.0.0.1:23910/app/?scene=workspaces&machines=3');await address.press('Enter');
 await until(()=>calls.some(c=>c.cmd==='open_page'&&c.args.tab===handle&&c.args.url==='http://127.0.0.1:23910/app/?scene=workspaces&machines=3'));
 assert.equal(await nativePhone.evaluate(()=>window.__workspaceProbe.content.allTabs.length),tabCount,'Load state must not create tabs');
 results.push({name:(mobile?'mobile':'desktop')+' native session browser clips actual progress and clears it on failure',passed:true});await nativePhone.close();
 }
 }

 }
 assert.deepEqual(errors,[]);assert.deepEqual(fingerprint(),before,'test evidence must match unchanged source');
 }
}catch(e){if(browser){for(const context of browser.contexts())for(const page of context.pages())await page.screenshot({path:join(output,'failure.png')}).catch(()=>{});}results.push({passed:false,error:String(e)});throw e;}
finally{writeFileSync(join(output,'report.json'),JSON.stringify({sources:before,results,calls},null,2));await browser?.close();await server?.close();rmSync(fixture,{recursive:true,force:true});}
console.log(JSON.stringify(results));
