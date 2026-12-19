import assert from 'node:assert/strict';
import path from 'node:path';

/** Actual app readers retain a single bounded native port after migration. */
export async function checkUnifiedReaders(browser,{port,report,width=430,engine='chromium'}){
  const mobile=width<500,name=`unified-readers-${engine}-${width}`;
  const context=await browser.newContext({viewport:{width,height:844},isMobile:mobile,hasTouch:mobile});
  const page=await context.newPage(),errors=[],evidence=[];page.setDefaultTimeout(12000);
  page.on('pageerror',error=>errors.push(String(error.stack??error)));
  const environment={platform:mobile?'ios':'desktop',theme:'dark',material:'frost',opacity:60,background:'dark',keyboard:0,safeTop:0,safeBottom:0};
  const go=scene=>page.goto(`http://127.0.0.1:${port}/?scene=${scene}&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
  const check=async(label,reader)=>{
    await reader.waitFor();
    const geometry=await reader.evaluate(view=>{
      const r=view.getBoundingClientRect();let nested=0;
      for(let node=view.parentElement;node;node=node.parentElement)if(/^(auto|scroll)$/.test(getComputedStyle(node).overflowY)&&node.scrollHeight>node.clientHeight+1)nested++;
      return{sdk:view.matches('.lg-scroll-view[data-glisse-scroll-edges]'),height:r.height,width:r.width,top:r.top,bottom:r.bottom,window:innerHeight,nested,padding:parseFloat(getComputedStyle(view).paddingTop),scroll:view.scrollHeight-view.clientHeight};
    });
    assert(geometry.sdk&&geometry.height>100&&geometry.width>100,`${label}: a bounded SDK reading viewport ${JSON.stringify(geometry)}`);
    assert(geometry.bottom<=geometry.window+1&&geometry.nested===0,`${label}: one viewport inside the window ${JSON.stringify(geometry)}`);
    evidence.push({label,...geometry});
    if(geometry.scroll>30){await reader.hover();await page.mouse.wheel(0,100);await page.waitForFunction(mark=>{const view=document.querySelector(mark);return view?.scrollTop>20;},await reader.evaluate(node=>{node.dataset.unifiedScrollTest='';return'[data-unified-scroll-test]';}));await reader.evaluate(node=>delete node.dataset.unifiedScrollTest);}
  };
  try{
    await go('devices');await page.locator('[data-side-open]:visible').first().click();await page.locator('[data-vitals]:visible').waitFor();
    await check('machine metrics',page.locator('.lg-scroll-view:has([data-vitals])').last());
    await go('quota');await page.locator('[data-quota-row]:visible').first().click();await check('quota detail',page.locator('[data-quota-reading]:visible'));
    await go('devices');await page.locator('[data-nav-more]:not([inert] *):visible,[data-rail-more]:not([inert] *):visible').first().click();await page.locator('[data-nav-more-page]:visible').click();await page.locator('[data-more-open=store]:not([inert] *):visible').click();
    await check('storage',page.locator('.lg-scroll-view:has([data-store-place])').last());
    await go('workspace');await page.locator('[data-file-face-toggle=source]:visible').click();await page.locator('[data-file-preview=md]:visible').waitFor();await check('Markdown preview',page.locator('[data-file-preview=md]:visible'));
    await page.setViewportSize({width,height:640});await check('short Markdown preview',page.locator('[data-file-preview=md]:visible'));
    await go('list');if(mobile){await page.getByRole('button',{name:'新建',exact:true}).click();await page.getByRole('menuitem',{name:'新会话',exact:true}).click();}else await page.locator('[data-tab-new]:visible').first().click();await check('new session',page.locator('[data-new-session-page]:visible'));
    await go('gui');await page.locator('[data-chat-input]:visible').waitFor();
    await page.evaluate(async()=>{
      await fetch('/api/recent_visit',{method:'POST',body:JSON.stringify({kind:'page',place:location.origin+'/lab/example'})});
      const rows=await(await fetch('/api/sessions',{method:'POST',body:JSON.stringify({by:''})})).json(),row=rows.find(row=>row.id==='gui/ai-elements-review');
      window.dispatchEvent(new CustomEvent('khor:open-path',{detail:{session:row.id,machine:row.home,path:row.place,dir:true,line:null}}));
    });
    await page.locator('[data-side-workspace]:visible').waitFor();
    if(mobile)await page.locator('[data-content-scope]:not([inert] *):visible').click();
    await page.locator('[data-content-source=browser]:not([inert] *):visible').click();
    await check('browser places in session',page.locator('[data-new-tab]:visible'));
    await page.screenshot({path:path.join(report,name+'.png')});
  }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
  finally{await context.close();}
  return{name,evidence,errors,passed:errors.length===0};
}
