// Production MermaidBlock, queue, scrub and cache. A deterministic library
// stand-in exposes draw ownership/counts; check-md separately uses real Mermaid.
import assert from 'node:assert/strict';
import {mkdirSync,mkdtempSync,writeFileSync,symlinkSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url)),report=process.env.MERMAID_LIFECYCLE_OUT??tmpdir();mkdirSync(report,{recursive:true});
const out=mkdtempSync(path.join(report,'mermaid-lifecycle-'));symlinkSync(path.join(gui,'node_modules'),path.join(out,'node_modules'),'dir');
writeFileSync(path.join(out,'index.html'),'<html data-theme="dark"><meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script></html>');
writeFileSync(path.join(out,'library.ts'),`
let theme={};export default{initialize(value){theme=value.themeVariables;window.diagramFixture.configs.push(value)},async render(id,code){
const fixture=window.diagramFixture;fixture.calls.push(code);if(code==='held')await new Promise(resolve=>fixture.release=()=>{fixture.release=null;resolve()});
await new Promise(resolve=>setTimeout(resolve,2));
return{svg:'<svg data-code="'+code+'" data-theme="'+theme.primaryColor+'" xmlns="http://www.w3.org/2000/svg"><desc>'+(code.startsWith('large')?'x'.repeat(200000):'')+'</desc><text>'+code+'</text><image href="https://not-requested.test/x"/><text onclick="alert(1)">safe</text></svg>'}}};`);
writeFileSync(path.join(out,'probe.tsx'),`
import React from'react';import{createRoot}from'react-dom/client';import{flushSync}from'react-dom';import{MermaidBlock}from'${gui}/src/components/Mermaid';
import'${gui}/src/styles/tokens.css';import'${gui}/src/styles/app.css';
window.diagramFixture={calls:[],configs:[],release:null};const root=createRoot(document.getElementById('root'));
window.diagramFixture.show=codes=>flushSync(()=>root.render(<>{codes.map((code,i)=><MermaidBlock key={i} code={code}><pre>{code}</pre></MermaidBlock>)}</>));`);
let server,browser;const results=[];
try{
 server=await createServer({configFile:path.join(gui,'vite.config.ts'),root:gui,cacheDir:path.join(out,'vite'),resolve:{alias:[{find:'mermaid',replacement:path.join(out,'library.ts')},{find:'@',replacement:path.join(gui,'src')}]},optimizeDeps:{entries:[path.join(out,'index.html')]},server:{host:'127.0.0.1',port:0,hmr:false,fs:{allow:[gui,out]}},logLevel:'error'});await server.listen();const base='http://127.0.0.1:'+server.httpServer.address().port;
 for(const engine of ['chromium','webkit']){
  browser=await(engine==='webkit'?webkit:chromium).launch({headless:true});
  for(const scenario of ['deduplicate','cancel-queued','entry-budget','payload-budget','theme-and-scrub']){
   const page=await browser.newPage({viewport:{width:390,height:844}}),errors=[],evidence={};page.setDefaultTimeout(15000);page.on('pageerror',e=>errors.push(e.message));
   try{
    await page.goto(base+'/@fs/'+out+'/index.html');await page.waitForFunction(()=>!!window.diagramFixture?.show);
    const show=async code=>{await page.evaluate(code=>diagramFixture.show([code]),code);await page.waitForFunction(code=>document.querySelector('[data-mermaid="drawn"] svg')?.getAttribute('data-code')===code,code);};
    if(scenario==='deduplicate'){
     await page.evaluate(()=>diagramFixture.show(Array(40).fill('same')));await page.waitForFunction(()=>document.querySelectorAll('[data-mermaid="drawn"]').length===40);
     evidence.calls=await page.evaluate(()=>diagramFixture.calls.length);assert.equal(evidence.calls,1,'Concurrent identical diagrams share one library render');
    }else if(scenario==='cancel-queued'){
     await page.evaluate(()=>diagramFixture.show(['held',...Array.from({length:40},(_,i)=>'queued-'+i)]));await page.waitForFunction(()=>!!diagramFixture.release);
     await page.evaluate(()=>{diagramFixture.show([]);diagramFixture.release()});
     await page.evaluate(async()=>{let count=-1,quiet=performance.now(),until=quiet+3000;while(performance.now()<until){await new Promise(r=>setTimeout(r,20));if(diagramFixture.calls.length!==count){count=diagramFixture.calls.length;quiet=performance.now()}else if(performance.now()-quiet>=150)return}throw Error('Diagram work did not settle')});
     evidence.calls=await page.evaluate(()=>diagramFixture.calls.slice());assert.deepEqual(evidence.calls,['held'],'Leaving a document discards its queued rendering work');
     assert.equal(await page.locator('[data-mermaid]').count(),0);await show('queued-39');assert.equal(await page.evaluate(()=>diagramFixture.calls.length),2,'A departed request did not populate a retained result');
    }else if(scenario==='entry-budget'||scenario==='payload-budget'){
     const count=scenario==='entry-budget'?70:40,prefix=scenario==='entry-budget'?'small-':'large-';
     for(let i=0;i<count;i++)await show(prefix+i);
     await show(prefix+'0');evidence.calls=await page.evaluate(()=>diagramFixture.calls.length);evidence.distinct=count;evidence.svgCharacters=scenario==='payload-budget'?200000:0;
     assert.equal(evidence.calls,count+1,scenario==='entry-budget'?'Entry budget evicts old diagrams':'SVG payload budget evicts large results before the entry limit');
     await show(prefix+'0');assert.equal(await page.evaluate(()=>diagramFixture.calls.length),count+1,'The newest result remains reusable');
    }else{
     await show('theme');await page.evaluate(()=>{document.documentElement.style.setProperty('--muted','#123456');document.documentElement.dataset.theme='light'});
     await page.waitForFunction(()=>document.querySelector('[data-mermaid="drawn"] svg')?.getAttribute('data-theme')==='#123456');
     evidence.calls=await page.evaluate(()=>diagramFixture.calls.length);assert.equal(evidence.calls,2,'The drawing remains scoped to its current ground');
     assert.equal(await page.locator('[data-mermaid] image,[data-mermaid] [onclick]').count(),0,'Retained results keep the SVG sanitizer');
    }
    assert.deepEqual(errors,[]);results.push({engine,scenario,passed:true,evidence});
   }catch(error){results.push({engine,scenario,passed:false,evidence,error:String(error.stack??error),errors});await page.screenshot({path:path.join(out,`${engine}-${scenario}.png`)}).catch(()=>{});}
   finally{await page.close();}
  }
  await browser.close();browser=null;
 }
 writeFileSync(path.join(out,'results.json'),JSON.stringify(results,null,2));console.log(JSON.stringify({out,results},null,2));assert(results.every(r=>r.passed),'Mermaid resource lifecycle regression failed');
}finally{await browser?.close();await server?.close();rmSync(path.join(out,'node_modules'),{force:true});}
