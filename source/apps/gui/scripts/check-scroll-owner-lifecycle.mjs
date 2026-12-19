import assert from 'node:assert/strict';
import {mkdirSync,mkdtempSync,writeFileSync,symlinkSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';

const gui=fileURLToPath(new URL('..',import.meta.url));
const report=process.env.SCROLL_OWNER_OUT??tmpdir();mkdirSync(report,{recursive:true});
const out=mkdtempSync(path.join(report,'scroll-owner-'));
symlinkSync(path.join(gui,'node_modules'),path.join(out,'node_modules'),'dir');
writeFileSync(path.join(out,'index.html'),'<html data-theme="dark" data-glisse-refraction="off"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="data:,"><div id="root"></div><script type="module" src="./probe.tsx"></script></html>');
writeFileSync(path.join(out,'probe.tsx'),`
import React,{useState}from'react';import{createRoot}from'react-dom/client';
import{ScrollArea}from'${gui}/src/components/ScrollArea';import{band,followScrollEdge}from'${gui}/src/lib/scroll-edge';
import'glisse/styles.css';import'${gui}/src/styles/tokens.css';import'${gui}/src/styles/app.css';import'${gui}/src/styles/glisse-theme.css';
followScrollEdge();
function Probe(){const[revision,setRevision]=useState(0);window.swapOwner=()=>setRevision(n=>n+1);
return <section data-owner style={{height:500,display:'flex',flexDirection:'column'}}>
<header data-proof-head data-band ref={band} style={{height:60,flexShrink:0}}>Reading</header>
<div style={{flex:1,minHeight:0}}><ScrollArea key={revision} data-proof-view bar="var(--band-h)" className="h-full">
<span data-progress>progress 000</span>{Array.from({length:80},(_,i)=><div key={i} style={{height:32}}>Row {i}</div>)}
</ScrollArea></div></section>};createRoot(document.getElementById('root')).render(<Probe/>);`);

let server,browser;const results=[];
try{
  server=await createServer({configFile:path.join(gui,'vite.config.ts'),root:gui,cacheDir:path.join(out,'vite'),optimizeDeps:{entries:[path.join(out,'index.html')]},server:{host:'127.0.0.1',port:0,hmr:false,fs:{allow:[gui,out]}},logLevel:'error'});
  await server.listen();const base='http://127.0.0.1:'+server.httpServer.address().port;
  for(const engine of ['chromium','webkit']){
    browser=await(engine==='webkit'?webkit:chromium).launch({headless:true});
    for(const width of [390,1280]){
      const page=await browser.newPage({viewport:{width,height:700}}),errors=[];page.on('pageerror',error=>errors.push(error.message));
      try{
        await page.goto(base+'/@fs/'+out+'/index.html');
        await page.waitForFunction(()=>document.querySelector('[data-proof-view]')?.hasAttribute('data-band-scroll'));
        const evidence=await page.evaluate(async()=>{
          const frame=()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
          await frame();await frame();
          const head=document.querySelector('[data-proof-head]'),port=document.querySelector('[data-proof-view]');
          const height=Object.getOwnPropertyDescriptor(HTMLElement.prototype,'offsetHeight').get;
          let reads=0;Object.defineProperty(head,'offsetHeight',{configurable:true,get(){reads++;return height.call(this)}});
          const before={range:port.scrollHeight-port.clientHeight,bar:head.parentElement.style.getPropertyValue('--band-h')};
          port.scrollTop=200;await frame();reads=0;
          for(let i=0;i<24;i++){
            document.querySelector('[data-progress]').textContent='progress '+String(i).padStart(3,'0');
            await frame();
          }
          const contentReads=reads;
          const after={range:port.scrollHeight-port.clientHeight,bar:head.parentElement.style.getPropertyValue('--band-h'),top:port.scrollTop};
          head.style.height='84px';await frame();await frame();
          const resized=head.parentElement.style.getPropertyValue('--band-h');
          const parkedBefore={height:port.clientHeight,range:port.scrollHeight-port.clientHeight};
          head.parentElement.style.visibility='hidden';head.append(document.createTextNode(' parked'));
          await frame();
          const parked={owned:port.hasAttribute('data-band-scroll'),height:port.clientHeight,range:port.scrollHeight-port.clientHeight};
          head.parentElement.style.removeProperty('visibility');await frame();
          port.scrollTop=0;await frame();port.setAttribute('data-scroll-before','');await frame();
          const beforeState=head.hasAttribute('data-scrolled');port.removeAttribute('data-scroll-before');await frame();
          const atTop=!head.hasAttribute('data-scrolled');
          window.swapOwner();await frame();await frame();
          const replacement=document.querySelector('[data-proof-view]');
          return {before,after,contentReads,resized,parkedBefore,parked,beforeState,atTop,replaced:replacement!==port,owned:replacement.hasAttribute('data-band-scroll'),sdk:head.hasAttribute('data-band-sdk')};
        });
        assert.equal(evidence.contentReads,0,'SDK content updates must not rediscover and measure their unchanged header owner');
        assert.deepEqual(evidence.after,{...evidence.before,top:200},'Content updates retain viewport geometry and reading position');
        assert.equal(evidence.resized,'84px','Actual header resize still updates the owned depth');
        assert.deepEqual(evidence.parked,{owned:true,...evidence.parkedBefore},'A parked whole page keeps its connected viewport owner and geometry');
        assert(evidence.beforeState&&evidence.atTop,'Logical content before the viewport still updates the head state');
        assert(evidence.replaced&&evidence.owned&&evidence.sdk,'Replacing the viewport binds its new owner before paint');
        assert.deepEqual(errors,[]);results.push({engine,width,passed:true,evidence});
      }catch(error){results.push({engine,width,passed:false,error:String(error.stack??error),errors});await page.screenshot({path:path.join(out,`${engine}-${width}-failure.png`)}).catch(()=>{});}
      finally{await page.close();}
    }
    await browser.close();browser=null;
  }
  writeFileSync(path.join(out,'results.json'),JSON.stringify(results,null,2));console.log(JSON.stringify({out,results},null,2));
  assert(results.every(result=>result.passed),'Scroll owner lifecycle regression failed');
}finally{await browser?.close();await server?.close();rmSync(path.join(out,'node_modules'),{force:true});}
