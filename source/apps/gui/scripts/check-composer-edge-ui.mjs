// The actual conversation footer shares the desktop shell's bottom edge.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {chromium,webkit} from 'playwright-core';
assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});const results=[];
for(const name of (process.env.COMPOSER_ENGINES??'chromium,webkit').split(',')){
 const browser=await ({chromium,webkit}[name]).launch({headless:true,...(name==='chromium'?{channel:'chrome'}:{})});
 try{for(const width of (process.env.COMPOSER_WIDTHS??'390,430,1200,1600').split(',').map(Number))for(const scene of ['gui','plan','khor']){
  const page=await browser.newPage({viewport:{width,height:900},isMobile:width<760,hasTouch:width<760});page.setDefaultTimeout(10000);const errors=[];page.on('pageerror',e=>errors.push(e.message));
  await page.addInitScript(({width})=>{const view=new EventTarget();Object.assign(view,{width,height:900,offsetLeft:0,offsetTop:0,pageLeft:0,pageTop:0,scale:1});Object.defineProperty(window,'visualViewport',{get:()=>view});window.__composerKeyboard=on=>{view.height=on?540:900;view.dispatchEvent(new Event('resize'));};},{width});
  try{
   await page.goto('http://127.0.0.1:25000/?scene='+scene+'&data=fixture');const composer=page.locator('[data-conversation-composer]:visible');await composer.locator('[data-chat-box]').waitFor();
   const measure=()=>composer.evaluate(el=>{const box=el.querySelector('[data-chat-box]').getBoundingClientRect(),screen=el.closest('[data-session-screen]'),sidebar=document.querySelector('[data-app-sidebar]'),host=screen?.querySelector('[data-session-composer]'),narrow=!!screen;return {narrow,bottom:box.bottom,height:box.height,edge:(narrow?screen:sidebar).getBoundingClientRect().bottom,gap:parseFloat(getComputedStyle(el).getPropertyValue('--gap-in')),safe:host?parseFloat(getComputedStyle(host).paddingBottom):0};});
   const check=async()=>{const m=await measure();assert(Math.abs(m.edge-m.bottom-(m.narrow?m.gap+m.safe:0))<1,'composer bottom must align with the desktop sidebar or keep one narrow footer gap: '+JSON.stringify(m));return m;};
   const initial=await check();
   if(scene==='gui'){
    const input=composer.locator('textarea[data-composer-text]');await input.fill('第一行\n第二行\n第三行\n第四行');assert((await input.inputValue()).includes('第四行'));await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));const expanded=await check();assert(expanded.height>initial.height,'a growing draft stays anchored at the same bottom');await input.fill('');
    if(width<760){await page.evaluate(()=>window.__composerKeyboard(true));await page.waitForFunction(()=>document.documentElement.hasAttribute('data-keyboard'));await check();await page.evaluate(()=>window.__composerKeyboard(false));await page.waitForFunction(()=>!document.documentElement.hasAttribute('data-keyboard'));await check();}
    else{const surface=page.locator('[data-chat-surface]:visible'),room=120;await surface.evaluate((el,room)=>el.style.setProperty('--attachment-panel-room',room+'px'),room);const panel=await measure();assert(Math.abs(initial.edge-panel.bottom-room-initial.gap)<1,'an external attachment band keeps its own gap');await surface.evaluate(el=>el.style.removeProperty('--attachment-panel-room'));await check();}
   }
   await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))));
   assert.deepEqual(errors,[]);results.push({engine:name,width,scene,ok:true,initial});if(width===1200||width===430)await page.screenshot({path:process.env.CHECK_OUT+`/${name}-${width}-${scene}.png`});
  }catch(error){results.push({engine:name,width,scene,ok:false,error:error.message,errors});await page.screenshot({path:process.env.CHECK_OUT+`/${name}-${width}-${scene}-failed.png`});}
  finally{await page.close();}
 }}finally{await browser.close();}
}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(row=>!row.ok))process.exitCode=1;
