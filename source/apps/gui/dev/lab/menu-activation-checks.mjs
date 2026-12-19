import assert from 'node:assert/strict';
import path from 'node:path';

/** Actual copy actions must not select a session/workspace or forward the
 * menu release's native compatibility click to document-level handlers. */
export async function checkMenuActivation(browser,{port,report,engine}){
  const results=[],errors=[];
  for(const scene of ['list','workspaces'])for(const input of ['touch','mouse','keyboard']){
    const mobile=input==='touch',width=mobile?390:1280,name=`menu-activation-${engine}-${scene}-${input}`;
    const context=await browser.newContext({viewport:{width,height:844},isMobile:mobile,hasTouch:mobile});
    await context.addInitScript(()=>{
      window.__menuCopies=[];window.__menuTails=[];
      Object.defineProperty(navigator,'clipboard',{configurable:true,value:{writeText:async text=>{window.__menuCopies.push(text);}}});
      document.addEventListener('click',event=>{if(event.isTrusted&&event.detail>0&&window.__menuCopies.length)window.__menuTails.push({target:event.target.tagName,detail:event.detail});},true);
    });
    const page=await context.newPage();page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
    try{
      await page.goto(`http://127.0.0.1:${port}/app/?scene=${scene}&data=fixture&machines=3`);
      const row=page.locator('[data-row-menu-trigger]:not([inert], [inert] *):visible').first();await row.waitFor();
      const before=await page.evaluate(()=>localStorage.getItem('khor.sessions.tabs'));
      const expected=scene==='list'?await row.evaluate(node=>node.closest('[data-side-row]').getAttribute('data-side-row')):null;
      const menu=page.locator('[data-row-menu][data-phase=open]:visible');
      if(mobile&&engine==='chromium'){
        const touch=await context.newCDPSession(page);
        const box=await row.boundingBox();assert(box);
        try{
          await touch.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x:box.x+box.width/2,y:box.y+box.height/2}]});
          await menu.waitFor();
        }finally{
          await touch.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
          await touch.detach();
        }
      }else await row.click({button:'right'});
      await menu.waitFor();
      await page.waitForFunction(()=>[...document.querySelectorAll('[data-row-menu][data-phase=open]')].some(node=>getComputedStyle(node.querySelector('.lg-menu-surface')).opacity==='1'&&getComputedStyle(node.querySelector('.lg-menu-content')).clipPath==='none'));
      const item=menu.locator(`[data-menu-item=${scene==='list'?'copy-id':'copy-path'}]`);
      if(input==='touch')await item.tap();else if(input==='mouse')await item.click();else await item.press('Enter');
      await page.waitForFunction(()=>window.__menuCopies.length===1);await menu.waitFor({state:'hidden'});
      await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
      const after=await page.evaluate(()=>({copies:window.__menuCopies,tails:window.__menuTails,tabs:localStorage.getItem('khor.sessions.tabs')}));
      if(expected)assert.equal(after.copies[0],expected);
      assert.deepEqual(after.tails,[],'Copy selection cannot leak a compatibility click to the page');
      assert.equal(after.tabs,before,'Copy does not select or open a session');
      if(mobile)assert(await page.locator(scene==='list'?'[data-list] [data-pane-body]:visible':'[data-ws-row]:visible').count(),'Copy leaves the original list onscreen');
      assert.equal(await page.locator('[data-ws-tree]:visible').count(),0,'Copying a directory does not open its workspace');
      // A fresh gesture immediately afterwards must retain ordinary opening.
      if(mobile)await row.tap();else await row.click();
      await page.locator(scene==='list'?'[data-chat-input]:visible':'[data-ws-tree]:visible').waitFor();
      results.push({scene,input,passed:true,copies:after.copies,tails:after.tails});
      await page.screenshot({path:path.join(report,name+'.png')});
    }catch(error){errors.push(String(error.stack??error));results.push({scene,input,passed:false});await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
    finally{await context.close();}
  }
  return{name:`menu-activation-${engine}`,evidence:results,errors,passed:errors.length===0};
}
