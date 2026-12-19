import assert from 'node:assert/strict';
import path from 'node:path';
import {checkGlassReadability} from './glass-readability-checks.mjs';
import {waitForPreparedHistoryTail} from './history-readiness.mjs';

function readingPoint(element,saved){
  const rect=element.getBoundingClientRect();
  const paragraph=[...element.querySelectorAll('[data-chat-column] p')].find(el=>saved
    ?el.textContent===saved.text
    :el.getBoundingClientRect().top>rect.top+100&&el.getBoundingClientRect().bottom<rect.bottom-100);
  if(!paragraph)throw new Error('The reading paragraph disappeared');
  return{text:paragraph.textContent,top:paragraph.getBoundingClientRect().top-rect.top};
}

export async function checkComparison(browser,{port,report,engine,theme='dark'}){
  const context=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true,colorScheme:theme}),page=await context.newPage();
  try{
    await page.goto(`http://127.0.0.1:${port}/app/?scene=gui&history=long&theme=${theme}&glass-compare=1`);
    const field=page.locator('[data-chat-input]:visible'),scroll=page.locator('[data-chat-scroll]:visible');
    await field.fill('切换材质时保留的草稿');const editor=await field.elementHandle();
    await page.locator('[data-chat-column] [data-history-key]').first().waitFor();
    await waitForPreparedHistoryTail(page);
    await scroll.evaluate(el=>{el.dispatchEvent(new WheelEvent('wheel',{deltaY:-1000,bubbles:true}));el.scrollTop=Math.max(0,el.scrollHeight-2*el.clientHeight)});
    await page.locator('[data-scroll-to-bottom]:not([aria-hidden=true]):not([inert]):visible').waitFor();
    const returnBox=await page.locator('[data-scroll-to-bottom]:not([aria-hidden=true]):not([inert]):visible').boundingBox(),composerBox=await page.locator('[data-chat-box]').boundingBox();
    assert(returnBox.y+returnBox.height<composerBox.y,'The return button floats above the composer without covering the editor');
    await page.waitForTimeout(300);const before=await scroll.evaluate(readingPoint);
    const materials={};
    for(const value of ['clear','light','medium','balanced','mist','frost','regular','clear']){
      await page.locator('[data-lab-glass-choice]').click();
      await page.locator(`[data-popup-option="${value}"]`).click();
      await page.waitForFunction(value=>[...document.querySelectorAll('[data-session-glass-material]')].filter(el=>!el.closest('[inert]')).every(el=>el.dataset.labGlassMaterial===value&&el.dataset.variant===(value==='clear'?'clear':'regular')),value);
      await page.waitForTimeout(300);
      assert(await editor.evaluate(el=>el.isConnected&&el===document.querySelector('[data-chat-input]')),'Changing material preserves the mounted editor');
      assert.equal(await field.evaluate(node=>'value' in node?node.value:node.innerText),'切换材质时保留的草稿');
      const after=await scroll.evaluate(readingPoint,before);
      assert(Math.abs(after.top-before.top)<2,'Changing material preserves the reading position');
      const previous=materials[value];
      materials[value]=await page.locator('[data-chat-box] > div[data-session-glass-material]').evaluate(el=>{
        const style=getComputedStyle(el),canvas=document.createElement('canvas'),ctx=canvas.getContext('2d');canvas.width=canvas.height=1;ctx.fillStyle=style.backgroundColor;ctx.fillRect(0,0,1,1);
        return{blur:parseFloat(style.getPropertyValue('--lg-blur')),alpha:ctx.getImageData(0,0,1,1).data[3]/255,rim:el.hasAttribute('data-rim')};
      });
      if(previous)assert.deepEqual(materials[value],previous,'Returning to clear restores its original material without leftover overrides');
      const controls=await page.locator('[data-session-glass-material]:visible').evaluateAll(elements=>elements.filter(el=>!el.closest('[inert]')).map(el=>{
        const style=getComputedStyle(el),canvas=document.createElement('canvas'),ctx=canvas.getContext('2d');canvas.width=canvas.height=1;ctx.fillStyle=style.backgroundColor;ctx.fillRect(0,0,1,1);
        return{blur:parseFloat(style.getPropertyValue('--lg-blur')),alpha:ctx.getImageData(0,0,1,1).data[3]/255};
      }));
      assert.equal(controls.length,4,'Back, New, composer and return-to-bottom all use the selected material');
      assert(controls.every(control=>control.blur===materials[value].blur&&Math.abs(control.alpha-materials[value].alpha)<.01),'All four controls share actual blur and tint: '+JSON.stringify({value,controls,material:materials[value]}));
      await page.screenshot({path:path.join(report,`glass-comparison-${engine}-${theme}-${value}.png`)});
    }
    assert(materials.clear.blur<materials.light.blur&&materials.light.blur<materials.medium.blur&&materials.medium.blur<materials.balanced.blur&&materials.balanced.blur<materials.regular.blur,'The middle candidates soften the backdrop progressively');
    assert(materials.clear.alpha<materials.light.alpha&&materials.light.alpha<materials.medium.alpha&&materials.medium.alpha<materials.balanced.alpha&&materials.balanced.alpha<materials.regular.alpha,'Intermediate candidates sit between clear and regular tint');
    assert(materials.mist.blur>materials.balanced.blur&&materials.mist.alpha<materials.balanced.alpha,'Mist softens more with a lighter tint');
    assert(Object.values(materials).every(material=>material.rim),'Every candidate retains its actual rim');
    await page.locator('[data-lab-glass-choice]').click();
    await page.locator('[data-popup-option="medium"]').click();
    const edges={};
    for(const edge of ['enhanced','original','enhanced']){
      const choice=page.locator('[data-lab-glass-edge-choice]');
      if(await choice.evaluate(el=>el.tagName==='SELECT'))await choice.selectOption(edge);
      else{await choice.click();await page.locator(`[data-popup-option="${edge}"]`).click();}
      await page.waitForFunction(edge=>document.documentElement.dataset.labGlassEdge===edge&&[...document.querySelectorAll('[data-session-glass-material]')].filter(el=>!el.closest('[inert]')).every(el=>el.dataset.labGlassEdge===edge&&!el.hasAttribute('data-glisse-refraction')),edge);
      await page.waitForTimeout(300);
      const paints=await page.locator('[data-session-glass-material]:visible').evaluateAll(elements=>elements.filter(el=>!el.closest('[inert]')).map(el=>{
        const style=getComputedStyle(el),rim=getComputedStyle(el,'::before').backgroundImage+'|'+getComputedStyle(el,'::after').backgroundImage+'|'+style.boxShadow;
        let hash=2166136261;for(const char of rim)hash=Math.imul(hash^char.charCodeAt(0),16777619)>>>0;
        return{shine:parseFloat(style.getPropertyValue('--lg-rim-shine')),fill:style.backgroundColor,blur:style.getPropertyValue('--lg-blur'),rim:hash};
      }));
      assert.equal(paints.length,4,'Edge comparison covers all four real controls');
      assert(paints.every(paint=>paint.shine===(edge==='original'?0:theme==='dark'?.18:.36)),'The edge choice applies the intended public rim intensity');
      if(edges[edge])assert.deepEqual(paints,edges[edge],'Returning to the enhanced edge restores the same painted material');
      edges[edge]=paints;
      assert(await editor.evaluate(el=>el===document.querySelector('[data-chat-input]')),'Edge changes preserve the mounted editor');
      assert.equal(await field.evaluate(node=>'value' in node?node.value:node.innerText),'切换材质时保留的草稿');
      assert(Math.abs((await scroll.evaluate(readingPoint,before)).top-before.top)<2,'Edge changes preserve the reading position');
      await page.screenshot({path:path.join(report,`glass-edge-${engine}-${theme}-${edge}.png`)});
    }
    for(let i=0;i<4;i++){
      assert.equal(edges.original[i].fill,edges.enhanced[i].fill,'Edge changes preserve centre tint');
      assert.equal(edges.original[i].blur,edges.enhanced[i].blur,'Edge changes preserve centre frost');
      assert.notEqual(edges.original[i].rim,edges.enhanced[i].rim,'The actual painted edge changes, not just its CSS setting');
    }
    await page.locator('[data-scroll-to-bottom]:not([aria-hidden=true]):not([inert]):visible').click();
    await page.waitForFunction(()=>{const view=document.querySelector('[data-chat-scroll]');return view&&view.scrollHeight-view.clientHeight-view.scrollTop<4});
    assert.equal(await field.evaluate(node=>'value' in node?node.value:node.innerText),'切换材质时保留的草稿','Returning to the latest message preserves the draft');
    return{materials,edges};
  }finally{await context.close()}
}

// Regular remains the high-coverage readability reference. The chosen medium
// material is checked for matching controls, geometry and interactions; do
// not report regular's contrast result as a guarantee for medium glass.
async function checkRegularReadability(browser,{port,report,name,theme}){
  const context=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true,colorScheme:theme}),page=await context.newPage();
  try{
    await page.goto(`http://127.0.0.1:${port}/app/?scene=gui&history=long&theme=${theme}&glass-compare=1`);
    await page.locator('[data-chat-input]:visible').fill('标准材质可读性对照');
    await page.locator('[data-chat-column] [data-history-key]').first().waitFor();
    await waitForPreparedHistoryTail(page);
    await page.locator('[data-lab-glass-choice]').click();await page.locator('[data-popup-option="regular"]').click();
    await page.waitForFunction(()=>[...document.querySelectorAll('[data-session-glass-material]')].filter(el=>!el.closest('[inert]')).every(el=>el.dataset.labGlassMaterial==='regular'&&!el.hasAttribute('data-glisse-refraction')));
    return{material:'regular',...await checkGlassReadability(page,{report,name:name+'-regular'})};
  }finally{await context.close()}
}

/** Production controls and transport-backed App. No stand-in glass or
 * replacement scroller. Headless engines do not establish phone frame rate. */
export async function checkLiquidGlass(browser,{port,report,engine,widths=[1280,390],themes=['light','dark']}){
  const errors=[],measurements=[];
  for(const width of widths)for(const theme of themes){
    const name=`glisse-${engine}-${width}-${theme}`;
    const context=await browser.newContext({viewport:{width,height:844},colorScheme:theme,isMobile:width<500,hasTouch:width<500});
    const page=await context.newPage();page.setDefaultTimeout(20000);
    const onError=error=>errors.push(`${name}: ${error}`);page.on('pageerror',onError);
    try{
      await page.goto(`http://127.0.0.1:${port}/app/?scene=gui&history=long&theme=${theme}`);
      const field=page.locator('[data-chat-input]:visible'),box=page.locator('[data-chat-box]'),scroll=page.locator('[data-chat-scroll]:visible');
      await field.waitFor();
      assert.equal(await page.locator('html').getAttribute('data-glisse-refraction'),'off','App uses unified native C');
      assert.equal(await page.locator('.lg-drawn canvas,.lg-optic canvas').count(),0,'No refraction canvas in the real conversation');
      await page.waitForFunction(()=>{const visible=[...document.querySelectorAll('[data-session-glass-material]')].filter(el=>!el.closest('[inert]')&&el.getBoundingClientRect().width>0&&getComputedStyle(el).visibility!=='hidden');return visible.length&&visible.every(el=>el.hasAttribute('data-rim'))});
      assert(await page.locator('[data-session-glass-material]:visible').evaluateAll(elements=>elements.filter(el=>!el.closest('[inert]')).every(el=>parseFloat(getComputedStyle(el).getPropertyValue('--lg-blur'))===6)),'The default conversation material is medium, including the Back button');
      assert.deepEqual(await page.locator('[data-session-header-title]:visible,[data-chat-input]:visible').evaluateAll(elements=>elements.map(el=>{
        for(let at=el.parentElement;at;at=at.parentElement){const style=getComputedStyle(at);if((style.backdropFilter||style.webkitBackdropFilter||'none')!=='none')return el.tagName;}
        return null;
      }).filter(Boolean)),[],'Foreground text and the editor stay outside the filtered material backing layer');
      assert.equal(await page.locator('[data-session-glass].glass').count(),0,'One material on each control');
      assert.equal(await page.locator('[data-khor-glass-layer],[data-liquid-glass-backdrop]').count(),0,'The previous screenshot/render chain is gone');
      const initial=await box.boundingBox();
      await field.fill('中文草稿\n'+'自动增高的输入内容。'.repeat(30));
      assert.equal(await field.evaluate(el=>document.activeElement===el),true,'The editor keeps its focus owner');
      await page.waitForFunction(height=>document.querySelector('[data-chat-box]')?.getBoundingClientRect().height>height,initial.height);
      assert((await box.boundingBox()).height>initial.height,'A long draft still grows the existing composer');
      await field.fill('保留这份草稿');
      await page.locator('[data-chat-column] [data-history-key]').first().waitFor();
      await waitForPreparedHistoryTail(page);
      await scroll.evaluate(el=>{el.dispatchEvent(new WheelEvent('wheel',{deltaY:-180,bubbles:true}));el.scrollTop=Math.max(0,el.scrollHeight-el.clientHeight-180)});
      await page.waitForTimeout(250);
      const before=await scroll.evaluate(el=>({top:el.scrollTop,height:el.clientHeight})),anchor=await scroll.evaluate(readingPoint);
      await scroll.evaluate(el=>{const row=el.querySelector('[data-index]');if(row)row.style.backgroundColor='var(--fill)'});
      await page.waitForTimeout(450);
      const after=await scroll.evaluate(el=>({top:el.scrollTop,height:el.clientHeight})),kept=await scroll.evaluate(readingPoint,anchor);
      assert.equal(after.height,before.height,'The material never resizes the reading viewport');
      assert(Math.abs(kept.top-anchor.top)<2,'Material refitting preserves the reading paragraph: '+JSON.stringify({anchor,kept,before,after}));
      assert.equal(await field.evaluate(node=>'value' in node?node.value:node.innerText),'保留这份草稿');
      const material=await page.locator('[data-session-glass-material]:visible').evaluateAll(elements=>elements.filter(el=>!el.closest('[inert]')).map(el=>{
        const style=getComputedStyle(el),rect=el.getBoundingClientRect();
        return{tag:el.tagName,width:rect.width,height:rect.height,filter:style.backdropFilter||style.webkitBackdropFilter,rim:el.hasAttribute('data-rim'),drawn:el.hasAttribute('data-drawn')};
      }));
      assert(material.every(x=>x.rim&&/blur\([\d.]+px\)/.test(x.filter)),'Real Glisse material and rounded rim are present');
      if(material.length>1)assert(Math.abs(material[0].height-material[1].height)<.5,'Back and title keep the same deck height');
      await page.screenshot({path:path.join(report,name+'.png')});
      const readability=width===390?await checkRegularReadability(browser,{port,report,name,theme}):undefined;
      if(engine==='chromium'){
        const session=await context.newCDPSession(page);
        await session.send('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-transparency',value:'reduce'}]});
        await field.focus();await page.waitForTimeout(250);
        assert(await page.locator('[data-session-glass-material]:visible').evaluateAll(elements=>elements.filter(el=>!el.closest('[inert]')).every(el=>{
          const style=getComputedStyle(el),canvas=document.createElement('canvas');canvas.width=canvas.height=1;const ctx=canvas.getContext('2d');ctx.fillStyle=style.backgroundColor;ctx.fillRect(0,0,1,1);
          return ctx.getImageData(0,0,1,1).data[3]===255&&(style.backdropFilter||style.webkitBackdropFilter)==='none';
        })),'The library protects all controls under reduced transparency, including typing');
        await session.send('Emulation.setEmulatedMedia',{features:[]});await session.detach();
      }
      measurements.push({width,theme,material,anchorDelta:kept.top-anchor.top,readability});
    }catch(error){errors.push(`${name}: ${error.stack??error}`);await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
    finally{page.off('pageerror',onError);await context.close();}
  }
  try{await checkComparison(browser,{port,report,engine})}catch(error){errors.push(`Material comparison ${engine}: ${error.stack??error}`)}
  // A separate context keeps snapshot request cancellation on navigation
  // out of this check of the real streaming composer.
  const context=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true}),page=await context.newPage();
  try{
    await page.goto(`http://127.0.0.1:${port}/app/?scene=stream&theme=dark`);
    const field=page.locator('[data-chat-input]:visible');await page.locator('[data-chat-stop]:not([aria-hidden=true])').waitFor();await field.fill('流式输出期间继续写草稿');
    await page.locator('[data-chat-send]:not([aria-hidden=true])').waitFor();const previous=await page.locator('[data-chat-scroll]').innerText();
    await page.waitForFunction(text=>document.querySelector('[data-chat-scroll]')?.innerText!==text,previous);
    assert.equal(await field.evaluate(node=>'value' in node?node.value:node.innerText),'流式输出期间继续写草稿');await field.fill('');await page.locator('[data-chat-stop]:not([aria-hidden=true])').click();
  }catch(error){errors.push(`Streaming ${engine}: ${error.stack??error}`)}finally{await context.close()}
  return{name:`Conversation Glisse ${engine}`,measurements,errors};
}
