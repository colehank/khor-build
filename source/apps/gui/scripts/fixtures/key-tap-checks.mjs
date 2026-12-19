import assert from 'node:assert/strict';

// Replay the native failure's event order, with no compatibility click.
// These are DOM event-contract checks; UIKit/WKWebView remain separate gates.
export async function checkKeyTap(page) {
 const sent=()=>page.evaluate(()=>window.__keyWire.data);
 const clear=()=>page.evaluate(()=>window.__keyWire.clear());
 const stroke=async(key,kind='tap',compatibility=false)=>{
  const cap=page.locator(`[data-term-key="${key}"]`).first();await cap.scrollIntoViewIfNeeded();
  return cap.evaluate((button,{kind,compatibility})=>{
   const r=button.getBoundingClientRect(),x=kind==='leave'?r.right-2:r.x+r.width/2,y=kind==='floor'?r.y-1:r.y+r.height/2;
   const touch=(id,dx=0)=>({identifier:id,target:button,clientX:x+dx,clientY:y,pageX:x+dx,pageY:y});
   const pointer=(type,dx=0)=>button.dispatchEvent(new PointerEvent(type,{bubbles:true,cancelable:true,pointerId:91,pointerType:'touch',isPrimary:true,button:0,buttons:type==='pointerup'?0:1,clientX:x+dx,clientY:y}));
   // WebKit exposes native Touch objects but disallows their constructor.
   // Supply the captured event fields explicitly for this controlled replay.
   const emit=(type,touches,changed)=>{const event=new Event(type,{bubbles:true,cancelable:true});Object.defineProperties(event,{touches:{value:touches},targetTouches:{value:touches},changedTouches:{value:changed}});return button.dispatchEvent(event);};
   if(kind!=='end'){
    if(kind!=='no-pointer-down')pointer('pointerdown');emit('touchstart',kind==='multi'?[touch(91),touch(92)]:[touch(91)],[touch(91)]);
    if(kind==='start')return;
   }
   const dx=kind==='drag'?30:kind==='outside'?r.width+10:kind==='leave'?7:0;
   if(dx){pointer('pointermove',dx);emit('touchmove',[touch(91,dx)],[touch(91,dx)]);}
   if(kind==='blur')window.dispatchEvent(new Event('blur'));
   if(kind==='cancel'){pointer('pointercancel');emit('touchcancel',[],[touch(91)]);}
   else{if(kind!=='no-pointer-up')pointer('pointerup',dx);emit('touchend',[],[touch(91,dx)]);}
   // The failed native sequence continued with mousemove, but no mousedown/click.
   button.dispatchEvent(new MouseEvent('mousemove',{bubbles:true,clientX:x,clientY:y}));
   if(compatibility)button.dispatchEvent(new MouseEvent('click',{bubbles:true,cancelable:true,detail:1}));
  },{kind,compatibility});
 };
 const tab=page.locator('[data-term-key="tab"]').first();await tab.scrollIntoViewIfNeeded();
 await page.getByRole('button',{name:'Key menu: One',exact:true}).click();
 const menu=page.locator('[data-popup-menu]:visible');await menu.waitFor();await clear();
 await tab.tap();await menu.waitFor({state:'hidden'});
 assert.deepEqual(await sent(),[],'the first outside touch only dismisses the production menu');
 await tab.tap();assert.deepEqual(await sent(),['\t'],'the next touch activates the key normally');
 await page.evaluate(()=>window.__keyWire.focus());
 for(const [key,bytes] of [['tab','\t'],['backtab','\x1b[Z']]){
  await clear();await stroke(key);assert.deepEqual(await sent(),[bytes],`${key}: a complete touch sends once without a compatibility click`);
  await clear();await stroke(key,'tap',true);assert.deepEqual(await sent(),[bytes],`${key}: a later compatibility click cannot send twice`);
  await clear();await stroke(key,'floor');assert.deepEqual(await sent(),[bytes],`${key}: the enlarged touch floor stays active`);
  for(const kind of ['drag','outside','leave','cancel','multi','blur','no-pointer-down','no-pointer-up']){
   await clear();await stroke(key,kind,true);assert.deepEqual(await sent(),[],`${key}: ${kind} cancels activation and its later click`);
  }
 }
 const attach=page.locator('[data-term-key="attach"]');
 await stroke('attach');await page.waitForFunction(()=>document.querySelector('[data-term-key="attach"]')?.getAttribute('aria-expanded')==='true');
 await stroke('attach','tap',true);await page.waitForFunction(()=>document.querySelector('[data-term-key="attach"]')?.getAttribute('aria-expanded')==='false');
 assert.deepEqual(await page.evaluate(()=>window.__keyWire.attachments),['open','close'],'attachment touch opens and closes once, including a compatibility click');
 await page.evaluate(()=>window.__keyWire.attachmentEnabled(false));await attach.waitFor({state:'visible'});await page.waitForFunction(()=>document.querySelector('[data-term-key="attach"]')?.disabled);
 await stroke('attach','tap',true);assert.deepEqual(await page.evaluate(()=>window.__keyWire.attachments),['open','close'],'disabled attachment control never activates');
 for(const key of ['tab','backtab']){
  const cap=page.locator(`[data-term-key="${key}"]`).first();
  await clear();await cap.click();assert.equal((await sent()).length,1,'mouse remains a single activation after touch cancellation');
  for(const press of ['Enter','Space']){await clear();await cap.focus();await page.keyboard.press(press);assert.equal((await sent()).length,1,`${press} activates a focused key once`);}
 }
 await page.clock.install();await clear();await stroke('tab','start');await page.clock.runFor(900);
 const held=(await sent()).length;assert(held>1,'a real held-key timer still repeats');
 await stroke('tab','end',true);assert.equal((await sent()).length,held,'release and compatibility click add no key after a repeat');
 await page.clock.runFor(1000);assert.equal((await sent()).length,held,'repeat stops at release');
 return 'touch activation survives missing clicks, cancels gestures, deduplicates clicks and preserves mouse, keyboard and repeat';
}
