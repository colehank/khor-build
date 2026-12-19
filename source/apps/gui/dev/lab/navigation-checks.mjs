import {DECK_ACTION_REACH,DECK_HANDOFF} from '../../src/lib/deck-intent.ts';
import assert from 'node:assert/strict';

/** Prefer the header Back action; edge navigation supports buttonless frames. */
export async function backFromConversation(page){
  const back=page.locator('[data-lab-model-back]:not([inert]):visible').first();
  if(await back.count()){await back.click();return;}
  await page.locator('[data-session-header]:not([inert],[inert] *):visible').evaluate(async header=>{
    const host=header.closest('[data-swipe-host]');if(!host)throw new Error('Conversation has no back-gesture owner');
    const bounds=host.getBoundingClientRect(),start=bounds.left+4,end=bounds.left+bounds.width*.7,y=bounds.top+Math.min(200,bounds.height/2);
    const send=(type,x)=>{const point=new Touch({identifier:1,target:host,clientX:x,clientY:y,pageX:x,pageY:y,screenX:x,screenY:y});host.dispatchEvent(new TouchEvent(type,{bubbles:true,cancelable:true,touches:type==='touchend'?[]:[point],changedTouches:[point]}));};
    send('touchstart',start);await new Promise(requestAnimationFrame);send('touchmove',end);await new Promise(requestAnimationFrame);send('touchend',end);
  });
}

export async function checkMobileNavigation(page,scene,items,capture,operation='browse') {
  const content=scene==='content';
  const reach=DECK_ACTION_REACH.bottom;
  const selector=content?'[data-content-visible="true"] [data-deck-band]:visible':'[data-session-screen] > [data-session-bar] [data-deck-band]:visible';
  const trigger=page.locator(selector).first();
  const bounds=await trigger.boundingBox();assert(bounds,'The production navigation control must be visible');
  const fromHeader=await trigger.evaluate(el=>!!el.closest('[data-session-header]'));
  const origin={x:bounds.x+bounds.width/2,y:bounds.y+bounds.height/2};
  const touch=await trigger.evaluate(el=>parseFloat(getComputedStyle(el).getPropertyValue('--touch')));
  const session=await page.context().newCDPSession(page);
  const send=(type,point)=>session.send('Input.dispatchTouchEvent',{type,touchPoints:point?[{...point,id:1}]:[]});
  const snapshot=()=>page.evaluate(async content=>content
    ? await (await fetch('/api/tabs_list',{method:'POST',body:JSON.stringify({kind:'content'})})).json()
    : JSON.parse(localStorage.getItem('khor.sessions.tabs')),content);
  const count=value=>value.tabs.length;
  const start=async()=>{
    await send('touchStart',origin);
    await page.locator('[data-lab-left-fan]').waitFor();
  };
  const move=async(dx,dy)=>{await send('touchMove',{x:origin.x+dx,y:origin.y+(fromHeader?-dy:dy)});};
  const action=async(distance)=>{
    await move(0,-distance);
  };
  const before=await snapshot();
  const created=()=>page.waitForFunction(async({content,n})=>{
    const state=content?await(await fetch('/api/tabs_list',{method:'POST',body:JSON.stringify({kind:'content'})})).json():JSON.parse(localStorage.getItem('khor.sessions.tabs'));
    return state.tabs.length===n+1;
  },{content,n:count(before)});
  try {
    if(operation==='create'){
      await start();await action(touch*(reach.create+.4));
      await page.locator('[data-lab-fan-new][data-active]').waitFor();
      assert.deepEqual(await snapshot(),before,'Near action only previews before release');
      await send('touchEnd');
      if(!content){await page.locator('[data-new-session-form]:visible').waitFor();assert.deepEqual(await snapshot(),before,'New opens the session form without creating a tab before confirmation');await capture('create-form');return;}
      await created();
      await page.waitForTimeout(300);
      assert.equal(count(await snapshot()),count(before)+1,'Pointer and touch completion create exactly one tab');
      await capture('created');return;
    }
    await start();
    const fan=page.locator('[data-lab-left-fan]');
    const order=await fan.evaluate(el=>{
      const bounds=sel=>el.querySelector(sel).getBoundingClientRect();
      const selected=bounds('[data-selected] .lab-fan-face');
      const others=[...el.querySelectorAll('[data-lab-fan-session]:not([data-selected]) .lab-fan-face')];
      const faces=[...el.querySelectorAll('[data-lab-fan-session]')];
      return {
        currentY:selected.y+selected.height/2,
        otherY:others.map(face=>{const r=face.getBoundingClientRect();return r.y+r.height/2;}),
        top:Math.min(...faces.map(face=>face.getBoundingClientRect().top)),
        bottom:Math.max(...faces.map(face=>face.getBoundingClientRect().bottom)),
        upright:faces.every(face=>face.querySelector('.lab-fan-face').getBoundingClientRect().bottom<=face.querySelector('[data-lab-fan-title]').getBoundingClientRect().top+1),
        nearTop:bounds('[data-lab-fan-new]').top,nearBottom:bounds('[data-lab-fan-new]').bottom,
        farTop:bounds('[data-lab-fan-overview]').top,farBottom:bounds('[data-lab-fan-overview]').bottom
      };
    });
    assert(order.upright,'Each session title is below its avatar');
    if(fromHeader){
      assert(order.otherY.every(y=>y>order.currentY),'Header hold places the current session at the apex of an inverted U');
      assert(order.bottom<=order.nearTop && order.nearBottom<=order.farTop,'New and All follow the candidates in downward order');
      if(order.otherY.length===4){
        const [outerLeft,innerLeft,innerRight,outerRight]=order.otherY;
        assert(outerLeft>innerLeft && Math.abs(outerLeft-outerRight)<1 && Math.abs(innerLeft-innerRight)<1,'Both sides of the arc descend equally regardless of title wrapping');
      }
    }else{
      assert(order.otherY.every(y=>y<order.currentY),'Bottom hold places the current session at the bottom of the U');
      assert(order.top>=order.nearBottom && order.nearTop>=order.farBottom,'New and All follow the candidates in upward order');
    }
    await move(-36,0);
    await page.waitForFunction(()=>Number(document.querySelector('[data-lab-left-fan]')?.getAttribute('data-fan-pulse'))>=1);
    if(items===2)await page.waitForFunction(()=>Number(document.querySelector('[data-lab-left-fan]')?.getAttribute('data-fan-pulse'))>=3);
    const geometry=await page.evaluate(()=>{
      const fan=document.querySelector('[data-lab-left-fan]');
      const box=el=>{const r=el.getBoundingClientRect();return {left:r.left,top:r.top,right:r.right,bottom:r.bottom};};
      const visible=[...fan.querySelectorAll('[data-lab-fan-session]')].filter(el=>Number(getComputedStyle(el).opacity)>.3);
      const titles=visible.map(el=>box(el.querySelector('[data-lab-fan-title]')));
      const identities=visible.map(box);
      const actions=[...fan.querySelectorAll('[data-lab-fan-new],[data-lab-fan-overview]')].map(box);
      const badge=fan.querySelector('[data-lab-fan-opened]');
      const current=badge?{badge:box(badge),avatar:box(badge.closest('.lab-fan-face-identity')),onAvatar:!!badge.closest('[data-opened] .lab-fan-face'),inTitle:!!badge.closest('[data-lab-fan-title]')}:null;
      const intersects=(a,b)=>a.left<b.right&&a.right>b.left&&a.top<b.bottom&&a.bottom>b.top;
      return {frame:box(fan),slots:Number(fan.dataset.fanSlots),titles,actions,identities,current,ids:visible.map(el=>el.getAttribute('data-lab-fan-session')),
        selected:fan.querySelectorAll('[data-selected]').length,opened:fan.querySelectorAll('[data-opened]').length,
        collision:actions.some(a=>identities.some(b=>intersects(a,b))),height:innerHeight,width:innerWidth};
    });
    await capture('following',geometry);
    assert.equal(geometry.slots,5,'The normal phone viewport retains the existing five candidate seats');
    assert.equal(geometry.selected,1,'A cyclic presentation selects exactly one slot');
    assert(geometry.opened<=1,'The actual opened identity has one marker rather than marking every cyclic copy');
    assert(geometry.current?.onAvatar&&!geometry.current.inTitle,'Current session is marked on its avatar, outside the title');
    const {badge,avatar}=geometry.current;
    assert((badge.left+badge.right)/2<(avatar.left+avatar.right)/2&&(badge.top+badge.bottom)/2>(avatar.top+avatar.bottom)/2,'The current-session check sits at the avatar lower left');
    assert(geometry.titles.length>=Math.min(items,3),'Visible identities include the adjacent sessions');
    assert.equal(new Set(geometry.ids).size,geometry.ids.length,'A short cycle shows each identity once');
    assert.equal(geometry.collision,false,'Action prompts must stay outside full candidate identities, including entering avatars');
    for(const r of [...geometry.identities,...geometry.actions])assert(r.left>=-1&&r.right<=geometry.width+1&&r.top>=0&&r.bottom<=geometry.height+1,'Arc identities and actions must fit the actual App viewport');
    assert.deepEqual(await snapshot(),before,'Following and cycling only preview; the opened state remains unchanged');
    assert.equal(await page.locator('[data-lab-fan-hint]').count(),0,'Switching needs no release instruction');
    await move(0,0);
    await page.waitForFunction(()=>document.querySelector('[data-lab-left-fan]')?.hasAttribute('data-fan-cancel'));
    assert.equal(await page.locator('[data-lab-fan-hint]').count(),0,'Returning home needs no keep-current annotation');
    await capture('home');
    await send('touchEnd');
    await page.locator('[data-lab-left-fan]').waitFor({state:'detached'});
    assert.deepEqual(await snapshot(),before,'Returning home and releasing keeps the original session or content tab');

    await start();
    const entry=async progress=>{
      await action(touch*(reach.create-1.2+1.2*progress));
      await page.waitForFunction(progress=>Math.abs(Number(document.querySelector('[data-lab-fan-actions]')?.getAttribute('data-entry'))-progress*progress*(3-2*progress))<.01,progress);
    };
    await entry(.5);await page.locator('[data-lab-fan-actions][data-entering]').waitFor();
    const entryContour=await page.locator('[data-lab-fan-bond] path').getAttribute('d');
    await entry(.75);await entry(.5);
    assert.equal(await page.locator('[data-lab-fan-bond] path').getAttribute('d'),entryContour,'Withdrawing into the candidate area retraces the first glass handoff');
    assert.deepEqual(await snapshot(),before,'Entry deformation previews without creating or switching tabs');
    if(items===5)for(const [name,progress] of [['start',.15],['stretch',.35],['waist',.5],['gather',.7],['finish',.9]]){await entry(progress);await capture('entry-'+name);}
    await action(touch*(reach.create+.4));
    await page.locator('[data-lab-fan-new][data-active]').waitFor();
    assert.deepEqual(await snapshot(),before,'Near action is a preview before release');
    await page.waitForFunction(()=>{const label=document.querySelector('[data-lab-fan-new][data-active]>span');return label&&Number(getComputedStyle(label).opacity)>.99;});
    await capture('new-preview');
    const cursor=page.locator('[data-lab-fan-cursor]'),anchor=page.locator('[data-lab-fan-arc-anchor]');
    assert.equal(await cursor.count(),1,'One active point owns the entire gesture');
    const frozen=await page.locator('[data-lab-left-fan]').evaluate(el=>({position:el.dataset.fanPosition,cursor:el.dataset.fanCursor,selected:el.dataset.fanSelected}));
    const parkedBefore=await anchor.boundingBox();
    for(const progress of [.95,.75,.5,.25,.05]){
      await entry(progress);await page.waitForFunction(()=>document.querySelector('[data-lab-left-fan]')?.getAttribute('data-fan-intent')==='handoff');
      const state=await page.locator('[data-lab-left-fan]').evaluate(el=>({position:el.dataset.fanPosition,cursor:el.dataset.fanCursor,selected:el.dataset.fanSelected}));
      assert.deepEqual(state,frozen,'The whole arc waits until the glass return completes');
      assert.equal(await page.locator('[data-lab-fan-new][data-active]').count(),0,'An in-flight point has no early New release destination');
      if(items===5)await capture('return-'+String(progress));
    }
    await page.waitForTimeout(items===5?1500:180);
    assert.equal(await page.locator('[data-lab-left-fan]').getAttribute('data-fan-position'),frozen.position,'Waiting midway cannot advance hidden candidates');
    await entry(0);await page.waitForFunction(()=>document.querySelector('[data-lab-left-fan]')?.getAttribute('data-fan-intent')==='switch');
    const landed=await cursor.boundingBox();assert(Math.abs(landed.x-parkedBefore.x)<.1&&Math.abs(landed.y-parkedBefore.y)<.1,'The point rejoins its original arc position');
    assert.equal(await page.locator('[data-lab-left-fan]').getAttribute('data-fan-position'),frozen.position,'Rejoining does not jump the candidate');
    if(items===5)await capture('rejoined');
    await entry(.5);await send('touchEnd');await page.locator('[data-lab-left-fan]').waitFor({state:'detached'});
    assert.deepEqual(await snapshot(),before,'Releasing the entry handoff keeps the opened session');
    await start();await action(touch*(reach.create+.4));await page.locator('[data-lab-fan-new][data-active]').waitFor();
    const parked=await anchor.boundingBox();
    await move(touch*.15,-touch*(reach.create+.4));
    await action(touch*(reach.overview-DECK_HANDOFF.exchange/2));
    await page.locator('[data-lab-fan-bond][data-connected]').waitFor();
    const exchange=await page.locator('[data-lab-fan-actions]').getAttribute('data-transfer');
    assert(Number(exchange)>.4&&Number(exchange)<.6,'The attachment is a continuous middle state');
    assert.equal((await page.locator('[data-lab-fan-bond] path').getAttribute('d')).match(/M /g).length,1,'Joined glass is one continuous outline with no internal rims');
    assert(await page.locator('[data-lab-fan-surface]').evaluate(el=>getComputedStyle(el).clipPath!=='none'),'The glass material follows the deformed outline');
    assert.equal(await page.locator('[data-lab-fan-actions] .glass').count(),1,'One material surface owns both deforming lobes');
    const cursorDuring=await anchor.boundingBox();assert(Math.abs(cursorDuring.x-parked.x)<.01&&Math.abs(cursorDuring.y-parked.y)<.01,'The faint arc anchor keeps the departure position while the active point moves');
    assert.deepEqual(await snapshot(),before,'The lens exchange previews without creating or switching');
    await capture('handoff');
    if(items===5)for(const [name,progress] of [['stretch',.12],['joining',.3],['waist',.5],['splitting',.7],['release',.88]]){
      await action(touch*(reach.overview-DECK_HANDOFF.exchange+DECK_HANDOFF.exchange*progress));
      await page.waitForFunction(progress=>Math.abs(Number(document.querySelector('[data-lab-fan-actions]')?.getAttribute('data-transfer'))-progress*progress*(3-2*progress))<.01,progress);
      await capture('morph-'+name);
    }
    await action(touch*(reach.overview-DECK_HANDOFF.exchange/2));await send('touchEnd');
    await page.locator('[data-lab-left-fan]').waitFor({state:'detached'});
    assert.deepEqual(await snapshot(),before,'Releasing the New / All handoff also keeps the current session');
    await start();await action(touch*(reach.create+.4));
    await page.locator('[data-lab-fan-new][data-active]').waitFor();
    await action(touch*(reach.overview+.6));
    await page.locator('[data-lab-fan-overview][data-active]').waitFor();
    assert.deepEqual(await snapshot(),before,'Passing new on the way to all must not create a tab');
    await page.waitForFunction(()=>{const current=document.querySelector('[data-lab-fan-overview][data-active]>span'),previous=document.querySelector('[data-lab-fan-new]>span');return current&&Number(getComputedStyle(current).opacity)>.99&&(!previous||Number(getComputedStyle(previous).opacity)<.01);});
    const actionBounds=await page.locator('[data-lab-fan-overview][data-active]').boundingBox();
    const viewport=page.viewportSize();assert(actionBounds.x>=0&&actionBounds.x+actionBounds.width<=viewport.width&&actionBounds.y>=0&&actionBounds.y+actionBounds.height<=viewport.height,'The expanded All prompt must fit after its glass transition');
    const cursorFar=await anchor.boundingBox();assert(Math.abs(cursorFar.x-parked.x)<.01&&Math.abs(cursorFar.y-parked.y)<.01,'Selecting All preserves the departure anchor');
    await capture('all-preview');
    await send('touchEnd');
    const rows=page.locator('.mobile-content-overview-list:visible,[data-tab-sheet]:visible');
    await rows.waitFor();
    assert(await rows.locator('[data-tab-sheet-new]').evaluate(el=>!!(el.compareDocumentPosition(el.parentElement.querySelector('[data-tab-sheet-row]'))&Node.DOCUMENT_POSITION_FOLLOWING)),'New tab is the first list action');
    assert.deepEqual(await snapshot(),before,'Opening all tabs preserves the current tab identities');
    await capture('all-tabs');
    {
      const sheet=page.locator('.mobile-content-sheet:visible,[data-tab-sheet]:visible');
      const sdk=sheet.locator('xpath=ancestor::dialog[1]');
      if(await sdk.count()){
        assert.equal(await sdk.locator('.lg-sheet-handle').count(),1,'The SDK owns one sheet handle outside the task content');
        const panel=await sdk.locator('.lg-sheet-panel').boundingBox(),viewport=page.viewportSize();
        assert(panel&&panel.x>=0&&panel.x+panel.width<=viewport.width&&Math.min(panel.y+panel.height,viewport.height)>Math.max(panel.y,0),'The SDK panel intersects its clipped visible sheet');
        await page.waitForFunction(()=>{const node=document.querySelector('[data-tab-sheet-new]');if(!node)return false;const box=node.getBoundingClientRect();return box.top>=0&&box.bottom<=innerHeight;});
      }else{
      const grab=sheet.locator('[data-place-grab],[data-sheet-grabber]');
      assert.equal(await grab.count(),1,'The actual content sheet owns its expansion handle');
      const height=await sheet.evaluate(el=>el.closest('[data-session-screen]')?.clientHeight??visualViewport?.height??innerHeight);
      if(await sheet.getAttribute('data-detent')!=='full')await grab.click();
      await page.waitForFunction(height=>[...document.querySelectorAll('.mobile-content-sheet,[data-tab-sheet]')].some(el=>el.getClientRects().length&&el.getAttribute('data-detent')==='full'&&Math.abs(el.getBoundingClientRect().height-height)<=1),height);
      assert(Math.abs((await sheet.boundingBox()).height-height)<=1,'The existing highest sheet detent fills its actual session viewport');
      }
      await capture('full-sheet');
    }
    await rows.locator('[data-tab-sheet-new]').click();
    if(content)await created();else{await page.locator('[data-new-session-form]:visible').waitFor();assert.deepEqual(await snapshot(),before,'New from All opens the same uncommitted sidebar form');}
  }finally{
    await send('touchCancel').catch(()=>{});
    await session.detach();
  }
}
