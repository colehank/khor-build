import assert from 'node:assert/strict';

/** Exercise App's public navigation roads against the real inline editor.
 * Custom events below are the existing composer/native-resume entry points;
 * no React callbacks, native markers or source modules are replaced. */
export async function checkSettingsNavigationGuards(page,{mobile,width}) {
 await page.setViewportSize({width,height:900});
 const initial=await page.evaluate(()=>({tabs:JSON.parse(localStorage.getItem('khor.sessions.tabs'))}));
 const devices=await page.evaluate(async()=>(await fetch('/api/devices',{method:'POST',body:'{}'})).json());
 const target=initial.tabs.tabs.find(id=>id!==initial.tabs.active);
 assert(target,'The fixture must provide another existing session for the resume event');
 const keys=page.locator('[data-key-row-settings]:visible');
 const guard=page.locator('[data-task-discard]:visible');
 const results=[];
 let notificationKey,notificationTarget;
 const url='https://navigation-guard.invalid/settings-draft';
 const snapshot=()=>page.evaluate(async()=>({
  place:JSON.parse(localStorage.getItem('khor.place')),
  tabs:JSON.parse(localStorage.getItem('khor.sessions.tabs')),
  saved:localStorage.getItem('khor.term-key-row'),
  name:document.querySelector('[data-key-row-settings] [data-key-entry-name]')?.value,
  steps:document.querySelector('[data-key-row-settings] [data-key-entry-steps]')?.textContent,
  pages:await (await fetch('/api/tabs_list',{method:'POST',body:JSON.stringify({kind:'page'})})).json(),
  banners:[...document.querySelectorAll('[data-notification-banner]')].map(node=>node.getAttribute('data-notification-banner')),
 }));
 const begin=async(label,notices=false)=>{
  // A fresh fixture route isolates each attempt; the normal App restores it.
  // This setup never runs during the attempted navigation or its decision.
  await page.evaluate(({tabs,device})=>{
   localStorage.setItem('khor.sessions.tabs',JSON.stringify(tabs));
   localStorage.setItem('khor.place',JSON.stringify({landing:'devices',screen:'list',device}));
   localStorage.setItem('khor.settings-pane','session');
   localStorage.setItem('khor.more-page','session');
  },{tabs:initial.tabs,device:devices[0].id});
  const address=new URL(page.url());if(notices)address.searchParams.set('notices','1');else address.searchParams.delete('notices');
  await page.goto(address.href);
  await page.locator('[data-nav-more]:visible,[data-rail-more]:visible').first().click();
  await page.locator('[data-nav-more-page]:visible').click();
  if(mobile)await page.locator('[data-more-open="session"]:visible').click();
  await page.locator('[data-setting-row-name="term-key-row"]:visible').click();
  await page.locator('[data-settings-toolbar] [data-key-row-add]:visible').click();
  await keys.locator('[data-skbtn="{Enter}"]').click();
  await keys.locator('[data-key-entry-name]').fill(label);
  await page.waitForFunction(()=>{const place=JSON.parse(localStorage.getItem('khor.place'));return place.more==='session'&&place.screen==='detail';});
 };
 const event=(name,detail)=>page.evaluate(({name,detail})=>window.dispatchEvent(detail===undefined?new Event(name):new CustomEvent(name,{detail})),{name,detail});
 const cases=[
  ...(!mobile?[{
   name:'primary-tab',act:()=>page.getByRole('tab',{name:'会话',exact:true}).click(),
   landed:()=>page.waitForFunction(()=>JSON.parse(localStorage.getItem('khor.place')).landing==='sessions'&&JSON.parse(localStorage.getItem('khor.place')).more===null),
  },{
   name:'my-khor',act:async()=>{await page.locator('[data-rail-more]:not([inert], [inert] *):visible').click();await page.locator('[data-nav-me]:visible').click();},
   landed:()=>page.waitForFunction(()=>JSON.parse(localStorage.getItem('khor.place')).more==='me'),
  },{
   name:'diagnostic-category',act:()=>page.locator('[data-settings-navigation] [data-more-open="doctor"]:visible').click(),
   landed:()=>page.locator('[data-more-page="doctor"]:visible').waitFor(),
  }]:[]),
  {
   name:'new-session-event',act:()=>event('khor:new-session',{machine:'',dir:''}),
   landed:async()=>{await page.locator('[data-new-session-sidebar]:visible').waitFor();assert.equal(await page.locator('[data-new-session-sidebar]:visible').count(),1);},
  },{
   name:'import-session-event',act:()=>event('khor:import-sessions'),
   landed:async()=>{await page.locator('[data-import-sidebar]:visible').waitFor();assert.equal(await page.locator('[data-import-sidebar]:visible').count(),1);},
  },{
   name:'open-session-event',act:()=>event('khor:open-session',{id:target}),
   landed:()=>page.waitForFunction(target=>{const place=JSON.parse(localStorage.getItem('khor.place')),tabs=JSON.parse(localStorage.getItem('khor.sessions.tabs'));return place.landing==='sessions'&&place.more===null&&place.screen==='detail'&&tabs.active===target;},target),
  },{
   name:'open-url-event',act:()=>event('khor:open-url',{machine:devices[0].name,url}),
   landed:()=>page.waitForFunction(async url=>{const state=await (await fetch('/api/tabs_list',{method:'POST',body:JSON.stringify({kind:'page'})})).json();return state.tabs.filter(tab=>tab.url===url).length===1;},url),
  },{
   name:'notification',notices:true,
   prepare:async()=>{
    const banner=page.locator('[data-notification-banner]').first();
    await page.locator('[data-lab-notice-trigger]').click();await banner.waitFor();
    notificationKey=await banner.getAttribute('data-notification-banner');
    [,notificationTarget]=JSON.parse(notificationKey);
   },
   act:async()=>{
    const banner=page.locator('[data-notification-banner]').first();
    assert.equal(await banner.getAttribute('data-notification-banner'),notificationKey,'The requested banner must remain available');
    await banner.locator('[data-notification-open]').click();
   },
   landed:()=>page.waitForFunction(target=>{const place=JSON.parse(localStorage.getItem('khor.place')),tabs=JSON.parse(localStorage.getItem('khor.sessions.tabs'));return place.landing==='sessions'&&place.more===null&&place.screen==='detail'&&tabs.active===target;},notificationTarget),
  },
 ];
 for(const entry of cases){
  await begin('Unsaved '+entry.name,entry.notices);
  await entry.prepare?.();
  const before=await snapshot();
  await entry.act();
  await page.waitForFunction(()=>document.querySelector('[data-task-discard]')?.getClientRects().length||!document.querySelector('[data-key-row-settings] [data-key-entry-name]'));
  assert.equal(await guard.count(),1,entry.name+' must request draft approval before leaving the settings editor');
  await guard.waitFor();
  assert.deepEqual(await snapshot(),before,entry.name+' must defer every route, selection and tab change until the decision');
  await guard.getByRole('button',{name:'继续编辑',exact:true}).click();
  await guard.waitFor({state:'hidden'});
  assert.deepEqual(await snapshot(),before,entry.name+' cancellation must retain the draft, source page and selection');
  assert.equal(await keys.count(),1);
  await entry.act();await guard.waitFor();
  await guard.getByRole('button',{name:'不保存',exact:true}).click();
  await entry.landed();
  if(entry.name==='diagnostic-category')await keys.waitFor({state:'hidden'});
  else await page.locator('[data-settings-shell]').waitFor({state:'detached'});
  assert.equal(await page.locator('[data-task-discard]:visible').count(),0,entry.name+' must finish without a second decision');
  await page.waitForFunction(({landing,more})=>{const place=JSON.parse(localStorage.getItem('khor.place'));return place.landing===landing&&place.more===more;},
   {landing:['my-khor','diagnostic-category'].includes(entry.name)?'devices':entry.name==='open-url-event'?'browser':'sessions',more:entry.name==='my-khor'?'me':entry.name==='diagnostic-category'?'doctor':null});
  const after=await snapshot();
  assert.equal(after.saved,before.saved,entry.name+' must not save the discarded key');
  if(entry.name==='open-session-event')assert.deepEqual(after.tabs,{...before.tabs,active:target},'Resume focuses the existing session once without adding tabs');
  else if(entry.name==='notification'){
   assert.deepEqual(after.tabs,{tabs:before.tabs.tabs.includes(notificationTarget)?before.tabs.tabs:[...before.tabs.tabs,notificationTarget],active:notificationTarget},'Notification opens its exact session once');
   assert(!after.banners.includes(notificationKey),'Only approval dismisses the clicked banner');
  }
  else assert.deepEqual(after.tabs,before.tabs,entry.name+' must not create or focus a session as a partial transition');
  if(entry.name==='open-url-event'){
   assert.equal(after.pages.tabs.length,before.pages.tabs.length+1,'Only approval creates exactly one browser tab');
   const opened=after.pages.tabs.filter(tab=>tab.url===url);assert.equal(opened.length,1);assert.equal(after.pages.active,opened[0].id);
  }else assert.deepEqual(after.pages,before.pages,entry.name+' must not create or focus browser tabs');
  assert.equal(after.place.landing,['my-khor','diagnostic-category'].includes(entry.name)?'devices':entry.name==='open-url-event'?'browser':'sessions');
  assert.equal(after.place.more,entry.name==='my-khor'?'me':entry.name==='diagnostic-category'?'doctor':null);
  assert.equal(after.place.device,before.place.device,'Navigation must retain the previous machine selection');
  results.push({name:entry.name,cancelled:true,approved:true,tabs:after.tabs.tabs.length});
 }
 return {results,uncovered:['Native Cmd1–5, CmdW, diagnostic and settings:open require a real native event host; the browser leaves app-only keys to its host']};
}
