// Real wide and narrow navigation/SDK; synthetic owner state, no transport or API replies.
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,readFile,writeFile,rm} from 'node:fs/promises';
import {join,isAbsolute,basename} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
import {observeControlTheme,controlThemeSettled,stopControlTheme} from "./control-theme-contract.mjs";
import {exerciseSpecialInputs} from './installed-gui/glisse-exercise.mjs';
// SDK 1.0.2's first fit includes passive effects, ResizeObserver/idle work and
// first-lift rehearsals. A nonempty rim alone only proves the layout fit.
// Establish a quiet baseline before measuring; never reset counts afterwards.
function settleNavigationMaterials(){
 return new Promise((resolve,reject)=>{
  const groups=[...document.querySelectorAll('[data-navigation-group]')],nodes=groups.flatMap(group=>[group.querySelector('.lg-tab-bar-glass'),group.querySelector('[data-rail-more]')]);
  if(groups.length!==2||nodes.some(node=>!node))throw Error('real navigation materials missing');
  let last=performance.now(),mutations=0,resizes=0,frame=0,stableFrames=0;
  const sizes=new Map();
  const observer=new MutationObserver(rows=>{mutations+=rows.length;last=performance.now();stableFrames=0;});
  for(const group of groups)observer.observe(group,{childList:true,subtree:true,attributes:true,attributeFilter:['style','data-rim','data-ready','data-lensing','data-lifted','data-pressed','data-morphing','inert']});
  const resize=new ResizeObserver(rows=>{for(const row of rows){const before=sizes.get(row.target),now=[row.contentRect.width,row.contentRect.height];if(!before||before.some((value,index)=>value!==now[index])){resizes++;last=performance.now();stableFrames=0;sizes.set(row.target,now);}}});
  for(const node of nodes)resize.observe(node);
  const cleanup=()=>{clearTimeout(timer);cancelAnimationFrame(frame);observer.disconnect();resize.disconnect();};
  const timer=setTimeout(()=>{cleanup();const error=Error('navigation materials did not naturally settle');error.name='TimeoutError';reject(error);},12000);
  const check=now=>{
   const moving=groups.some(group=>group.querySelector('[inert],[data-morphing],[data-pressed],[data-lifted],[data-lensing]'))||(document.getAnimations?.()??[]).some(animation=>animation.playState==='running'&&animation.effect?.target?.closest?.('[data-navigation-group]'));
   const ready=!moving&&document.fonts.status==='loaded'&&nodes.every(node=>node.isConnected&&node.style.getPropertyValue('--lg-rim')&&sizes.get(node)?.every(value=>value>0));
   if(!ready){last=now;stableFrames=0;}else stableFrames++;
   // This is the SDK's CALM interval, measured after actual last work; a late
   // fit/rehearsal restarts it. It is not an unconditional loading sleep.
   if(ready&&stableFrames>=2&&now-last>=600){cleanup();resolve({quietMs:now-last,mutations,resizes,targets:nodes.length,stableFrames});return;}
   frame=requestAnimationFrame(check);
  };frame=requestAnimationFrame(check);
 });
}
const gui=fileURLToPath(new URL('..',import.meta.url)),out=process.env.NAV_RENDER_OUT??process.env.CHECK_OUT;
assert(out&&isAbsolute(out),'supply absolute NAV_RENDER_OUT');await mkdir(out,{recursive:true});
const settleBaseline=process.env.NAV_RENDER_SETTLE_BASELINE==='1';assert(!settleBaseline||process.env.NAV_RENDER_BASELINE!=='1','run the owner and settle counterexamples separately');
const fixture=await mkdtemp(join(gui,'.navigation-render-')),results=[],engines=(process.env.NAV_RENDER_ENGINES??'chromium,webkit').split(',');assert(engines.every(name=>['chromium','webkit'].includes(name)));
let baselineTransforms=0;
// Fixture-only old implementation: remove precisely the new memo boundary.
// No source writes, callbacks, values, SDK implementation or clocks change.
const baselinePlugin={name:'navigation-settle-counterexample',enforce:'pre',async load(id){
 if(!settleBaseline||id.split('?')[0].replaceAll('\\','/')!==join(gui,'src/components/NavigationGlass.tsx').replaceAll('\\','/'))return;
 const code=await readFile(id.split('?')[0],'utf8');
 const boundary='const StableNavigationTabs=memo(TabBar);';assert.equal(code.split(boundary).length,2,'the counterexample must remove exactly the production boundary');baselineTransforms++;return{code:code.replace(boundary,'const StableNavigationTabs=TabBar;'),map:null};
}};
await writeFile(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
await writeFile(join(fixture,'probe.tsx'),`
import React,{useState,useMemo,startTransition}from'react';import{createRoot}from'react-dom/client';
import{FloatNav}from'/src/components/FloatNav';import{LandingStrip,LandingStripBody}from'/src/components/LandingStrip';import{IconSessions,IconDevices,IconQuota,IconFiles,IconBrowser}from'/src/components/icons';
import{NavigationFeedback}from'/src/lib/navigation-feedback';import{useCommittedCallback}from'/src/hooks/use-committed-callback';import{TooltipProvider}from'/src/components/ui/tooltip';import{speaking,gui}from'/src/gen/catalog';import{speakLang}from'/src/lang';
import'/src/styles/tokens.css';import'/src/styles/app.css';import'/src/styles/glisse-theme.css';
document.documentElement.dataset.glisseRefraction='off';document.documentElement.dataset.theme='light';speakLang('en');
const icons=[IconDevices,IconSessions,IconQuota,IconFiles,IconBrowser],keys=['devices','sessions','quota','workspaces','browser'];
const floating=location.search==='?floating';
window.glyphReads=0;
function Group({candidate,version,language,width,badge,reordered}){
 const[active,setActive]=useState('sessions'),[feedback]=useState(()=>new NavigationFeedback()),[settlements,setSettlements]=useState(0);
 const seats=useMemo(()=>{const labels=[gui.devices_tab,gui.sessions_tab,gui.accounts_tab,gui.workspaces_tab,gui.browser_tab],all=keys.map((key,index)=>{const Glyph=icons[index];return{key,name:labels[index],get glyph(){if(floating)window.glyphReads++;return <Glyph/>},badge:key==='sessions'?badge:undefined};});if(reordered)all.unshift(all.pop());return{shown:all.slice(0,4),more:all.slice(4)};},[language,badge,reordered]);
 const go=useCommittedCallback(key=>{window.navigationAction={version,key};feedback.confirm(active,key);startTransition(()=>setActive(key));}),more=useCommittedCallback(()=>window.navigationAction={version,key:'settings'}),me=useCommittedCallback(()=>window.navigationAction={version,key:'me'});
 const Control=floating?FloatNav:candidate&&${process.env.NAV_RENDER_BASELINE!=='1'}?LandingStrip:LandingStripBody;
 return <section data-navigation-group={candidate?'candidate':'baseline'} style={{width}}><div className="flex h-pane-head"><Control seats={seats.shown} more={seats.more} active={active} feedback={feedback} moreOn={seats.more.some(seat=>seat.key===active)} onGo={go} onMore={more} onMe={me} portalMenu/></div><output data-active>{active}</output><button data-settle onClick={()=>{if(feedback.snapshot())feedback.settle(active);else feedback.confirm(active,active);setSettlements(value=>value+1);}}>Same selected value, change feedback snapshot</button><output data-settlements>{settlements}</output></section>;
}
function Probe(){const[version,update]=useState(0),[language,setLanguage]=useState(speaking()),[width,resize]=useState(floating?350:320),[badge,setBadge]=useState(0),[reordered,reorder]=useState(false);return <main style={{padding:20}}>
 <button data-update onClick={()=>update(value=>value+1)}>Unrelated owner update</button><button data-language onClick={()=>{speakLang(language==='en'?'zh':'en');setLanguage(speaking());}}>Language</button><button data-resize onClick={()=>resize(value=>value===320?380:320)}>Resize</button><button data-badge onClick={()=>setBadge(value=>value?0:3)}>Badge</button><button data-order onClick={()=>reorder(value=>!value)}>Order</button><button data-theme onClick={()=>document.documentElement.dataset.theme=document.documentElement.dataset.theme==='dark'?'light':'dark'}>Theme</button>
 <output data-version>{version}</output><div style={{display:'flex',gap:24}}>{!floating&&<Group width={width} version={version} language={language} badge={badge} reordered={reordered}/>}<Group candidate width={width} version={version} language={language} badge={badge} reordered={reordered}/></div></main>;}
import {flushSync} from 'react-dom';
import {PaneBar} from '/src/components/PaneBar';
import {TabSheetRows} from '/src/components/SessionBar';
function ReadingActions(){
 const [revision,update]=useState(0);
 window.refreshOwner=()=>flushSync(()=>update(index=>index+1));
 return <main>
   <PaneBar title="Sessions" seat="side" searchLabel="Find a session" query="" onQuery={()=>{}}/>
   <TabSheetRows faces={[]} active="" onFocus={()=>{}} onClose={()=>{}} newLabel="New tab" onNew={()=>window.newActionVersion=revision}/>
   <output data-version>{revision}</output>
 </main>;
}
createRoot(document.getElementById('root')).render(<TooltipProvider>{location.search==='?actions'?<ReadingActions/>:<Probe/>}</TooltipProvider>);
`);
let server;
try{
 server=await createServer({root:gui,configFile:join(gui,'vite.config.ts'),plugins:[baselinePlugin],cacheDir:join(fixture,'.vite'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port:0,hmr:false},logLevel:'error'});await server.listen();const port=server.httpServer.address().port;
 for(const engine of engines){
  const browser=await({chromium,webkit}[engine]).launch({headless:true}),page=await browser.newPage({viewport:{width:1100,height:760}}),result={engine,passed:false},errors=[];results.push(result);page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(error.name));let stage=1;
  try{
   await page.goto('http://127.0.0.1:'+port+'/'+basename(fixture)+'/index.html');await page.evaluate(()=>document.fonts.ready);if(settleBaseline)assert(baselineTransforms>0,'the old SDK boundary was not loaded');
   await page.waitForFunction(()=>[...document.querySelectorAll('[data-navigation-group]')].every(group=>group.querySelector('.lg-tab-bar-glass')?.style.getPropertyValue('--lg-rim')&&group.querySelector('[data-rail-more]')?.style.getPropertyValue('--lg-rim')));
   await page.waitForFunction(()=>!document.querySelector('[data-navigation-group] [inert]'));
   result.readiness=await page.evaluate(settleNavigationMaterials);
   await page.evaluate(()=>{
    const owners=new Map(),counts={baseline:[0,0],candidate:[0,0]},nodes=[],events=[];let dropped=0;
    for(const group of document.querySelectorAll('[data-navigation-group]'))[group.querySelector('.lg-tab-bar-glass'),group.querySelector('[data-rail-more]')].forEach((node,index)=>{if(!node)throw Error('real navigation material missing');owners.set(node,[group.dataset.navigationGroup,index]);nodes.push(node);});
    const observer=new MutationObserver(rows=>{for(const row of rows){const[key,index]=owners.get(row.target);counts[key][index]++;if(events.length<128)events.push({at:performance.now(),groupCode:key==='baseline'?1:2,roleCode:index+1,version:Number(document.querySelector('[data-version]').textContent)});else dropped++;}});for(const node of owners.keys())observer.observe(node,{attributes:true,attributeFilter:['style','data-rim']});window.navigationRender={counts,nodes,observer,events,get dropped(){return dropped;}};
   });
   stage=2;for(let index=1;index<=30;index++){await page.locator('[data-update]').click();await page.waitForFunction(value=>document.querySelector('[data-version]').textContent===String(value),index);}
   await page.waitForFunction(()=>window.navigationRender.counts.baseline[0]>=30);result.ownerCounts=await page.evaluate(()=>structuredClone(window.navigationRender.counts));assert.deepEqual(result.ownerCounts.candidate,[0,0],'unchanged wide navigation refitted on unrelated owner commits');
   stage=3;const candidate=page.locator('[data-navigation-group=candidate]'),tabs=candidate.locator('[data-landing-strip]').getByRole('tab'),seat=key=>tabs.filter({has:page.locator('[data-landing='+key+']')});
   // Public store updates, but every effective SDK prop remains unchanged.
   for(let index=1;index<=30;index++){await candidate.locator('[data-settle]').click();await page.waitForFunction(value=>document.querySelector('[data-navigation-group=candidate] [data-settlements]').textContent===String(value),index);}
   result.settledValueCounts=await page.evaluate(()=>structuredClone(window.navigationRender.counts.candidate));assert.deepEqual(result.settledValueCounts,[0,0],'same effective selection refitted the SDK on pending/settled snapshots');
   for(let index=0;index<30;index++){const key=index%2?'sessions':'devices';await seat(key).click();await page.waitForFunction(value=>{const root=document.querySelector('[data-navigation-group=candidate]');return root.querySelector('[data-active]').textContent===value&&[...root.querySelectorAll('[data-landing-strip] [role=tab]')].some(tab=>!tab.closest('[aria-hidden=true],[inert]')&&tab.getClientRects().length&&tab.querySelector('[data-landing='+value+']')&&tab.getAttribute('aria-selected')==='true');},key);}
   await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));result.selectionCounts=await page.evaluate(()=>structuredClone(window.navigationRender.counts.candidate));assert(result.selectionCounts[0]-result.settledValueCounts[0]>=30,'actual selection must still update the SDK');assert.equal(result.selectionCounts[1],0,'ordinary selection refitted the unchanged More control');assert.deepEqual(await page.evaluate(()=>window.navigationAction),{version:30,key:'sessions'});
   await page.evaluate(()=>window.navigationRender.observer.disconnect());
   stage=4;result.stepCode=1;result.specialInputs=await exerciseSpecialInputs(page,{selector:'[data-navigation-group=candidate] [data-landing-strip]',indices:[0,1],kind:'main'});await page.waitForFunction(()=>{const root=document.querySelector('[data-navigation-group=candidate]');return root.querySelector('[data-active]').textContent==='devices'&&[...root.querySelectorAll('[data-landing-strip] [role=tab]')].some(tab=>!tab.closest('[aria-hidden=true],[inert]')&&tab.querySelector('[data-landing=devices]')&&tab.getAttribute('aria-selected')==='true');});assert.deepEqual(await page.evaluate(()=>window.navigationAction),{version:30,key:'devices'},'real rapid/drag/keyboard handling must still reach the current route owner');
   result.stepCode=2;await candidate.locator('[data-rail-more]').click();await page.locator('[data-more-landing=browser]').click();await page.waitForFunction(()=>document.querySelector('[data-navigation-group=candidate] [data-active]').textContent==='browser');assert.deepEqual(await page.evaluate(()=>window.navigationAction),{version:30,key:'browser'});await page.locator('[data-nav-menu]').waitFor({state:'detached'});
   await candidate.locator('[data-rail-more]').click();await page.locator('[data-nav-more-page]').click();assert.deepEqual(await page.evaluate(()=>window.navigationAction),{version:30,key:'settings'});await page.locator('[data-nav-menu]').waitFor({state:'detached'});await candidate.locator('[data-rail-more]').click();await page.locator('[data-nav-me]').click();assert.deepEqual(await page.evaluate(()=>window.navigationAction),{version:30,key:'me'});await page.locator('[data-nav-menu]').waitFor({state:'detached'});
   stage=5;await page.locator('[data-badge]').click();await seat('sessions').locator('[data-nav-badge]').waitFor();assert.equal(await seat('sessions').locator('[data-nav-badge]').innerText(),'3');await page.locator('[data-badge]').click();await page.waitForFunction(()=>!document.querySelector('[data-navigation-group=candidate] [data-nav-badge]'));assert.equal(await candidate.locator('[data-nav-badge]').count(),0);
   await page.locator('[data-order]').click();await page.waitForFunction(()=>document.querySelector('[data-navigation-group=candidate] [data-landing-strip] [role=tab] [data-landing]')?.getAttribute('data-landing')==='browser');assert.equal(await tabs.first().locator('[data-landing]').getAttribute('data-landing'),'browser');
   const oldName=await seat('devices').locator('[data-landing]').getAttribute('title');await page.locator('[data-language]').click();await page.waitForFunction(old=>[...document.querySelectorAll('[data-navigation-group=candidate] [data-landing-strip] [role=tab]')].some(tab=>{const icon=tab.querySelector('[data-landing=devices]');return icon?.getAttribute('title')&&icon.getAttribute('title')!==old;}),oldName);assert.notEqual(await seat('devices').locator('[data-landing]').getAttribute('title'),oldName,'catalog language must invalidate navigation seats');
   result.stepCode=1;await page.evaluate(()=>document.fonts.ready);await page.waitForFunction(()=>!document.querySelector('[data-navigation-group=candidate] [data-morphing]'));await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));await page.evaluate(observeControlTheme,{selector:'[data-navigation-group=candidate] .lg-tab-bar-glass'});await page.locator('button[data-theme]').click();await page.waitForFunction(controlThemeSettled);result.theme=await page.evaluate(stopControlTheme);
   result.stepCode=2;const before=await candidate.locator('[data-landing-strip]').evaluate(node=>({width:node.getBoundingClientRect().width,rim:node.querySelector('.lg-tab-bar-glass').style.getPropertyValue('--lg-rim')}));await page.locator('[data-resize]').click();await page.waitForFunction(before=>{const node=document.querySelector('[data-navigation-group=candidate] [data-landing-strip]');return node.getBoundingClientRect().width>before.width&&node.querySelector('.lg-tab-bar-glass').style.getPropertyValue('--lg-rim')!==before.rim;},before);
   assert(await page.evaluate(()=>window.navigationRender.nodes.every(node=>node.isConnected)),'memoization replaced a mounted SDK control');
   stage=6;await page.evaluate(()=>{document.documentElement.setAttribute('data-window-transparent','');document.documentElement.setAttribute('data-window-native-chrome','');window.dispatchEvent(new Event('khor:window-surface'));});await candidate.locator('[data-landing-strip][data-navigation-glass-native]').waitFor();await candidate.locator('[data-landing-strip]').getByRole('tab').first().click();assert.equal(await candidate.locator('[data-active]').innerText(),'browser');assert.deepEqual(await page.evaluate(()=>window.navigationAction),{version:30,key:'browser'});assert.deepEqual(errors,[]);
   stage=7;
   await page.setViewportSize({width:390,height:844});
   await page.goto('http://127.0.0.1:'+port+'/'+basename(fixture)+'/index.html?floating');
   const floating=page.locator('[data-float-nav]'),device=floating.locator('[data-nav-item=devices]').first();
   await device.waitFor({state:'attached'});
   const initial=await page.evaluate(()=>window.glyphReads);assert(initial>=4);
   for(let index=1;index<=30;index++){
    await page.locator('[data-update]').click();
    await page.waitForFunction(n=>Number(document.querySelector('[data-version]').textContent)===n,index);
   }
   result.extraGlyphReads=await page.evaluate(()=>window.glyphReads)-initial;
   assert.equal(result.extraGlyphReads,0,'Narrow navigation rebuilt its items on unrelated shell updates');
   await floating.getByRole('tab').first().click();
   await page.waitForFunction(()=>document.querySelector('[data-active]').textContent==='devices');
   assert.deepEqual(await page.evaluate(()=>window.navigationAction),{version:30,key:'devices'});
   await page.locator('[data-badge]').click();
   await floating.locator('[data-nav-badge]').first().waitFor({state:'attached'});
   assert.equal(await floating.locator('[data-nav-badge]').first().textContent(),'3');
   // Frequent shell refreshes during history scrolling must not ask the SDK
   // to morph controls whose content did not change. Only count synchronous
   // width reads during the owner commits, excluding idle animation work.
   stage=8;
   await page.goto('http://127.0.0.1:'+port+'/'+basename(fixture)+'/index.html?actions');
   await page.locator('[data-search-open]').first().waitFor({state:'visible'});
   await page.locator('[data-tab-sheet-new]').first().waitFor({state:'visible'});
   await page.evaluate(()=>document.fonts.ready);
   result.actionWidths=await page.evaluate(()=>{
    const elements=['[data-search-open]','[data-tab-sheet-new]'].map(selector=>document.querySelector(selector));
    const original=window.getComputedStyle,reads=[0,0];
    window.getComputedStyle=function(node,...args){
     const style=original.call(this,node,...args),index=elements.indexOf(node);
     if(index<0)return style;
     return new Proxy(style,{get(target,key){
      if(key==='width')reads[index]++;
      const value=Reflect.get(target,key,target);
      return typeof value==='function'?value.bind(target):value;
     }});
    };
    try{for(let i=0;i<30;i++)window.refreshOwner();}
    finally{window.getComputedStyle=original;}
    return {reads,retained:elements.every(node=>node.isConnected),version:Number(document.querySelector('[data-version]').textContent)};
   });
   assert.deepEqual(result.actionWidths,{reads:[0,0],retained:true,version:30});
   await page.locator('[data-tab-sheet-new]').first().click();
   assert.equal(await page.evaluate(()=>window.newActionVersion),30);
   await page.locator('[data-search-open]').first().click();
   await page.waitForFunction(()=>document.activeElement?.matches('[data-pane-bar] input'));
   assert.deepEqual(errors,[]);result.passed=true;
  }catch(error){result.stageCode=stage;result.kindCode=error.name==='TimeoutError'?3:error.code==='ERR_ASSERTION'?1:2;result.line=Number(error.stack?.match(/check-navigation-render-ui\.mjs:(\d+)/)?.[1]??0);result.state=await page.evaluate(()=>{const keys=['devices','sessions','quota','workspaces','browser','settings','me'],code=value=>keys.indexOf(value)+1,root=document.querySelector('[data-navigation-group=candidate]'),selected=[...root?.querySelectorAll('[data-landing-strip] [role=tab]')??[]].find(tab=>!tab.closest('[aria-hidden=true],[inert]')&&tab.getAttribute('aria-selected')==='true');return{routeCode:code(root?.querySelector('[data-active]')?.textContent),selectedCode:code(selected?.querySelector('[data-landing]')?.getAttribute('data-landing')),actionCode:code(window.navigationAction?.key),actionVersion:window.navigationAction?.version??-1,version:Number(document.querySelector('[data-version]')?.textContent??-1),events:window.navigationRender?.events??[],dropped:window.navigationRender?.dropped??0};}).catch(()=>null);}
  finally{await page.evaluate(stopControlTheme).catch(()=>{});await page.evaluate(()=>{window.navigationRender?.observer.disconnect();delete window.navigationRender;}).catch(()=>{});await page.close();await browser.close();await writeFile(join(out,'navigation-render.json'),JSON.stringify({scope:'real wide and narrow navigation render lifecycle; not native performance acceptance',results}));}
 }
}finally{await server?.close();await rm(fixture,{recursive:true,force:true});}
assert.equal(results.length,engines.length);assert(results.every(row=>row.passed),'navigation rendering regression');
