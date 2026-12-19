import assert from 'node:assert/strict';
import path from 'node:path';

/** Rapid preference changes must not append samples or move an idle reader. */
export async function checkTerminalPreview(browser,{port,report,width=390,engine='chromium'}) {
  const mobile=width<500,name=`terminal-preview-${engine}-${width}`;
  const context=await browser.newContext({viewport:{width,height:844},isMobile:mobile,hasTouch:mobile});
  const page=await context.newPage(),errors=[],evidence={};page.setDefaultTimeout(12000);
  page.on('pageerror',error=>errors.push(String(error.stack??error)));
  const environment={platform:mobile?'ios':'desktop',theme:'dark',material:'frost',opacity:60,background:'dark',keyboard:0,safeTop:0,safeBottom:0};
  const inspect=()=>page.locator('[data-term-theme-preview]').evaluate(box=>{
    const term=box.__xterm,text=Array.from({length:term.buffer.active.length},(_,i)=>term.buffer.active.getLine(i)?.translateToString(true)??'').join('');
    return {copies:text.split("printf 'preview'").length-1,rows:term.rows,height:box.clientHeight,size:term.options.fontSize,text,focused:box.contains(document.activeElement)};
  });
  const settled=()=>page.waitForFunction(()=>{const box=document.querySelector('[data-term-theme-preview]'),term=box?.__xterm;return term&&term.rows!==64&&Number(box.dataset.previewRows)===term.rows;});
  try {
    await page.goto(`http://127.0.0.1:${port}/?scene=devices&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
    await page.locator('[data-nav-more]:not([inert] *):visible,[data-rail-more]:not([inert] *):visible').first().click();
    await page.locator('[data-nav-more-page]:visible').click();
    await page.locator('[data-more-open=session]:not([inert] *):visible').click();
    await settled();evidence.initial=await inspect();assert.equal(evidence.initial.copies,1);
    await page.locator('[data-setting-row-name=term-size-system]').getByRole('switch').click();
    const slider=page.locator('[data-setting-row-name=term-size]').getByRole('slider');
    await slider.focus();for(let i=0;i<5;i++)await page.keyboard.press('ArrowRight');
    await page.waitForFunction(()=>document.querySelector('[data-term-theme-preview]')?.__xterm?.options.fontSize===19);
    await settled();evidence.rapidSize=await inspect();
    assert.equal(evidence.rapidSize.copies,1,'Rapid size changes leave exactly one sample, not queued duplicate writes');
    assert(evidence.rapidSize.rows<=12,'A short preview cannot expand to dozens of terminal rows');
    assert(!evidence.rapidSize.focused,'The preview never takes the settings field focus');
    for(const next of [width-40,width+40,width])await page.setViewportSize({width:next,height:844});
    await settled();evidence.resized=await inspect();assert.equal(evidence.resized.copies,1);
    const view=page.locator('[data-settings-scroll]');await view.hover();await page.mouse.wheel(0,160);
    await page.waitForFunction(()=>document.querySelector('[data-settings-scroll]').scrollTop>100);
    evidence.reading=await page.evaluate(async()=>{
      const box=document.querySelector('[data-term-theme-preview]'),view=document.querySelector('[data-settings-scroll]'),term=box.__xterm,values=[];
      let renders=0;const rendered=term.onRender(()=>renders++);
      for(let i=0;i<45;i++){await new Promise(requestAnimationFrame);values.push([view.scrollTop,view.scrollHeight,box.clientHeight,term.rows]);}
      rendered.dispose();return {states:[...new Set(values.slice(3).map(v=>v.join('/')))],renders};
    });
    assert.equal(evidence.reading.states.length,1,'An idle reader keeps the same position, document height and preview geometry');
    assert(evidence.reading.renders<4,'An idle preview does not keep repainting');
    await page.screenshot({path:path.join(report,name+'.png')});
  }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
  finally{await context.close();}
  return {name,evidence,errors,passed:errors.length===0};
}
