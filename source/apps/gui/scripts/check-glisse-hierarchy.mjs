// Actual App design regression check. Use a frontend Lab, never a live host.
import assert from 'node:assert/strict';
import {mkdir,writeFile} from 'node:fs/promises';
import path from 'node:path';
import {chromium,webkit} from 'playwright-core';
import {checkBrowserSidebar} from '../dev/lab/browser-sidebar-checks.mjs';
import {checkNavigationSelection} from '../dev/lab/navigation-selection-checks.mjs';
import {checkDestinationSegments} from '../dev/lab/destination-segments-checks.mjs';
const origin=process.env.LAB_ORIGIN??'http://127.0.0.1:23918';
assert(['127.0.0.1','localhost'].includes(new URL(origin).hostname),'Use an isolated loopback frontend Lab');
const report=process.env.LAB_REPORT??'/Volumes/disk0/Khor/caches/tmp/glisse-hierarchy';await mkdir(report,{recursive:true});
const results=[];
const assertBackdropBase=async page=>{
 const bases=await page.locator('[data-glisse-backdrop]:visible').evaluateAll(nodes=>nodes.map(el=>{
  const pen=document.createElement('canvas').getContext('2d');
  pen.fillStyle=getComputedStyle(el).backgroundColor;pen.fillRect(0,0,1,1);
  return{color:getComputedStyle(el).backgroundColor,alpha:pen.getImageData(0,0,1,1).data[3]};
 }));
 assert(bases.length>0&&bases.every(base=>base.alpha===255),'Marked reading viewports supply their opaque base to the DOM lens: '+JSON.stringify(bases));
};
for(const [engine,driver] of [['chromium',chromium],['webkit',webkit]]){
 if(process.env.ENGINE&&process.env.ENGINE!==engine)continue;
 const browser=await driver.launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of [390,760,980,1280]){
  const context=await browser.newContext({viewport:{width,height:900},isMobile:width===390,hasTouch:width===390,colorScheme:'dark'}),page=await context.newPage();
  const errors=[];page.on('pageerror',e=>errors.push(e.message));
  try{
   await page.goto(origin+'/app/?scene=gui&theme=dark&items=3&machines=3');
   await page.locator('[data-chat-input]:visible').waitFor();assert(await page.evaluate(()=>'__KHOR_LAB__' in window),'Only run against frontend Lab');
   await assertBackdropBase(page);
   const editor=page.locator('[data-chat-input]:visible');await editor.fill('保留草稿与编辑位置');
   if(width!==390)await checkNavigationSelection(page,{desktop:true});
   for(const selector of ['[data-message-copy]','[data-chat-mode-menu]','[data-lab-dock-settings]','[data-chat-box] [data-glass-hit]','[data-tab-new]']){
    const nodes=page.locator(selector+':visible');for(const node of await nodes.all())assert(await node.evaluate(el=>!el.classList.contains('lg-glass')&&getComputedStyle(el).backdropFilter==='none'),selector+' is a quiet action, not another optical surface');
   }
   for(const cap of await page.locator('[data-glass-capsule]:visible').all()){
    assert(await cap.evaluate(el=>el.classList.contains('lg-glass')),'A shared capsule has one real outer material');
    assert.equal(await cap.locator(':scope > .lg-glass').count(),0,'Group children have no independent glass surfaces');
   }
   const copy=page.locator('[data-message-copy]:visible').last();
   assert.equal(Math.round((await copy.locator('svg').first().boundingBox()).width),16,'Copy remains an inline mark');
   const assertCopyEdge=async node=>{
    const edge=await node.evaluate(el=>{
     const glyph=el.querySelector('svg').getBoundingClientRect(),message=el.closest('[data-message-actions]').getBoundingClientRect();
     return el.parentElement.dataset.messageToolbar==='end'?glyph.right-message.right:glyph.left-message.left;
    });assert(Math.abs(edge)<1,'Copy glyph aligns with its message edge: '+edge);
   };
   await assertCopyEdge(copy);
   if(width!==390){
    const user=page.locator('[data-message-actions]:has(>[data-message-toolbar="end"])').first();
    await user.hover();await assertCopyEdge(user.locator('[data-message-copy]'));
    await editor.hover();
   }
   if(width===390){
    const header=page.locator('[data-session-header]:visible');
    assert.equal(await header.locator('[data-lab-model-back][data-glass-circle]').count(),1,'The GUI header has one shared glass Back action');
    const create=header.locator('[data-session-new]'),controlBox=await create.boundingBox();assert.equal(Math.round(controlBox.height),44,'Session New retains the shared touch geometry');
    const avatar=await header.locator('[data-session-avatar] [data-side-face]').evaluate(el=>{const box=el.getBoundingClientRect(),style=getComputedStyle(el),rim=parseFloat(style.getPropertyValue('--halo-gap'))+parseFloat(style.getPropertyValue('--halo-w'));return{diameter:box.width+2*rim,centerY:box.y+box.height/2};});
    assert(Math.abs(avatar.diameter-controlBox.width)<1&&Math.abs(avatar.centerY-controlBox.y-controlBox.height/2)<1,'Avatar and external halo match the header control and share its center');
    assert(await header.locator('[data-session-header-title]').evaluate(el=>{const probe=document.createElement('span');probe.className='text-headline font-title';el.parentElement.append(probe);const actual=getComputedStyle(el),expected=getComputedStyle(probe),matches=['fontSize','lineHeight','fontWeight'].every(key=>actual[key]===expected[key]);probe.remove();return matches;}),'Session title uses shared headline typography at the current text scale');
    assert.equal(await header.locator('[data-session-header-actions] > button:not([inert])').count(),1,'The header has only New; the identity opens content');
    assert(await header.locator('[data-session-identity-seat]').evaluate(el=>!el.classList.contains('lg-glass')&&!el.querySelector('[data-session-glass-decoration]')),'Avatar and title have no capsule material');
    assert(await header.evaluate(el=>el.hasAttribute('data-band-sdk')&&getComputedStyle(el,'::before').content==='none'),'The actual transcript ScrollArea owns the header edge');
    const typography=await editor.evaluate(el=>{const source=el.closest('[data-conversation-composer]'),probe=document.createElement('span');probe.style.cssText='font-size:var(--text-callout);color:var(--muted-foreground)';source.append(probe);const style=getComputedStyle(probe),want={font:style.fontSize,color:style.color};probe.remove();return want;});
    assert(await page.locator('[data-composer-actions] .composer-inline-trigger').evaluateAll((nodes,want)=>nodes.every(node=>{const style=getComputedStyle(node);return style.fontSize===want.font&&style.color===want.color;}),typography),'Composer choices use smaller callout type and page secondary gray, not glass ink');
    const hit=await copy.evaluate(el=>getComputedStyle(el,'::after').height);assert(parseFloat(hit)>=44,'Small visible actions keep a 44px touch target');
   }else{
    const icon=page.locator('[data-landing-strip] [data-rail-item]>svg').first();assert.equal(Math.round((await icon.boundingBox()).width),22,'Navigation glyph uses Khor optical scale');
    assert.equal(parseFloat(await page.locator('html').evaluate(el=>getComputedStyle(el).getPropertyValue('--glass-btn'))),36,'Desktop glass geometry is stable');
   }
   await page.locator('[data-chat-mode-menu]:visible').click();await page.locator('[data-chat-mode-list]:visible').waitFor();await page.keyboard.press('Escape');assert.equal(await editor.inputValue(),'保留草稿与编辑位置');
   await page.screenshot({path:path.join(report,`${engine}-${width}-gui.png`)});
   if(width!==390){
    await page.goto(origin+'/app/?scene=content&theme=dark&items=3&machines=3');const bar=page.locator('[data-content-toolbar]:visible');await bar.waitFor();await page.locator('.cm-line:visible').first().waitFor();await page.waitForTimeout(250);
    const layout=await bar.evaluate(root=>{
     const live=e=>e.getClientRects().length&&!e.closest('[aria-hidden="true"],[inert],.lg-drawn');
     const rect=e=>{const r=e.getBoundingClientRect();return{x:r.x,y:r.y,w:r.width,h:r.height,right:r.right,bottom:r.bottom}};
     const controls=[...root.querySelectorAll('button')].filter(live),box=rect(root),overlaps=[];
     for(let a=0;a<controls.length;a++)for(let b=a+1;b<controls.length;b++){
      const x=rect(controls[a]),y=rect(controls[b]);if(Math.min(x.right,y.right)-Math.max(x.x,y.x)>1&&Math.min(x.bottom,y.bottom)-Math.max(x.y,y.y)>1)overlaps.push([controls[a].getAttribute('aria-label'),controls[b].getAttribute('aria-label')]);
     }
     const location=root.querySelector('[data-content-location-layer]');return{box,location:rect(location),overlaps,controls:controls.map(e=>({label:e.getAttribute('aria-label'),...rect(e)}))};
    });assert.equal(layout.overlaps.length,0,'Toolbar actions must not cover one another: '+JSON.stringify(layout));assert(layout.location.w>=64,'Address retains meaningful room: '+JSON.stringify(layout));assert(layout.controls.every(r=>r.x>=layout.box.x-1&&r.right<=layout.box.right+1),'Every toolbar target stays inside its pane');
    await page.screenshot({path:path.join(report,`${engine}-${width}-content.png`)});
   }
   await page.goto(origin+'/app/?scene=workspaces&theme=dark&machines=1');
   await page.locator('[data-ws-row]:visible').first().waitFor();await assertBackdropBase(page);
   if(width===390)await checkNavigationSelection(page,{desktop:false});
   await page.locator('[data-ws-row]:visible').first().click();
   const navigation=page.locator('[data-workspace-navigation][data-seat="workspace"]:visible');await navigation.waitFor();
   await navigation.locator('[data-workspace-view="sessions"]').click();
   await page.locator('[data-ws-sessions-list]:visible').waitFor();
   await page.evaluate(async()=>{await Promise.allSettled(document.getAnimations().filter(a=>a.effect?.getTiming().iterations===1).map(a=>a.finished));});
   const header=await navigation.evaluate(nav=>{
    const box=el=>{const r=el.getBoundingClientRect();return {left:r.left,right:r.right,width:r.width,height:r.height,center:r.left+r.width/2}};
    const head=document.querySelector('[data-ws-side-head]'),branch=nav.querySelector('[data-workspace-branch-picker]');
    const back=[...document.querySelectorAll('[data-ws-list-back],[data-screen-head] [data-back]')].find(el=>el.getClientRects().length);
    return{gap:parseFloat(getComputedStyle(nav).columnGap),branchGlass:branch.classList.contains('lg-glass'),branch:box(branch),branchIcon:box(branch.querySelector('[data-workspace-branch-icon] svg')),
     branchTrail:box(branch.querySelector(':scope > svg:last-child')),branchEnd:parseFloat(getComputedStyle(branch).paddingRight),
     back:box(back),backIcon:box(back.querySelector('svg')),upper:box(head.querySelector('[data-glass-capsule]')),search:box(head.querySelector('[data-search-open]')),
     lower:box(nav.querySelector('[data-workspace-destinations]')),items:[...nav.querySelectorAll('[data-workspace-view]')].map(box),icons:[...nav.querySelectorAll('[data-workspace-view] svg')].map(box)};
   });
   assert(header.branchGlass,'The interactive branch picker has one glass surface');
   assert(Math.abs(header.branch.left-header.back.left)<1,'Branch and Back share their left edge: '+JSON.stringify(header));
   assert(Math.abs(header.branch.height-header.back.height)<1,'Branch and Back share their control scale');
   assert(Math.abs(header.branchIcon.center-header.back.center)<1,'Branch glyph shares the Back axis');
   assert(Math.abs(header.branch.right-header.branchTrail.right-header.branchEnd)<1,'Branch disclosure keeps its trailing inset');
   assert(Math.abs(header.lower.left-header.upper.left)<1&&Math.abs(header.lower.right-header.search.right)<1,'Both toolbar rows share their outside edges: '+JSON.stringify(header));
   assert(Math.max(...header.items.map(r=>r.width))-Math.min(...header.items.map(r=>r.width))<1,'Destinations have equal seats');
   assert(header.icons.every(r=>Math.abs(r.width-header.backIcon.width)<1),'Both rows use the same control glyph scale');
   assert(header.branch.right<=header.lower.left-header.gap+1,'Branch and destinations retain a gap');
   await page.screenshot({path:path.join(report,`${engine}-${width}-workspace.png`)});
   if(width!==390){await checkBrowserSidebar(page,origin);await checkDestinationSegments(page,origin);}
   assert.deepEqual(errors,[]);results.push({engine,width,passed:true});
  }catch(error){results.push({engine,width,passed:false,error:String(error)});await page.screenshot({path:path.join(report,`${engine}-${width}-failed.png`)}).catch(()=>{});}
  finally{await context.close()}
 }}finally{await browser.close()}
}
await writeFile(path.join(report,'results.json'),JSON.stringify(results,null,2));for(const result of results)console.log(JSON.stringify(result));
assert(results.every(r=>r.passed),'Glass hierarchy/geometry failures; see '+report);
