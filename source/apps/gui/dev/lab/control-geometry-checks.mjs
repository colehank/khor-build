import assert from 'node:assert/strict';
import path from 'node:path';

/** Production segmented controller: both text/icon tracks, all option counts,
 * parent sizing, resize and font scale. Reading ref/events stay on one port. */
export async function checkControlGeometry(browser,{port,report,width=430,engine='chromium'}){
  const mobile=width<500,name=`control-geometry-${engine}-${width}`;
  const context=await browser.newContext({viewport:{width,height:900},isMobile:mobile,hasTouch:mobile});
  const page=await context.newPage(),errors=[],evidence=[];page.setDefaultTimeout(12000);
  page.on('pageerror',error=>errors.push(String(error.stack??error)));
  const environment={platform:mobile?'ios':'desktop',theme:'dark',material:'frost',opacity:60,background:'dark',keyboard:0,safeTop:0,safeBottom:0};
  try{
    await page.goto(`http://127.0.0.1:${port}/?scene=devices&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
    await page.locator('[data-nav-more]:not([inert] *):visible,[data-rail-more]:not([inert] *):visible').first().waitFor();
    await page.evaluate(async()=>{const host=document.createElement('div');host.style.cssText='position:fixed;inset:0;z-index:9999;background:var(--background);overflow:auto';document.body.append(host);const {mountControlGeometry}=await import('/dev/lab/control-geometry-fixture.tsx');window.__disposeGeometry=mountControlGeometry(host);});
    const groups=page.locator('[data-geometry-case]');await page.waitForFunction(()=>document.querySelectorAll('[data-geometry-case]').length===18);
    for(const scale of [1,1.3]){
      await page.evaluate(scale=>document.documentElement.style.setProperty('--ui-scale',scale),String(scale));
      for(let index=0;index<await groups.count();index++){
        const group=groups.nth(index),control=group.locator(':scope > [data-segmented]'),buttons=control.locator(':scope > .lg-tab-labels:not(.lg-tab-lensed) > button');
        await buttons.last().click();
        await page.waitForFunction(key=>{const node=document.querySelector(`[data-geometry-case="${key}"] [data-segmented]`),tab=node.querySelector(':scope > .lg-tab-labels:not(.lg-tab-lensed) > .lg-tab[data-selected]').getBoundingClientRect(),thumb=node.querySelector(':scope > .lg-segmented-thumb').getBoundingClientRect();return Math.abs(thumb.x+thumb.width/2-tab.x-tab.width/2)<.5&&Math.abs(thumb.width-tab.width+2*parseFloat(getComputedStyle(node).getPropertyValue('--lg-thumb-inset')))<.5;},await group.getAttribute('data-geometry-case'));
        const measured=await control.evaluate(node=>{const tabs=[...node.querySelectorAll(':scope > .lg-tab-labels:not(.lg-tab-lensed) > button')],tab=tabs.at(-1).getBoundingClientRect(),thumb=node.querySelector(':scope > .lg-segmented-thumb').getBoundingClientRect(),copy=node.querySelector(':scope > .lg-tab-lensed').lastElementChild.getBoundingClientRect();return{width:node.clientWidth,cells:tabs.map(n=>n.getBoundingClientRect().width),centerError:thumb.x+thumb.width/2-tab.x-tab.width/2,widthError:parseFloat(getComputedStyle(node.querySelector(':scope > .lg-segmented-thumb')).width)-tab.width+2*parseFloat(getComputedStyle(node).getPropertyValue('--lg-thumb-inset')),copyError:copy.x+copy.width/2-tab.x-tab.width/2};});
        assert(Math.abs(measured.widthError)<1&&Math.abs(measured.copyError)<1,JSON.stringify(measured));
        assert(Math.max(...measured.cells)-Math.min(...measured.cells)<1,'All slots have the same width');
        evidence.push({case:await group.getAttribute('data-geometry-case'),scale,...measured});
      }
    }
    const reader=page.locator('[data-geometry-reader]');await reader.scrollIntoViewIfNeeded();
    assert(await reader.evaluate(node=>node.matches('.lg-scroll-view')&&getComputedStyle(node).display==='flex'&&parseFloat(getComputedStyle(node).paddingLeft)>0));
    await reader.hover();await page.mouse.wheel(0,200);await page.waitForFunction(()=>document.querySelector('[data-geometry-reader]').scrollTop>100);
    assert.equal(await reader.evaluate(node=>node.parentElement.querySelectorAll(':scope > .lg-scroll-view').length),1);
    await page.screenshot({path:path.join(report,name+'.png')});
  }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
  finally{await context.close();}
  return{name,evidence,errors,passed:errors.length===0};
}
