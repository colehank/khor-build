// Real SDK, React renders and input. Run on the GUI test host; no native or
// frame-performance pass is inferred from this render-work regression.
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import {join,isAbsolute} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url)),out=process.env.GLASS_MATERIAL_OUT??process.env.CHECK_OUT;
assert(out&&isAbsolute(out),'supply absolute GLASS_MATERIAL_OUT');await mkdir(out,{recursive:true});
const fixture=await mkdtemp(join(gui,'.glass-material-check-')),engines=(process.env.GLASS_MATERIAL_ENGINES??'chromium,webkit').split(',');assert(engines.every(name=>['chromium','webkit'].includes(name)));
await writeFile(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
await writeFile(join(fixture,'probe.tsx'),`
import React,{useState} from 'react';import {createRoot} from 'react-dom/client';import {Glass} from 'glisse';
import {GlassMaterial} from '/src/components/GlassMaterial';
const backing={height:90,borderRadius:24,width:'100%'};
function Probe(){const [count,change]=useState(0),[width,resize]=useState(220),[tint,colour]=useState(undefined),[variant,vary]=useState(undefined);
 return <main style={{padding:24,background:'linear-gradient(120deg,#473c93,#d5b45a)',width}}>
 <button data-update onClick={()=>change(n=>n+1)}>Update prose</button><button data-width onClick={()=>resize(300)}>Resize</button>
 <button data-tint onClick={()=>colour('#35915a')}>Tint</button><button data-variant onClick={()=>vary('clear')}>Variant</button>
 <button data-theme onClick={()=>document.documentElement.dataset.theme=document.documentElement.dataset.theme==='dark'?'light':'dark'}>Theme</button>
 <Glass data-baseline style={backing} tint={tint} variant={variant}/>
 <GlassMaterial data-material style={backing} tint={tint} variant={variant}/>
 <GlassMaterial data-interactive style={backing} interactive aria-label="Real material press"/>
 <p data-prose>{count} synthetic prose revisions</p></main>;
}
createRoot(document.getElementById('root')).render(<Probe/>);
`);
let server;const results=[];
try{
 server=await createServer({root:gui,configFile:join(gui,'vite.config.ts'),server:{host:'127.0.0.1',port:0},logLevel:'error'});await server.listen();const origin=server.resolvedUrls.local[0],path=fixture.slice(gui.length).replaceAll('\\','/')+'/index.html';
 for(const engine of engines){const browser=await({chromium,webkit}[engine]).launch({headless:true});try{
  const page=await browser.newPage({viewport:{width:900,height:740}}),result={engine,passed:false};results.push(result);const errors=[];page.on('pageerror',error=>errors.push(error.name));
  try{
   await page.goto(new URL(path,origin).href);await page.waitForFunction(()=>['[data-baseline]','[data-material]'].every(selector=>document.querySelector(selector)?.style.getPropertyValue('--lg-rim')));
   await page.waitForTimeout(1000);
   await page.evaluate(()=>{const a=document.querySelector('[data-baseline]'),b=document.querySelector('[data-material]'),facts={baseline:0,material:0},watch=new MutationObserver(rows=>{for(const row of rows)facts[row.target===a?'baseline':'material']++});watch.observe(a,{attributes:true,attributeFilter:['style','data-rim']});watch.observe(b,{attributes:true,attributeFilter:['style','data-rim']});window.materialProbe={a,b,facts,watch};});
   for(let i=1;i<=30;i++){await page.locator('[data-update]').click();await page.locator('[data-prose]').filter({hasText:i+' synthetic'}).waitFor();}
   await page.waitForFunction(()=>window.materialProbe.facts.baseline>=30);
   const mutations=await page.evaluate(()=>{const probe=window.materialProbe;probe.watch.disconnect();return{...probe.facts,sameNode:document.querySelector('[data-material]')===probe.b}});
   assert(mutations.baseline>=30,'the direct SDK counterexample must still demonstrate per-render rim work');assert.equal(mutations.material,0,'unchanged material props repeated the SDK rim fit');assert(mutations.sameNode,'content updates remounted the material');result.mutations=mutations;
   const rim=()=>page.locator('[data-material]').evaluate(node=>node.style.getPropertyValue('--lg-rim'));
   const original=await rim();await page.locator('[data-width]').click();await page.waitForFunction(previous=>document.querySelector('[data-material]').style.getPropertyValue('--lg-rim')!==previous,original);result.resize=true;
   const sized=await rim();await page.locator('[data-theme]').click();await page.waitForFunction(previous=>document.querySelector('[data-material]').style.getPropertyValue('--lg-rim')!==previous,sized);result.theme=true;
   await page.locator('[data-tint]').click();await page.waitForFunction(()=>document.querySelector('[data-material]').hasAttribute('data-tint'));result.tint=true;
   await page.locator('[data-variant]').click();await page.locator('[data-material][data-variant=clear]').waitFor();result.variant=true;
   const press=page.locator('[data-interactive]');await press.hover();await page.mouse.down();await page.locator('[data-interactive][data-pressed]').waitFor();await page.mouse.up();await page.waitForFunction(()=>!document.querySelector('[data-interactive]').hasAttribute('data-pressed'));result.press=true;
   assert.deepEqual(errors,[]);result.passed=true;
  }catch(error){result.kindCode=error.name==='TimeoutError'?1:error.code==='ERR_ASSERTION'?2:0;await page.screenshot({path:join(out,engine+'-material-failure.png')}).catch(()=>{});}
  finally{await page.close();await writeFile(join(out,'glass-material.json'),JSON.stringify({scope:'real SDK render/resize/theme/props/input regression, not native frame acceptance',results},null,2));}
 }finally{await browser.close();}}
}finally{await server?.close();await rm(fixture,{recursive:true,force:true});}
assert(results.length===engines.length&&results.every(result=>result.passed),'glass material render lifecycle regression');
