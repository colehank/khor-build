// Real DeckBand/React/portal with controlled pointer-capture faults and touch
// ordering. Chromium additionally exercises a native CDP touch contact. This
// is not certification of physical iPhone event delivery/compositing.
import assert from 'node:assert/strict';
import {mkdirSync,mkdtempSync,writeFileSync,symlinkSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url));
const report=process.env.DECK_CONTACT_OUT??tmpdir();mkdirSync(report,{recursive:true});
const out=mkdtempSync(path.join(report,'deck-contact-'));
symlinkSync(path.join(gui,'node_modules'),path.join(out,'node_modules'),'dir');
writeFileSync(path.join(out,'index.html'),'<html data-theme="dark" data-glisse-refraction="off"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="data:,"><div id="root"></div><script type="module" src="./probe.tsx"></script></html>');
writeFileSync(path.join(out,'probe.tsx'),`
import React,{useState}from'react';import{createRoot}from'react-dom/client';
import{DeckBand}from'${gui}/src/components/DeckBand';
import'glisse/styles.css';import'${gui}/src/styles/tokens.css';import'${gui}/src/styles/app.css';import'${gui}/src/styles/glisse-theme.css';
const placement=new URLSearchParams(location.search).get('placement')||'bottom';
const faces=Array.from({length:4},(_,i)=>({id:'f'+i,label:'Session '+i,path:'',face:null}));
window.probeEvents=[];
function Probe(){const[active,setActive]=useState('f0');return <section data-session-screen style={{height:'100dvh',display:'flex',flexDirection:'column',padding:24,boxSizing:'border-box'}}>
{placement==='bottom'&&<div style={{flex:1}}>Image preview</div>}
<div data-deck-pill style={{height:44,display:'flex',flexShrink:0}}><DeckBand placement={placement} faces={faces} active={active}
 onFocus={id=>{window.probeEvents.push('focus:'+id);setActive(id)}} onTitle={()=>window.probeEvents.push('title')} onNew={()=>window.probeEvents.push('new')} onOverview={()=>window.probeEvents.push('overview')}
 renderFace={placement==='header'?f=><span>{f.label}</span>:undefined}/></div>
{placement==='header'&&<div style={{flex:1}}>Conversation</div>}</section>}
const root=createRoot(document.getElementById('root'));root.render(<Probe/>);window.unmountProbe=()=>root.unmount();`);
const scenarios=['window-up','window-switch','window-new','window-overview','window-cancel','touch-before-pointer','touch-after-pointer','touch-cancel','unknown-contact-end','unrelated-touch-end','unrelated-pointer-up','next-primary','release-capture-throws','acquire-capture-throws','blur','pagehide','escape','lost-capture','unmount'];
let server,browser;const results=[];
try{
 server=await createServer({configFile:path.join(gui,'vite.config.ts'),root:gui,cacheDir:path.join(out,'vite'),optimizeDeps:{entries:[path.join(out,'index.html')]},server:{host:'127.0.0.1',port:0,hmr:false,fs:{allow:[gui,out]}},logLevel:'error'});await server.listen();
 const base='http://127.0.0.1:'+server.httpServer.address().port;
 for(const engine of ['chromium','webkit']){
  browser=await(engine==='webkit'?webkit:chromium).launch({headless:true});
  for(const placement of ['bottom','header'])for(const scenario of [...scenarios,...(engine==='chromium'?['native-touch']:[])]){
   const context=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true}),page=await context.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',e=>errors.push(e.message));
   let cdp;const evidence={input:scenario==='native-touch'?'chromium-cdp-touch':'controlled-routing-and-capture'};
   try{
    await page.goto(base+'/@fs/'+out+'/index.html?placement='+placement);const band=page.locator('[data-deck-band]');await band.waitFor();
    const frame=()=>page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));await frame();
    const rect=await band.boundingBox(),x=rect.x+rect.width/2,y=rect.y+rect.height/2;
    const pointer=async(type,target='band',id=17)=>page.evaluate(({type,target,id,x,y})=>{
     (target==='band'?document.querySelector('[data-deck-band]'):window).dispatchEvent(new PointerEvent(type,{bubbles:true,cancelable:true,pointerId:id,pointerType:'touch',isPrimary:true,button:0,buttons:type==='pointerup'||type==='pointercancel'?0:1,clientX:x,clientY:y}));
    },{type,target,id,x,y});
    const touch=async(type,id=41,remaining=[])=>page.evaluate(({type,id,remaining,x,y})=>{
     const band=document.querySelector('[data-deck-band]'),point=n=>({identifier:n,target:band,clientX:x,clientY:y,pageX:x,pageY:y});
     const e=new Event(type,{bubbles:true,cancelable:true});Object.defineProperties(e,{touches:{value:remaining.map(point)},changedTouches:{value:[point(id)]}});window.dispatchEvent(e);
    },{type,id,remaining,x,y});
    if(scenario==='native-touch'){
     cdp=await context.newCDPSession(page);await cdp.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{id:17,x,y}]});
    }else{
     await band.evaluate((node,throws)=>{let held=false;node.setPointerCapture=()=>{if(throws)throw new DOMException('Injected acquisition fault','InvalidStateError');held=true};node.hasPointerCapture=()=>held;node.releasePointerCapture=()=>{held=false};},scenario==='acquire-capture-throws');
     if(scenario==='touch-before-pointer')await touch('touchstart',41,[41]);
     await pointer('pointerdown');
    }
    if(scenario==='acquire-capture-throws')await frame();
    else{
     await page.waitForFunction(()=>document.querySelector('[data-deck-band]')?.getAttribute('data-band-steer-phase')==='steering');
     assert.equal(await page.locator('[data-deck-selector]').count(),1,'A hold must really open the production selector');
     if(scenario==='touch-after-pointer'||scenario==='touch-cancel'||scenario==='unrelated-touch-end')await touch('touchstart',41,[41]);
     if(scenario==='release-capture-throws')await band.evaluate(node=>{node.releasePointerCapture=()=>{throw new DOMException('Injected release fault','InvalidStateError')}});
     if(['window-switch','window-new','window-overview'].includes(scenario)){
      const dx=scenario==='window-switch'?-40:0,unit=await band.evaluate(n=>parseFloat(getComputedStyle(n).getPropertyValue('--touch'))||44),dy=scenario==='window-switch'?0:unit*(scenario==='window-new'?2.5:6)*(placement==='header'?1:-1);
      await band.dispatchEvent('pointermove',{bubbles:true,pointerId:17,pointerType:'touch',isPrimary:true,button:0,buttons:1,clientX:x+dx,clientY:y+dy});await frame();
      if(scenario==='window-switch')assert.equal(await band.getAttribute('data-band-preview'),'f1','The fixture must really preview a different tab');
      else assert.equal(await page.locator('[data-deck-selector]').getAttribute('data-fan-intent'),scenario==='window-new'?'new':'overview','The fixture must enter the intended action');
      await pointer('pointerup','window');
     }else if(scenario==='window-up'||scenario==='window-cancel'||scenario==='unrelated-pointer-up'){
      if(scenario==='unrelated-pointer-up'){await pointer('pointerup','window',99);await frame();assert.equal(await page.locator('[data-deck-selector]').count(),1,'An unrelated pointer cannot finish the owned contact');}
      await pointer(scenario==='window-cancel'?'pointercancel':'pointerup','window');
     }else if(scenario==='touch-before-pointer'||scenario==='touch-after-pointer'||scenario==='touch-cancel'||scenario==='unknown-contact-end'||scenario==='unrelated-touch-end'){
      if(scenario==='unrelated-touch-end'){await touch('touchend',99,[41]);await frame();assert.equal(await page.locator('[data-deck-selector]').count(),1,'Another finger ending cannot finish the owned contact');}
      await touch(scenario==='touch-cancel'?'touchcancel':'touchend');
     }else if(scenario==='next-primary')await pointer('pointerdown','window',99);
     else if(scenario==='blur'||scenario==='pagehide')await page.evaluate(type=>window.dispatchEvent(new Event(type)),scenario);
     else if(scenario==='escape')await page.keyboard.press('Escape');
     else if(scenario==='lost-capture')await pointer('lostpointercapture');
     else if(scenario==='unmount')await page.evaluate(()=>window.unmountProbe());
     else if(scenario==='native-touch')await cdp.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});
     else await pointer('pointerup');
    }
    await frame();evidence.selector=await page.locator('[data-deck-selector]').count();evidence.backdrop=await page.locator('[data-session-selector-backdrop]').count();evidence.phase=scenario==='unmount'?null:await band.getAttribute('data-band-steer-phase');evidence.events=await page.evaluate(()=>window.probeEvents);
    assert.equal(evidence.selector,0,'A finished or interrupted contact must not leave the tab selector visible');assert.equal(evidence.backdrop,0,'The selector blur backdrop must be released with its contact');
    assert(scenario==='unmount'||evidence.phase==='idle','No hold timer or steering loop survives the contact');
    const expected=scenario==='window-switch'?['focus:f1']:scenario==='window-new'?['new']:scenario==='window-overview'?['overview']:[];
    assert.deepEqual(evidence.events,expected,'Only a deliberately selected destination commits, exactly once');
    if(scenario!=='unmount'&&scenario!=='native-touch'){
     await pointer('pointerup','window');await touch('touchend');await frame();
     assert.equal(await page.locator('[data-deck-selector]').count(),0);assert.deepEqual(await page.evaluate(()=>window.probeEvents),expected,'Duplicate end events do not activate a second action');
    }
    assert.deepEqual(errors,[]);results.push({engine,placement,scenario,passed:true,evidence});
   }catch(error){results.push({engine,placement,scenario,passed:false,error:String(error.stack??error),errors,evidence});await page.screenshot({path:path.join(out,`${engine}-${placement}-${scenario}.png`)}).catch(()=>{});}
   finally{await cdp?.detach();await context.close();}
  }
  await browser.close();browser=null;
 }
 writeFileSync(path.join(out,'results.json'),JSON.stringify(results,null,2));console.log(JSON.stringify({out,passed:results.filter(x=>x.passed).length,total:results.length,results},null,2));
 assert(results.every(x=>x.passed),'Deck contact lifecycle regression failed');
}finally{await browser?.close();await server?.close();rmSync(path.join(out,'node_modules'),{force:true});}
