import assert from 'node:assert/strict';
import path from 'node:path';

// The real production navigation and tab strip, not replacement glass.
// Backdrop changes affect only the Lab's synthetic wallpaper plane.
export async function checkGlassSelection(browser,{port,report,engine}){
 const name='glass-selection-'+engine,context=await browser.newContext({viewport:{width:1280,height:900}}),page=await context.newPage(),errors=[],measurements=[],moduleFailures=[];
 let current='startup';
 page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(`${current}: ${String(error)}`));
 page.on('requestfailed',request=>{if(/\.m?js(?:\?|$)/.test(request.url()))moduleFailures.push({case:current,url:request.url(),failure:request.failure()});});
 const cases=[
  {theme:'light',material:'frost',opacity:0},
  {theme:'light',material:'frost',opacity:20},
  {theme:'light',material:'clear',opacity:20},
  {theme:'light',material:'frost',opacity:65},
  {theme:'light',material:'frost',opacity:100},
  {theme:'light',material:'solid',opacity:20},
  {theme:'dark',material:'solid',opacity:100},
  {theme:'dark',material:'frost',opacity:20},
 ];
 try{
  for(const choice of cases){
   const label=`${choice.theme}-${choice.material}-${choice.opacity}`;current=label;
   try{
    const environment={platform:'desktop',...choice,keyboard:0,safeTop:0,safeBottom:0,background:'light'};
    const url=new URL('/app/',`http://127.0.0.1:${port}`);url.searchParams.set('scene','gui');url.searchParams.set('machines','3');url.searchParams.set('environment',JSON.stringify(environment));
    await page.goto(url.href);await page.locator('[data-composer-text]').waitFor();await page.locator(`html[data-theme=${choice.theme}]`).waitFor();
    // Let this document finish its actual lazy-module requests before
    // another full navigation retires it. Page errors remain failures.
    await page.waitForLoadState('networkidle');
    const selectors={navigation:'[data-landing-strip] .lg-tab-tint',tab:'[data-tab-bar]:visible .glass-sel:visible'};
    const row={...choice,surfaces:{}};
    for(const [kind,selector] of Object.entries(selectors)){
     const pill=page.locator(selector).first();await pill.waitFor();
     row.surfaces[kind]=await pill.evaluate(el=>{
      const cs=getComputedStyle(el),canvas=document.createElement('canvas');canvas.width=canvas.height=1;
      const ctx=canvas.getContext('2d');ctx.fillStyle=cs.backgroundColor;ctx.fillRect(0,0,1,1);
      const host=el.closest('.lg-tab-bar,.lg-glass,[data-navigation-glass],.glass');
      const glass=host?.querySelector('.lg-tab-bar-glass')??host,base=glass&&getComputedStyle(glass);
      return {fill:cs.backgroundColor,alpha:ctx.getImageData(0,0,1,1).data[3]/255,opacity:cs.opacity,
       baseFill:base?.backgroundColor,blur:base?.backdropFilter||base?.webkitBackdropFilter,
       rim:getComputedStyle(el,'::before').backgroundImage,shadow:cs.boxShadow};
     });
    }
    if(choice.theme==='light'&&choice.opacity===20&&choice.material!=='solid'){
     for(const background of ['light','dark']){
      await page.locator('[data-lab-environment-background]').evaluate((el,value)=>{el.dataset.background=value;},background);
      await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
      for(const [kind,selector] of Object.entries(selectors)){
       const box=await page.locator(selector).first().boundingBox();assert(box,'A selected pill must have visible bounds');
       const clip={x:Math.ceil(box.x+6),y:Math.ceil(box.y+6),width:Math.floor(box.width-12),height:Math.floor(box.height-12)};
       const png=await page.screenshot({clip,animations:'disabled'});
       row.surfaces[kind][background]=await page.evaluate(async data=>{
        const image=new Image();image.src='data:image/png;base64,'+data;await image.decode();
        const canvas=document.createElement('canvas');canvas.width=image.width;canvas.height=image.height;
        const ctx=canvas.getContext('2d');ctx.drawImage(image,0,0);const bytes=ctx.getImageData(0,0,image.width,image.height).data;
        const mean=[0,0,0];for(let i=0;i<bytes.length;i+=4)for(let k=0;k<3;k++)mean[k]+=bytes[i+k]/(bytes.length/4);return mean;
       },png.toString('base64'));
      }
      await page.screenshot({path:path.join(report,`${name}-${label}-${background}.png`)});
     }
    }
    measurements.push(row);
    for(const [kind,surface] of Object.entries(row.surfaces)){
     assert.equal(surface.opacity,'1',`${kind}: only the fill becomes translucent, not text/icons`);
     if(kind==='navigation')assert(surface.blur?.includes('blur(6px)'),`${label}: the SDK selection well stays on the shared balanced glass`);
     else assert(surface.rim!=='none'&&surface.shadow!=='none',`${label} ${kind}: a clear lens needs a visible boundary`);
     if(choice.material==='solid')assert(surface.blur?.includes('blur(6px)'),`${label} ${kind}: use the common balanced frost`);
     const translucent=choice.theme==='light'&&choice.material!=='solid';
     if(kind==='navigation')assert(surface.alpha<1,`${label}: the SDK selection well transmits the shared backdrop`);
     else if(translucent)assert.equal(surface.alpha,0,`${label} ${kind}: use the same transparent-ground mechanism as dark; a thick white tint is not sufficient (${surface.fill})`);
     else if(choice.material==='solid')assert(surface.alpha>0&&surface.alpha<1,`${label} ${kind}: a selected lens must transmit the backdrop (${surface.fill})`);
     else assert.equal(surface.alpha,0,`${label} ${kind}: preserve the dark transparent selection`);
     if(surface.light){
      surface.backdropDelta=Math.max(...surface.light.map((v,k)=>Math.abs(v-surface.dark[k])));
      assert(surface.backdropDelta>(kind==='navigation'?5:40),`${label} ${kind}: actual selected pixels ignore the backdrop (${surface.backdropDelta})`);
     }
    }
   }catch(error){errors.push(`${label}: ${String(error)}`);}
  }
 }finally{await context.close();}
 const navigation=await checkNavigationMaterial(browser,{port,report,engine});
 return {name,measurements,moduleFailures,navigation,errors:[...errors,...navigation.errors]};
}

export async function checkNavigationMaterial(browser,{port,report,engine}){
 const errors=[],measurements=[];
 for(const mobile of [false,true])for(const theme of ['light','dark']){
  const name=`navigation-material-${engine}-${mobile?'mobile':'desktop'}-${theme}`;
  const context=await browser.newContext({viewport:mobile?{width:390,height:844}:{width:1280,height:900},isMobile:mobile,hasTouch:mobile,colorScheme:theme}),page=await context.newPage();
  page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(`${name}: ${error}`));
  try{
   await page.goto(`http://127.0.0.1:${port}/app/?scene=devices&machines=60&items=5&theme=${theme}`);
   const selector=mobile?'[data-float-nav]:visible':'[data-landing-strip]:visible',nav=page.locator(selector);await nav.waitFor();
   assert.equal(await nav.locator('.lg-tab-bar-glass').count(),1,'App navigation must use a real Glisse surface, not only glass CSS tokens');
   await page.waitForFunction(selector=>document.querySelector(selector)?.querySelector('.lg-tab-bar-glass[data-rim]'),selector.replace(':visible',''));
   assert(await page.locator('[data-pane-body][data-glisse-backdrop]').count(),'The actual list viewport is a declared backdrop');
   const material=await nav.locator('.lg-tab-bar-glass').evaluate(el=>{const c=getComputedStyle(el);return {blur:c.getPropertyValue('--lg-blur'),shine:c.getPropertyValue('--lg-rim-shine'),rim:el.hasAttribute('data-rim')};});
   assert.equal(parseFloat(material.blur),6);assert(material.rim,'The SDK draws the common material boundary');
   const bounds=await nav.boundingBox(),viewport=page.viewportSize();assert(bounds.x>=0&&bounds.x+bounds.width<=viewport.width&&bounds.y+bounds.height<=viewport.height);
   await nav.getByRole('tab',{name:'会话',exact:true}).click();
   await nav.getByRole('tab',{name:'会话',exact:true}).and(page.locator('[aria-selected=true]')).waitFor();
   // Exercise the same public preference event the native window uses.
   await page.evaluate(()=>{const r=document.documentElement;r.setAttribute('data-window-transparent','');r.setAttribute('data-window-native-chrome','');window.dispatchEvent(new Event('khor:window-surface'));});
   await page.waitForFunction(selector=>document.querySelector(selector)?.hasAttribute('data-navigation-glass-native'),selector.replace(':visible',''));
   assert.equal(await nav.locator('.lg-tab-bar-glass').count(),0,'Native chrome retains its existing material without a second optical layer');
   await page.evaluate(()=>{const r=document.documentElement;r.removeAttribute('data-window-transparent');r.removeAttribute('data-window-native-chrome');window.dispatchEvent(new Event('khor:window-surface'));});
   await nav.locator('.lg-tab-bar-glass').waitFor();
   await (mobile?nav.getByRole('tab',{name:'更多',exact:true}):page.locator('[data-rail-more]:visible')).click();
   await page.locator('[data-nav-menu]:visible').waitFor();await page.locator('[data-nav-more-page]:visible').click();await page.locator('[data-nav-menu]').waitFor({state:'detached'});
   await page.screenshot({path:path.join(report,name+'.png')});measurements.push({mobile,theme,material,bounds});
  }catch(error){errors.push(`${name}: ${error.stack??error}`)}finally{await context.close()}
 }
 return{measurements,errors};
}
