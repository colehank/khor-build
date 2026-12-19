import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import path from 'node:path';
import {waitForPreparedHistoryTail} from './history-readiness.mjs';

export async function checkLongHistory(browser,{port,report,mobile=false,short=false,engine='chromium'}){
 const name=`long-history-${engine}-${mobile?'mobile':'desktop'}-${short?'small-pages':'normal-pages'}`;
 const context=await browser.newContext({viewport:mobile?{width:390,height:844}:{width:1280,height:900},isMobile:mobile,hasTouch:mobile});
 const page=await context.newPage(),errors=[];page.setDefaultTimeout(15000);page.on('pageerror',e=>errors.push(String(e)));
 const stats=()=>page.evaluate(async()=>{const response=await fetch('/api/__ai_preview/history-stats',{method:'POST',headers:{'content-type':'application/json'},body:'{}'});return response.json();});
 const geometry=()=>page.locator('[data-chat-scroll]').evaluate(el=>({top:el.scrollTop,height:el.scrollHeight,viewport:el.clientHeight,items:el.querySelectorAll('[data-history-key]').length}));
 let fill,read,atLatest;
 try{
  await page.goto(`http://127.0.0.1:${port}/app/?scene=gui&machines=3&history=long${short?'&short-pages=1':''}`);
  const scroller=page.locator('[data-chat-scroll]:visible');await scroller.waitFor();
  await page.waitForFunction(()=>document.querySelector('[data-chat-column]')?.textContent.includes('第240轮'),null,{timeout:15000});
  // Tiny wire pages may reveal text before the initial readable viewport is
  // prepared. Start the gesture at the same ready tail required after Return.
  await waitForPreparedHistoryTail(page);
  fill={...await geometry(),io:await stats()};
  assert(fill.items<=512,'Rendered history stays bounded');
  const currentTurn=page.locator('[data-turn-index-entry][aria-current="location"]');
  let latestTurn;
  if(mobile)assert.equal(await page.locator('[data-chat-turn-index],[data-turn-index-empty]').count(),0,'Narrow reading has no turn rail or reserved gutter');
  else{await currentTurn.waitFor();assert((await currentTurn.getAttribute('aria-label')).startsWith('第240轮'),'Opening at the tail highlights the latest turn');latestTurn=await currentTurn.getAttribute('data-turn-index-entry');}
  await page.screenshot({path:path.join(report,name+'-initial.png')});
  const bounds=await scroller.boundingBox();await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);
  for(let i=0;i<5;i++){
   // Playwright exposes no mobile WebKit wheel input. This suite checks
   // pagination/scroll anchoring; physical touch gestures have their own Lab.
   const delta=-Math.max(600,bounds.height);
   if(mobile&&engine==='webkit')await scroller.evaluate((node,amount)=>node.scrollBy(0,amount),delta);
   else await page.mouse.wheel(0,delta);
   await page.waitForTimeout(160);
  }
  await page.waitForFunction(async before=>{const r=await fetch('/api/__ai_preview/history-stats',{method:'POST',headers:{'content-type':'application/json'},body:'{}'});return (await r.json()).backward>before;},fill.io.backward);
  read={...await geometry(),io:await stats()};assert(read.height-read.viewport-read.top>32,'Older loading keeps the reader away from the latest tail');
  if(!mobile){await page.waitForFunction(latest=>{
   const active=document.querySelector('[data-turn-index-entry][aria-current="location"]');
   return active&&active.getAttribute('data-turn-index-entry')!==latest;
  },latestTurn);
  assert.equal(await currentTurn.count(),1,'One reading position owns the current mark');
  assert.equal(await currentTurn.locator('[data-turn-current]').count(),1);}
  const bottom=page.locator('[data-chat-bottom]:not([aria-hidden="true"])');await bottom.waitFor();assert.equal(await bottom.innerText(),'');assert.equal(await bottom.evaluate(node=>node.hasAttribute('data-glass-circle')),true);
  const place=await bottom.evaluate(node=>{
   const button=node.getBoundingClientRect(),composer=node.closest('[data-chat-box]').getBoundingClientRect();
   return {right:composer.right-button.right,gap:composer.top-button.bottom,expectedGap:parseFloat(getComputedStyle(node).getPropertyValue('--gap-in'))};
  });
  assert(Math.abs(place.right)<1,'Return glass aligns with the composer right edge');
  assert(Math.abs(place.gap-place.expectedGap)<1,'Return glass floats above the composer');
  await page.screenshot({path:path.join(report,name+'-older.png')});
  await bottom.click();await page.waitForFunction(()=>{const e=document.querySelector('[data-chat-scroll]');return e&&Math.abs(e.scrollHeight-e.clientHeight-e.scrollTop)<2&&e.textContent.includes('第240轮');});
  // The live tail fills two viewports of readable history, sometimes across
  // many tiny pages. Context menus intentionally dismiss on scroll, so finish
  // that automatic preparation before testing their interactions.
  await waitForPreparedHistoryTail(page);
  atLatest={...await geometry(),io:await stats()};assert.equal(await bottom.count(),0);assert(atLatest.items<=512);
  await checkMessageActions(page,context,{mobile,engine,report,name});
  if(mobile)assert.equal(await page.locator('[data-chat-turn-index],[data-turn-index-empty]').count(),0,'Pagination and return keep the narrow reading column free of the desktop rail');
  else await checkTurnRail(page,{report,name});
 }catch(error){errors.push(String(error));await writeFile(path.join(report,name+'-body.txt'),(await page.locator('body').innerText()).slice(0,20000));}
 finally{await page.screenshot({path:path.join(report,name+'.png')});await writeFile(path.join(report,name+'-diagnosis.json'),JSON.stringify({fill,read,atLatest,current:await geometry().catch(()=>null),io:await stats().catch(()=>null),errors},null,2));await context.close();}
 return {name,fill,read,atLatest,errors};
}

export async function checkTurnRail(page,{report,name}){
 const rail=page.locator('[data-chat-turn-index]');
 const ticks=rail.locator('[data-turn-index-entry]');
 const transcript=page.locator('[data-chat-scroll]');
 const railScroll=rail.locator('[data-turn-index-scroll]');
 await ticks.first().waitFor();
 await page.mouse.move(0,0);
 await page.waitForFunction(()=>{
  const rail=document.querySelector('[data-turn-index-scroll]');
  return rail&&rail.scrollHeight>rail.clientHeight&&rail.getAttribute('aria-busy')==='false';
 });
 await transcript.evaluate(element=>{element.scrollTop=element.scrollHeight;});
 const tailGap=element=>element.scrollHeight-element.clientHeight-element.scrollTop;
 const before=await transcript.evaluate(tailGap);
 const activeEntry=await rail.locator('[aria-current="location"]').getAttribute('data-turn-index-entry');
 const stats=()=>page.evaluate(async()=>(await fetch('/api/__ai_preview/history-stats',{method:'POST',headers:{'content-type':'application/json'},body:'{}'})).json());
 const directory=await stats();
 // This is a watched session: its 700 ms tail poll remains active while the
 // reader explores the directory. Those same-cursor polls are not pagination.
 const tailCursor=directory.last.findLast(read=>read.newer)?.cursor;
 assert(tailCursor,'The watched transcript has an established tail cursor');
 assert(directory.turnPages>=8,'All 240 turns come from bounded directory pages');
 const rowHeight=await ticks.first().evaluate(tick=>tick.getBoundingClientRect().height);
 assert.equal(Math.round(await railScroll.evaluate(rail=>rail.scrollHeight)/rowHeight),240,'All 240 real fixture prompts are navigable');
 assert.equal(await railScroll.evaluate(element=>element.hasAttribute('data-cut-top')&&getComputedStyle(element).maskImage!=='none'),true,'The upper edge suggests more history');
 assert.equal(await railScroll.evaluate(element=>getComputedStyle(element).scrollbarWidth),'none','The rail hides its native scrollbar');
 const glyph=await rail.locator('[data-turn-index-favorites] svg').boundingBox(),mark=await ticks.first().locator('[data-turn-tick]').boundingBox();
 assert(Math.abs(glyph.x+glyph.width/2-mark.x-mark.width/2)<1,'The favorite control and ticks share the same axis');
 // Navigate the rail to an off-screen turn without paging the transcript.
 await railScroll.hover();
 await page.mouse.wheel(0,-240);
 await railScroll.evaluate(element=>{element.scrollTop=0;});
 const firstTurn=rail.locator('[data-index="0"] [data-turn-index-entry]');
 await firstTurn.waitFor();
 const entry=await firstTurn.getAttribute('data-turn-index-entry');
 const explored=await stats(),newReads=explored.pages-directory.pages;
 assert.equal(explored.backward,directory.backward,'Exploring the turn index reads no older transcript pages');
 assert(newReads<=explored.last.length,'All reads during directory exploration remain observable');
 assert(explored.last.slice(explored.last.length-newReads).every(read=>read.newer&&read.cursor===tailCursor),
  'Directory exploration permits only the existing live tail poll, with no transcript pagination');
 const tick=rail.locator(`[data-turn-index-entry="${entry}"]`);
 const preview=page.locator(`[data-turn-preview="${entry}"][data-state="open"]`);
 const prompt=await tick.getAttribute('aria-label');
 assert(prompt.startsWith('第1轮'),'The earliest prompt is available from the directory');
 await page.mouse.move(0,0);
 await page.waitForFunction(()=>!document.querySelector('[data-turn-proximity]'));
 await tick.evaluate(element=>element.scrollIntoView({block:'center',inline:'nearest',behavior:'instant'}));
 const tickLeft=(await tick.locator('[data-turn-tick]').boundingBox()).x;
 await tick.hover();
 await preview.getByText(prompt,{exact:true}).waitFor();
 assert.notEqual(entry,activeEntry);
 assert.equal(await tick.getAttribute('aria-current'),null,
  'Previewing an earlier turn does not select it as the reading position');
 assert.equal(await tick.evaluate(element=>getComputedStyle(element).backgroundColor),'rgba(0, 0, 0, 0)','Hover leaves the tick button transparent');
 await page.waitForFunction(()=>{
  const widths=[0,1,2,3].map(distance=>document.querySelector(`[data-turn-proximity="${distance}"]`)?.getBoundingClientRect().width);
  return widths.every((width,index)=>width>0&&(index===0||width<widths[index-1]));
 },null,{timeout:3500});
 assert(Math.abs((await tick.locator('[data-turn-tick]').boundingBox()).x-tickLeft)<1,'Hover extends the tick to the right from a fixed left edge');
 const save=preview.locator('[data-turn-preview-save]');
 assert.equal(await save.locator('path').getAttribute('fill'),'none');
 const card=await preview.boundingBox();
 await page.mouse.move(card.x+card.width/2,card.y+card.height/2);
 await save.click();
 await tick.and(rail.locator('[data-bookmarked]')).waitFor();
 assert.equal(await transcript.locator('[data-turn-flash]').count(),0,'Bookmarking does not affect the transcript');
 await tick.locator('[data-turn-bookmark-dot]').waitFor();
 assert.equal(await save.locator('path').getAttribute('fill'),'currentColor');
 assert(await rail.locator('[data-turn-tick="neighbor"]').count()>0,'The neighboring marks use a secondary highlight');
 assert(Math.abs(await transcript.evaluate(tailGap)-before)<2,'Rail paging, previewing and bookmarking leave the transcript at the same position relative to the tail');
 await page.screenshot({path:path.join(report,name+'-turn-preview.png'),animations:'disabled'});
 await tick.focus();
 await tick.press('ArrowRight');
 assert(await save.evaluate(button=>button===document.activeElement),'Keyboard users can enter the preview');
 await save.press('Escape');
 assert(await tick.evaluate(button=>button===document.activeElement),'Escape restores the tick focus');
 await tick.hover();
 const markAfterBookmark=tick.locator('[data-turn-tick][data-turn-proximity="0"]');
 await markAfterBookmark.waitFor();
 await tick.click();
 const target=transcript.locator('[data-said][data-turn-flash]').filter({hasText:prompt});
 await target.waitFor();
 const pulse=await target.locator('[data-turn-flash-layer]').evaluate(layer=>{
  const timing=layer.getAnimations()[0]?.effect?.getTiming();
  return timing && {iterations:timing.iterations,duration:timing.duration};
 });
 assert(pulse?.iterations===1 && pulse.duration>=500 && pulse.duration<1000,'The selected turn flashes once for a visible fraction of a second in the production build');
 await page.waitForFunction(text=>{
  const transcript=document.querySelector('[data-chat-scroll]');
  const target=Array.from(transcript.querySelectorAll('[data-said][data-turn-flash]')).find(item=>item.textContent.includes(text));
  if(!target)return false;
  const bounds=target.getBoundingClientRect(),scroll=transcript.getBoundingClientRect();
  return bounds.top<scroll.bottom&&bounds.bottom>scroll.top;
 },prompt);
 await target.waitFor({state:'detached'});
 await markAfterBookmark.waitFor();
 assert.equal(await transcript.locator('.bg-brand-wash').count(),0,'Timeline jumps do not leave a persistent highlight');
 assert.equal(await tick.getAttribute('aria-current'),'location','The landed turn becomes the reading position');
 await page.mouse.move(0,0);
 await markAfterBookmark.waitFor({state:'detached'});
 await page.reload();
 await rail.locator('[data-turn-index-favorites]').click();
 const favorite=ticks.and(rail.locator(`[data-turn-index-entry="${entry}"]`));
 await favorite.hover();
 await preview.getByText(prompt,{exact:true}).waitFor();
 assert.equal(await save.getAttribute('aria-pressed'),'true','Bookmarked locations survive a reload');
 await save.click();
 await favorite.and(rail.locator('[data-bookmarked]')).waitFor({state:'detached'});
}

async function checkMessageActions(page,context,{mobile,engine,report,name}){
 const message=page.locator('[data-chat-message] [data-message-actions]').last();await message.scrollIntoViewIfNeeded();
 assert.equal(await page.getByText('带回输入',{exact:true}).count(),0);
 const tool=message.locator('[data-message-copy]');
 await page.mouse.move(0,0);assert(await tool.isVisible(),'The latest finished answer offers Copy at rest');
 const body=await message.locator('[data-md]').first().boundingBox(),glyph=await tool.locator('svg').boundingBox();
 assert(Math.abs(glyph.x-body.x)<=1,'The visible copy icon starts at the answer text edge');
 assert.equal(await page.locator('[data-chat-column] [data-message-copy]:visible').count(),1);
 const previous=page.locator('[data-chat-message] [data-message-actions]').nth(-2);
 if(mobile){
  const box=await tool.boundingBox();assert(box.width>=44&&box.height>=44,'Touch copy keeps a finger-sized target');
  assert.equal(await previous.locator('[data-message-copy]').isVisible(),false);
 }else{
  await previous.hover();assert(await previous.locator('[data-message-copy]').isVisible());assert.equal(await tool.isVisible(),false);
  await page.mouse.move(0,0);assert(await tool.isVisible());
 }
 await page.evaluate(()=>{window.__chatCopied=null;window.__chatCopyFails=true;Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async text=>{if(window.__chatCopyFails)throw new Error('Synthetic permission denial');window.__chatCopied=text;}}});});
 const menuMessage=mobile?previous:message;
 const openMenu=async()=>{
  // Radix retains the closing menu during its exit animation. Never mistake
  // that old Copy item for the result of the next physical long press.
  await page.locator('[data-row-menu]').waitFor({state:'detached'});
  await menuMessage.scrollIntoViewIfNeeded();
  await menuMessage.evaluate(async node=>{
   const view=node.closest('[data-chat-scroll]');
   let previous='',since=performance.now();
   const started=since;
   while(performance.now()-started<3000){
    await new Promise(requestAnimationFrame);
    const state=[view.scrollTop,view.scrollHeight,node.getBoundingClientRect().top].join('/');
    if(state!==previous){previous=state;since=performance.now();}
    else if(performance.now()-since>=200)return;
   }
   throw new Error('The message must finish scrolling before its context menu opens');
  });
  const b=await menuMessage.boundingBox(),x=b.x+b.width/2,y=b.y+Math.min(b.height/2,20);
  if(mobile&&engine==='chromium'){
   const touch=await context.newCDPSession(page);await touch.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x,y}]});
   await page.locator('[data-row-menu]:visible [data-menu-item="copy"]').waitFor();await touch.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});await touch.detach();
  }else await menuMessage.click({button:'right',position:{x:b.width/2,y:Math.min(b.height/2,20)}});
  // The SDK's spring clips unpainted rows. A stable bounding box alone does
  // not mean the requested row has entered the painted, clickable surface.
  await page.waitForFunction(()=>{
   const content=document.querySelector('[data-row-menu][data-phase="open"] .lg-menu-content');
   return content&&getComputedStyle(content).clipPath==='none';
  });
 };
 if(!mobile){
  await message.hover();await tool.waitFor();await tool.click();
  await page.waitForFunction(()=>[...document.querySelectorAll('[data-message-copy]')].some(b=>b.getAttribute('aria-label')==='重试复制'));
  await page.evaluate(()=>window.__chatCopyFails=false);await tool.click();
  await page.waitForFunction(()=>!!window.__chatCopied);assert((await tool.getAttribute('aria-label'))==='已复制');
 }else{
  await openMenu();await page.locator('[data-menu-item="copy"]').click();
  await page.locator('[data-menu-note=copy]').waitFor();assert.equal(await page.locator('[data-row-menu]:visible').count(),1,'Copy failure remains actionable');
  await page.evaluate(()=>window.__chatCopyFails=false);await page.locator('[data-menu-item="copy"]').click();
  await page.waitForFunction(()=>!!window.__chatCopied);
 }
 await openMenu();await page.locator('[data-menu-item="select-text"]').click();
 const selection=page.locator('[data-message-selection]');await selection.waitFor();
 assert.equal(await selection.innerText(),await page.evaluate(()=>window.__chatCopied));
 assert.equal(await selection.evaluate(node=>{const style=getComputedStyle(node);return style.userSelect??style.webkitUserSelect;}),'text');
 await page.screenshot({path:path.join(report,name+'-select-text.png'),animations:'disabled'});
 await page.keyboard.press('Escape');await selection.waitFor({state:'detached'});
}
