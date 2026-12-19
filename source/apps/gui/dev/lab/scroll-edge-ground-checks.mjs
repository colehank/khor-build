import assert from 'node:assert/strict';
import path from 'node:path';

// Read rendered pixels, not just the gradient's CSS spelling. Decoding the
// browser's own screenshot needs no image dependency or production renderer.
async function pixels(page,clip){
  const png=await page.screenshot({clip});
  return page.evaluate(async data=>{
    const image=new Image();image.src='data:image/png;base64,'+data;await image.decode();
    const canvas=document.createElement('canvas');canvas.width=image.width;canvas.height=image.height;
    const context=canvas.getContext('2d');context.drawImage(image,0,0);
    const values=context.getImageData(0,0,image.width,image.height).data,mean=[0,0,0];
    for(let i=0;i<values.length;i+=4)for(let channel=0;channel<3;channel++)mean[channel]+=values[i+channel]/(values.length/4);
    return mean;
  },png.toString('base64'));
}

/** Real avatars cross the actual measured header, without painting test
 * content over the App or hiding its controls. Both SDK browser paths run. */
export async function checkScrollEdgeGround(browser,{port,report,engine}){
  const evidence=[],errors=[];
  for(const width of [390,1280])for(const theme of ['dark','light'])for(const scene of ['list','workspaces']){
    const name=`scroll-ground-${engine}-${width}-${theme}-${scene}`,mobile=width<500;
    const context=await browser.newContext({viewport:{width,height:scene==='list'?320:844},deviceScaleFactor:mobile?3:1,isMobile:mobile,hasTouch:mobile,colorScheme:theme});
    const page=await context.newPage();page.setDefaultTimeout(12000);
    page.on('pageerror',error=>errors.push(String(error.stack??error)));
    try{
      await page.goto(`http://127.0.0.1:${port}/app/?scene=${scene}&machines=60&theme=${theme}&data=fixture`);
      const view=page.locator('[data-pane-body]:visible').first();await view.waitFor();
      const face=view.locator('[data-side-row] [data-face]').first();await face.waitFor();
      await page.waitForFunction(()=>document.querySelector('[data-band-sdk]'));
      await page.evaluate(()=>document.fonts.ready);
      await view.evaluate(node=>{node.scrollTop=0;});
      const held=await view.elementHandle();
      const before=await view.evaluate(node=>{
        const area=node.parentElement,face=node.querySelector('[data-side-row] [data-face]').getBoundingClientRect(),box=area.getBoundingClientRect();
        return {height:node.clientHeight,range:node.scrollHeight-node.clientHeight,bar:parseFloat(getComputedStyle(area.querySelector(':scope > .lg-scroll-edge[data-bar]')).height),target:face.top-box.top+face.height/2-3,
          clip:{x:Math.round(face.x+face.width/2-4),y:Math.ceil(box.top)+1,width:8,height:2}};
      });
      assert(before.bar>0&&before.range>before.target,`The real list scrolls beneath a measured bar: ${JSON.stringify({engine,width,theme,scene,before})}`);
      const ground=await pixels(page,before.clip);
      await view.evaluate((node,top)=>{node.scrollTop=top;},before.target);
      await page.waitForFunction(()=>document.querySelector('[data-pane-body]')?.parentElement.hasAttribute('data-under'));
      await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
      const top=await pixels(page,before.clip);
      const after=await view.evaluate(node=>({height:node.clientHeight,range:node.scrollHeight-node.clientHeight,top:node.scrollTop,soften:node.parentElement.dataset.soften}));
      const difference=Math.max(...top.map((value,i)=>Math.abs(value-ground[i])));
      evidence.push({engine,width,theme,scene,before,after,ground,top,difference});
      await page.screenshot({path:path.join(report,name+'.png')});
      assert(difference<=2,`Top scroll edge fades fully into its own background: ${JSON.stringify(evidence.at(-1))}`);
      assert.equal(after.height,before.height);assert.equal(after.range,before.range);
      assert(Math.abs(after.top-before.target)<=1,'Visual fading does not change the native scroll offset');
      assert.equal(after.soften,engine==='webkit'?'backdrop':'filter','Retain the SDK browser-specific blur');
      assert(await held.evaluate(node=>node===document.querySelector('[data-pane-body]')),'The native reading viewport stays mounted');
      assert(await page.evaluate(()=>[...document.querySelectorAll('[data-app-sidebar] .lg-glass')].every(node=>node.closest('[data-glisse-refraction]')?.getAttribute('data-glisse-refraction')==='off')),'Sidebar glass respects the global native-frosting policy');
      assert(await page.evaluate(()=>document.querySelectorAll('.lg-drawn canvas,.lg-optic canvas').length===0&&[...document.querySelectorAll('.lg-glass')].filter(node=>node.getClientRects().length&&!node.closest('[inert]')).every(node=>!node.hasAttribute('data-drawn')&&!node.hasAttribute('data-optic')&&!/url\(/.test(getComputedStyle(node).backdropFilter))),'Native frosting does not restart displaced or repainted glass');
    }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
    finally{await context.close();}
  }
  return{name:`scroll-edge-ground-${engine}`,evidence,errors,passed:errors.length===0};
}
