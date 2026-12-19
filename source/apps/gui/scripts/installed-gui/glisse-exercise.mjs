// Real native-renderer input only. evaluate() reads state; it never clicks,
// fabricates a response, changes application state, or replaces a clock.
import assert from 'node:assert/strict';
import {setTimeout as delay} from 'node:timers/promises';
export const BUTTONS='button.lg-tab,a.lg-tab,[role=tab]';
const buttons=(page,selector)=>page.locator(selector).filter({visible:true}).first().locator(BUTTONS).filter({visible:true});
export async function controlState(page,selector){
 return page.locator(selector).filter({visible:true}).first().evaluate((root,buttonSelector)=>{
  const nodes=[...root.querySelectorAll(buttonSelector)].filter(node=>node.getClientRects().length&&!node.closest('[aria-hidden=true],[inert]'));
  return{selected:nodes.findIndex(node=>node.hasAttribute('data-selected')||node.getAttribute('aria-selected')==='true'),width:root.getBoundingClientRect().width,height:root.getBoundingClientRect().height,
   entries:nodes.map((node,index)=>({index,disabled:node.disabled||node.getAttribute('aria-disabled')==='true',landing:node.querySelector('[data-landing]')?.dataset.landing??null,segment:node.querySelector('[data-segment]')?.dataset.segment??null,more:!!node.querySelector('[data-nav-more]')}))};
 },BUTTONS);
}
export async function waitSelection(page,{selector,index,application=false,kind}){
 await page.waitForFunction(({selector,index,application,kind,buttonSelector})=>{
  const root=[...document.querySelectorAll(selector)].find(node=>node.getClientRects().length);if(!root)return false;
  const nodes=[...root.querySelectorAll(buttonSelector)].filter(node=>node.getClientRects().length&&!node.closest('[aria-hidden=true],[inert]')),button=nodes[index];if(!button)return false;
  if(!(button.hasAttribute('data-selected')||button.getAttribute('aria-selected')==='true'))return false;
  if(!application)return true;
  const landing=button.querySelector('[data-landing]')?.dataset.landing,segment=button.querySelector('[data-segment]');
  if(kind==='main'){let place;try{place=JSON.parse(localStorage.getItem('khor.place'))}catch{return false};return landing&&place?.landing===landing&&!place.more;}
  if(segment?.dataset.on!=='true')return false;
  if(kind==='new'){const launch=document.querySelector('[data-new-session-launch]');return launch&&(segment.dataset.segment==='terminal'?launch.dataset.kind==='shell':launch.dataset.kind!=='shell');}
  return true;
 },{selector,index,application,kind,buttonSelector:BUTTONS});
}
export function clickExercise({selector,indices,application=false,kind}){
 assert(indices.length>=2);
 return async page=>{
  const state=await controlState(page,selector),position=indices.indexOf(state.selected),target=indices[(Math.max(0,position)+1)%indices.length];
  await buttons(page,selector).nth(target).click();await waitSelection(page,{selector,index:target,application,kind});
 };
}
export async function exerciseSpecialInputs(page,{selector,indices,application=false,kind,onPhase}){
 onPhase?.('rapid');
 const state=await controlState(page,selector);assert(indices.length>=2&&indices.every(index=>state.entries[index]&&!state.entries[index].disabled));
 // Distinct native clicks without waiting for each destination's data load.
 let last;const position=Math.max(0,indices.indexOf(state.selected));
 for(let index=0;index<8;index++){last=indices[(position+index+1)%indices.length];await buttons(page,selector).nth(last).click({noWaitAfter:true});}
 await waitSelection(page,{selector,index:last,application,kind});await delay(1200);
 onPhase?.('drag');
 const before=await controlState(page,selector),cancelTarget=indices.find(index=>index!==before.selected),target=await buttons(page,selector).nth(cancelTarget).boundingBox();assert(target);
 const viewport=await page.evaluate(()=>({height:innerHeight})),root=await page.locator(selector).filter({visible:true}).first().boundingBox();
 await page.mouse.move(target.x+target.width/2,target.y+target.height/2);await page.mouse.down();
 const outside=root.y+root.height+40<viewport.height?root.y+root.height+40:Math.max(1,root.y-40);
 await page.mouse.move(target.x+target.width/2,outside,{steps:8});await page.mouse.up();await delay(1200);
 assert.equal((await controlState(page,selector)).selected,before.selected,'a drag released outside committed another choice');
 if(application&&before.selected>=0)await waitSelection(page,{selector,index:before.selected,application,kind});
 // Choose adjacent real destinations so a narrow More menu is never treated
 // as an ordinary route. Home is exercised after moving to the second one.
 onPhase?.('keyboard');
 const first=indices.find(index=>indices.includes(index+1));assert(first!==undefined,'no adjacent enabled keyboard pair');
 if((await controlState(page,selector)).selected!==first){await buttons(page,selector).nth(first).click();await waitSelection(page,{selector,index:first,application,kind});}
 await buttons(page,selector).nth(first).focus();await page.keyboard.press('ArrowRight');await waitSelection(page,{selector,index:first+1,application,kind});
 await page.keyboard.press('Home');await waitSelection(page,{selector,index:0,application,kind});
 return{rapidClicks:8,cancelledDifferentTargetDrags:1,keyboardArrow:true,keyboardHome:true};
}
export async function ensureSessions(page,selector){
 await page.keyboard.press('Escape');
 const already=await page.evaluate(()=>{try{const place=JSON.parse(localStorage.getItem('khor.place'));return place?.landing==='sessions'&&!place.more}catch{return false}});
 if(!already){const state=await controlState(page,selector),entry=state.entries.find(entry=>entry.landing==='sessions');assert(entry,'sessions is not an available native navigation target');await buttons(page,selector).nth(entry.index).click();await waitSelection(page,{selector,index:entry.index,application:true,kind:'main'});}
}
export async function openApplicationControl(page,{nav,kind}){
 await page.locator(nav).filter({visible:true}).first().waitFor();await ensureSessions(page,nav);
 if(kind==='main')return nav;
 const header=kind==='import'?'[data-import-header]':'[data-new-session-header]';
 if(!await page.locator(header).filter({visible:true}).count()){
  await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item="'+(kind==='import'?'import':'new')+'"]:visible').click();
 }
 await page.locator(header).filter({visible:true}).first().waitFor();
 return header+' [data-segmented]';
}
export async function closeApplicationControl(page,kind){
 if(kind==='main')return;
 const header=page.locator(kind==='import'?'[data-import-header]':'[data-new-session-header]').filter({visible:true}).first();
 await header.getByRole('button',{name:/^返回$|^Back$/}).click();await header.waitFor({state:'hidden'});
}
export async function exerciseNavigationGuard(page,{nav}){
 await ensureSessions(page,nav);
 const keyRowBefore=await page.evaluate(()=>localStorage.getItem('khor.term-key-row'));
 // Glisse also paints an aria-hidden copy of this label inside the lens.
 const narrowMore=buttons(page,nav).filter({has:page.locator('[data-nav-more]')});
 if(await narrowMore.count())await narrowMore.click();else await page.locator('[data-rail-more]:visible').first().click();
 await page.locator('[data-nav-more-page]:visible').click();
 await page.locator('[data-more-open=session]:visible').first().waitFor();
 const initial=await controlState(page,nav);
 await page.locator('[data-more-open=session]:visible').first().click();
 await page.locator('[data-setting-row-name=term-key-row]:visible').click();await page.locator('[data-key-row-add]:visible').first().click();
 const name=page.locator('[data-key-entry-name]:visible');await name.fill('RC44 pending navigation fixture');
 const target=initial.entries.find(entry=>entry.landing==='devices')??initial.entries.find(entry=>entry.landing&&entry.landing!=='sessions');assert(target);
 const discard=page.locator('[data-task-discard]:visible'),footer=()=>discard.locator('[data-slot=dialog-footer] button').filter({visible:true});
 const back=()=>page.locator('[data-settings-toolbar] [data-more-back]:visible').click();
 const narrow=nav==='[data-float-nav]';
 const visibleNav=page.locator(nav).filter({visible:true});
 const verifyGuard=async()=>{
  if(narrow)assert.equal(await visibleNav.count(),0,'the tab bar leaked into focused settings');
  else assert.equal((await controlState(page,nav)).selected,initial.selected,'blocked navigation changed the selected route');
 };
 // A narrow detail covers its tab bar. Exercise both native Escape and
 // nested Back there. A wide editor can also test a direct tab switch.
 const leave=()=>narrow?page.keyboard.press('Escape'):buttons(page,nav).nth(target.index).click();
 for(const attempt of [leave,back]){
  await attempt();await discard.waitFor();await verifyGuard();
  await footer().first().click();await discard.waitFor({state:'hidden'});
  assert.equal(await name.inputValue(),'RC44 pending navigation fixture');await verifyGuard();
 }
 await leave();await discard.waitFor();await footer().last().click();await discard.waitFor({state:'hidden'});
 if(narrow){
  await page.locator('[data-key-row-add]:visible').first().waitFor();
  await back();await page.locator('[data-setting-row-name=term-key-row]:visible').waitFor();
  await back();await visibleNav.first().waitFor();
  assert.equal((await controlState(page,nav)).selected,initial.selected,'return changed the underlying route');
  await buttons(page,nav).nth(target.index).click();
 }
 await waitSelection(page,{selector:nav,index:target.index,application:true,kind:'main'});
 await page.locator('[data-key-entry-editor]').waitFor({state:'hidden'});
 assert(await page.evaluate(before=>localStorage.getItem('khor.term-key-row')===before,keyRowBefore),'discarded settings were written');
 return{blockedSelectionPreserved:true,rejectPreservedEditor:true,backRejectedWithoutSaving:true,confirmedDestination:true,discardDidNotWrite:true};
}
