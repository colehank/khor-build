// Exercise the pinned renderer's real DOM snapshot and canvas, not a CSS mock.
import assert from 'node:assert/strict';
import {readFileSync,mkdirSync,writeFileSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {build} from 'esbuild';
import {webkit} from 'playwright-core';
import {glisseRoot,prefilterSource,upstreamSource} from "./glisse-prefilter.mjs";
import {safariReplacements,wholeFaceReplacements} from "./glisse-safari.mjs";
const root=fileURLToPath(new URL('..',import.meta.url));
const out=process.env.KHOR_GLISSE_SAFARI_OUT??'/Volumes/disk0/Khor/caches/tmp/glisse-safari';mkdirSync(out,{recursive:true});
const fixed=prefilterSource(upstreamSource(readFileSync(path.join(glisseRoot(),'dist/index.js'),'utf8'),'index.js'),'index.js');
let before=fixed;for(const [old,next]of [...safariReplacements].reverse())before=before.replace(next,old);
assert.equal(upstreamSource(before,'index.js'),upstreamSource(fixed,'index.js'),'A/B differs only by the bounded Safari correction');
const classify=source=>new Function(source.match(/const transparent = .*?;\n/)[0]+'return transparent;')();
const oldTransparent=classify(before),transparent=classify(fixed);
assert.equal(oldTransparent('rgb(0, 0, 0)'),true,'Reproduce the opaque-black classification defect');
for(const color of ['rgb(0, 0, 0)','rgb(180, 60, 0)','rgb(0 0 0)','rgba(0, 0, 0, 1)','color(srgb 0 0 0 / 1)'])assert.equal(transparent(color),false,color+' remains opaque');
for(const color of ['transparent','rgba(0, 0, 0, 0)','rgb(1 1 1 / 0)','color(display-p3 1 0 0 / 0%)'])assert.equal(transparent(color),true,color+' remains transparent');
const fixture=`import React from 'react';import{createRoot}from'react-dom/client';import{Glass}from'glisse';
function Fixture(){return <><main data-glisse-backdrop style={{position:'relative',width:440,height:320,background:'rgb(0, 0, 0)'}}>
 <div data-clip style={{position:'absolute',left:20,top:20,width:100,height:230,overflow:'hidden',borderRadius:12}}><div style={{position:'absolute',left:130,top:60,width:220,height:100,background:'rgb(255, 0, 32)'}}/></div>
 </main><Glass data-probe style={{position:'fixed',top:65,left:140,width:230,height:130,borderRadius:26,padding:20,boxSizing:'border-box'}}><span data-label>Foreground</span></Glass></>};createRoot(document.getElementById('root')).render(<Fixture/>);`;
let whole=fixed;for(const [old,next]of wholeFaceReplacements)whole=whole.replace(old,next);
const bundles={};for(const [mode,source]of [['before',before],['whole-face',whole],['fixed',fixed]]){
 const result=await build({stdin:{contents:fixture,resolveDir:root,loader:'tsx'},bundle:true,write:false,format:'iife',define:{'process.env.NODE_ENV':'"production"'},plugins:[{name:'pinned-safari-comparison',setup(b){b.onLoad({filter:/glisse\/dist\/index\.js$/},()=>({contents:source,loader:'js'}))}}]});bundles[mode]=result.outputFiles[0].text;
}
const browser=await webkit.launch({headless:true}),results=[];
try{for(const dpr of [1,2,3])for(const mode of ['before','whole-face','fixed']){
 const page=await browser.newPage({viewport:{width:440,height:320},deviceScaleFactor:dpr}),errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.setContent('<html data-theme="dark" style="--lg-glass:rgba(40,40,40,.42);--lg-blur:6px"><body style="margin:0;background:#000;color:#fff"><div id="root"></div></body></html>');
 await page.addScriptTag({content:bundles[mode]});await page.locator('[data-probe] canvas').waitFor();
 const sample=()=>{
  const c=document.querySelector('[data-probe] canvas'),p=c.getContext('2d').getImageData(0,0,c.width,c.height);let red=0,maxRed=0,alpha=0,n=0;
  for(let y=0;y<p.height;y++)for(let x=0;x<p.width;x++){
   const i=(y*p.width+x)*4,a=p.data[i+3]/255,value=(p.data[i]-(p.data[i+1]+p.data[i+2])/2)*a;red+=value;maxRed=Math.max(maxRed,value);
   if(x>p.width*.2&&x<p.width*.8&&y>p.height*.2&&y<p.height*.8){alpha+=p.data[i+3];n++;}
  }return{red:red/(p.width*p.height),maxRed,alpha:alpha/n,centerAlpha:p.data[(Math.floor(p.height/2)*p.width+Math.floor(p.width/2))*4+3],png:c.toDataURL(),drawn:document.querySelector('[data-probe]').dataset.drawn,blur:getComputedStyle(document.querySelector('[data-probe]')).backdropFilter};
 };
 await page.waitForTimeout(300);const hidden=await page.evaluate(sample);
 if(mode==='before')assert(hidden.maxRed>10,'Old renderer must reproduce hidden destructive-color leakage: '+JSON.stringify({red:hidden.red,maxRed:hidden.maxRed}));
 else {
  assert(hidden.red<.01,'Clipped red content must not enter the glass');
  if(mode==='whole-face'){assert(hidden.centerAlpha>254,'Reproduce the prior center owned by the asynchronous canvas');assert.equal(hidden.blur,'none');}
  else {assert(hidden.centerAlpha<1,'The scrolling center must not be replaced by a JS-painted frame');assert.equal(hidden.drawn,'');assert.match(hidden.blur,/blur\(/,'The native compositor retains the live blurred center');}
 }
 await page.locator('[data-clip]').evaluate(el=>el.style.width='380px');await page.waitForTimeout(180);const visible=await page.evaluate(sample);assert(visible.red>30,'Visible source pixels are rendered: this is not a disabled/blank lens');
 await page.locator('[data-clip]').evaluate(el=>el.style.width='100px');await page.waitForTimeout(180);const restored=await page.evaluate(sample);
 if(mode==='fixed')assert(restored.red<.01,'Clipping returns after the parent changes size');
 await page.locator('[data-label]').evaluate(el=>el.textContent='Different foreground label');await page.waitForTimeout(120);const label=await page.evaluate(sample);assert.equal(label.png,restored.png,'Foreground cannot become its own background rectangle');
 writeFileSync(path.join(out,mode+'-dpr'+dpr+'.png'),Buffer.from(hidden.png.split(',')[1],'base64'));assert.deepEqual(errors,[]);
 results.push({mode,dpr,hidden:{red:hidden.red,alpha:hidden.alpha,centerAlpha:hidden.centerAlpha},visible:{red:visible.red},restored:{red:restored.red}});await page.close();
 }}finally{await browser.close()}
writeFileSync(path.join(out,'results.json'),JSON.stringify(results,null,2));console.log(JSON.stringify(results));
console.log('PASS opaque/transparent colors, clipped destructive content, live clip resizing, foreground exclusion, native live center and retained refracted rim at DPR1/2/3');
