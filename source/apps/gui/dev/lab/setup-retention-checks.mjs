import assert from 'node:assert/strict';
import path from 'node:path';

// SDK menu transitions briefly retain inert rehearsal nodes inside a trigger.
// Compare the user-facing selection, not duplicated hidden textContent.
function selectionState(node){
  const text=selector=>{
    const clone=node.querySelector(selector).cloneNode(true);
    clone.querySelectorAll('[inert],[aria-hidden="true"]').forEach(child=>child.remove());
    return clone.textContent;
  };
  return {machine:text('[data-import-machines]'),query:node.querySelector('input').value,picked:text('[data-import-confirm]')};
}

/** The real discovery view is the gesture destination, not a second mount.
 * Chromium uses native CDP touch input. WebKit's public automation has no
 * touch drag API, so its gesture phases use explicit handler-event input;
 * physical iPhone gesture/compositing acceptance remains separate. */
export async function checkSetupRetention(browser,{port,report,engine,safeTop=0}){
  const context=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true});
  const page=await context.newPage(),errors=[];page.setDefaultTimeout(12000);
  page.on('pageerror',error=>errors.push(String(error.stack??error)));
  const calls=()=>page.evaluate(()=>window.__retentionCalls);
  const evidence={inputMode:engine==='chromium'?'chromium-cdp-touch':'webkit-handler-event'};
  const cdp=engine==='chromium'?await context.newCDPSession(page):null;
  try{
    const environment={platform:'ios',theme:'dark',material:'solid',opacity:100,background:'dark',keyboard:0,safeTop,safeBottom:34};
    await page.goto(`http://127.0.0.1:${port}/app/?scene=list&data=fixture&machines=3&environment=${encodeURIComponent(JSON.stringify(environment))}`);
    // Lab installs its own in-page transport asynchronously. Attach after
    // the real sidebar mounts and count actual calls at that boundary.
    await page.locator('[data-pane-new]:visible').first().waitFor();
    await page.evaluate(()=>{
      const fetchOriginal=window.fetch.bind(window);
      window.__retentionCalls=0;
      window.fetch=async(input,init)=>{
        const request=new Request(input,init),url=new URL(request.url);
        if(url.pathname.endsWith('/agent_fleet'))window.__retentionCalls++;
        if(!url.pathname.endsWith('/session_import'))return fetchOriginal(input,init);
        const action=(await request.clone().json()).action;
        if(action.kind!=='preview')window.__retentionCalls++;
        const response=await fetchOriginal(input,init);if(!['read','refresh'].includes(action.kind)||!response.ok)return response;
        const reply=await response.clone().json(),base=reply.kind==='catalog'&&reply.value.rows.find(row=>row.native_id==='original-b');
        if(!base)return response;
        reply.value.rows.push(...Array.from({length:90},(_,index)=>({...base,native_id:'retention-padding-'+index,title:'项目讨论 '+index,existing_id:null})));
        return new Response(JSON.stringify(reply),{headers:{'Content-Type':'application/json'}});
      };
    });
    // A focused app also scans all machines once on startup. Let that
    // independent scan run before measuring the lifetime of the sidebar.
    await page.waitForFunction(()=>!document.hasFocus()||window.__retentionCalls>0);
    const startupCalls=await calls();
    await page.locator('[data-pane-new]:visible').first().click();await page.locator('[data-new-item="import"]').click();
    const header=page.locator('[data-import-header]:visible'),list=page.locator('[data-import-sidebar]');
    await list.locator('[data-import-row]').first().waitFor();
    const remote=await page.evaluate(async()=>{
      const devices=await(await fetch('/api/devices',{method:'POST',body:'{}'})).json();
      return devices.find(device=>device.hosts&&!device.me&&!device.sponsor)?.id;
    });
    assert(remote,'The fixture must have a second machine');
    await header.locator('[data-import-machines]').click();await page.locator(`[data-import-machine="${remote}"]`).click();
    await list.locator('[data-import-row]').first().waitFor();
    await header.locator('[data-import-search-toggle]').click();await header.getByRole('searchbox').fill('项目讨论');
    const original=list.locator('[data-import-row]').filter({has:page.locator('[data-import-select*="original-b"]')});
    await original.locator('[data-import-select]').click();
    await page.waitForFunction(()=>!document.querySelector('[data-import-refresh]').disabled);
    await original.locator('[data-side-open]').focus();
    await page.waitForFunction(()=>{const port=document.querySelector('[data-import-sidebar] [data-pane-body]');return port&&port.scrollHeight-port.clientHeight>256;});
    await list.locator('[data-pane-body]').evaluate(node=>{node.scrollTop=64;});
    await page.waitForFunction(()=>document.querySelector('[data-import-sidebar] [data-pane-body]')?.scrollTop===64);
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    await page.evaluate(()=>{window.__retainedImport=document.querySelector('[data-import-sidebar]');});
    const position=()=>page.evaluate(()=>{
      const list=window.__retainedImport,port=list.querySelector('[data-pane-body]'),head=document.querySelector('[data-import-header]').getBoundingClientRect();
      return {top:port.scrollTop,height:port.clientHeight,range:port.scrollHeight-port.clientHeight,headTop:head.top,headHeight:head.height};
    });
    evidence.position=await position();assert(evidence.position.top>0,'The retained fixture must have a real nonzero reading position');
    const beforeCalls=await calls();assert(beforeCalls>startupCalls,'The retained discovery counter must be live');
    evidence.calls=beforeCalls;
    evidence.before=await header.evaluate(selectionState);
    await page.keyboard.press('Enter');await page.locator('[data-import-preview]:visible').waitFor();
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    assert.equal(await page.locator('[data-import-sidebar]').count(),1,'Import preview must retain exactly one discovery owner, including its gesture destination');
    assert.equal(await calls(),beforeCalls,'Opening a preview must not mount another discovery request loop');
    assert.deepEqual(await position(),evidence.position,'Preview parking retains header, safe-area and viewport geometry');
    let origin;
    const frame=()=>page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    const gesture=async phase=>{
      if(phase==='start'){
        const box=await page.locator('[data-swipe-host]').boundingBox();
        origin={left:box.x,width:box.width,y:box.y+Math.min(220,box.height/2),start:box.x+4};
      }
      const send=async(type,x)=>{
        if(cdp){await cdp.send('Input.dispatchTouchEvent',{type:{touchstart:'touchStart',touchmove:'touchMove',touchend:'touchEnd'}[type],touchPoints:type==='touchend'?[]:[{id:17,x,y:origin.y}]});return;}
        await page.evaluate(({type,x,y})=>{
          const host=document.querySelector('[data-swipe-host]'),point={identifier:17,target:host,clientX:x,clientY:y,pageX:x,pageY:y,screenX:x,screenY:y};
          const event=new Event(type,{bubbles:true,cancelable:true});
          Object.defineProperties(event,{touches:{value:type==='touchend'?[]:[point]},changedTouches:{value:[point]}});
          host.dispatchEvent(event);
        },{type,x,y:origin.y});
      };
      if(phase==='start'){await send('touchstart',origin.start);await frame();await send('touchmove',origin.start+origin.width*.5);await frame();return;}
      if(phase==='cancel'){await send('touchmove',origin.start);await frame();await send('touchend',origin.start);return;}
      await send('touchmove',origin.left+origin.width*.8);await frame();await send('touchend',origin.left+origin.width*.8);
    };
    await gesture('start');await page.locator('html[data-swiping]').waitFor();
    evidence.half=await page.evaluate(()=>{
      const list=document.querySelector('[data-import-sidebar]');
      return {same:list===window.__retainedImport,visible:getComputedStyle(list).visibility};
    });
    Object.assign(evidence.half,await header.evaluate(selectionState));
    assert.deepEqual(await position(),evidence.position,'The half gesture keeps the same vertical geometry and reading position');
    assert(evidence.half.same&&evidence.half.visible==='visible','The real retained view must be exposed throughout the back gesture');
    assert.deepEqual({machine:evidence.half.machine,query:evidence.half.query,picked:evidence.half.picked},evidence.before,'The revealed view keeps the selected machine, filter and picks');
    await page.screenshot({path:path.join(report,`setup-retention-${engine}-${safeTop}-half.png`)});
    await gesture('cancel');await page.waitForFunction(()=>!document.documentElement.hasAttribute('data-swiping'));
    assert(await page.locator('[data-import-preview]:visible').count(),'Cancelling the gesture leaves the preview open');
    await gesture('start');await gesture('commit');
    await page.locator('[data-import-header]:visible').waitFor();
    assert(await page.evaluate(()=>document.querySelector('[data-import-sidebar]')===window.__retainedImport),'The committed gesture restores the same mounted owner');
    assert.deepEqual(await header.evaluate(selectionState),evidence.before);
    assert.equal(await calls(),beforeCalls,'Returning never starts another discovery mount');
    assert.deepEqual(await position(),evidence.position,'The completed gesture keeps the same reading position and safe-area geometry');
  }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`setup-retention-${engine}-${safeTop}-failure.png`)}).catch(()=>{});}
  finally{await cdp?.detach();await context.close();}
  return {name:`setup-retention-${engine}-${safeTop}`,evidence,errors,passed:errors.length===0};
}
