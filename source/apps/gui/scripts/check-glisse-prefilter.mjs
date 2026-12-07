// Compare the actual pinned SDK and the bounded patch, not a shader imitation.
import assert from 'node:assert/strict';
import {readFileSync,writeFileSync,mkdirSync,mkdtempSync,rmSync} from 'node:fs';
import path from 'node:path';
import {tmpdir} from 'node:os';
import {fileURLToPath} from 'node:url';
import {build} from 'esbuild';
import {webkit} from 'playwright-core';
import {glisseRoot,patchGlisse,upstreamSource,prefilterSource} from "./glisse-prefilter.mjs";
import {safariSource,wholeFaceReplacements} from "./glisse-safari.mjs";
const gui=fileURLToPath(new URL('..',import.meta.url));
const out=process.env.KHOR_GLISSE_PREFILTER_OUT||path.join(tmpdir(),'khor-glisse-prefilter');
mkdirSync(out,{recursive:true});
const scratch=mkdtempSync(path.join(out,'install-'));
try{
 mkdirSync(path.join(scratch,'dist'));writeFileSync(path.join(scratch,'package.json'),' {"version":"1.0.2"}');
 for(const file of ['index.js','index.cjs'])writeFileSync(path.join(scratch,'dist',file),upstreamSource(readFileSync(path.join(glisseRoot(),'dist',file),'utf8'),file));
 assert.throws(()=>patchGlisse(scratch,true),/lacks the verified/);
 assert.equal(patchGlisse(scratch),2);assert.equal(patchGlisse(scratch),0);assert.equal(patchGlisse(scratch,true),0);
 // Upgrade the exact previous whole-face revision without losing color/clipping fixes.
 for(const file of ['index.js','index.cjs']){let source=prefilterSource(upstreamSource(readFileSync(path.join(glisseRoot(),'dist',file),'utf8'),file),file);for(const [old,next]of wholeFaceReplacements)source=source.replace(old,next);writeFileSync(path.join(scratch,'dist',file),source);}
 assert.equal(patchGlisse(scratch),2);assert.equal(patchGlisse(scratch,true),0);
 writeFileSync(path.join(scratch,'dist/index.cjs'),'unexpected changed dependency');
 assert.throws(()=>patchGlisse(scratch),/differs from pinned/,'unknown dependency content fails closed');
 writeFileSync(path.join(scratch,'package.json'),'{"version":"1.0.3"}');assert.throws(()=>patchGlisse(scratch),/changing Glisse version/);
}finally{rmSync(scratch,{recursive:true,force:true})}

const fixture=`import React from 'react';import{createRoot}from'react-dom/client';import{Glass}from'glisse';
function Fixture(){return <><div data-glisse-backdrop style={{height:950,overflow:'hidden',background:'black',font:'16px/24px system-ui',color:'white'}}>{Array.from({length:40},(_,i)=><div key={i}>玻璃背景细密文字 0123456789 abcdefghijk ABCDEFG</div>)}</div><Glass data-probe style={{position:'fixed',top:30,left:12,width:365,height:119,borderRadius:30,padding:12,boxSizing:'border-box'}}>标题 khor · 会话快照</Glass></>};createRoot(document.getElementById('root')).render(<Fixture/>);`;
const bundles={};
for(const mode of ['stock','patched']){
 // Compare sparse/resolved sampling with the SAME face mask, background and
 // clipping. Otherwise the old transparent rim has less signal by definition.
 const plugins=[{name:'isolated-optics-comparison',setup(builder){builder.onLoad({filter:/glisse\/dist\/index\.js$/},args=>{const stock=upstreamSource(readFileSync(args.path,'utf8'),'index.js');return{contents:mode==='stock'?safariSource(stock):prefilterSource(stock,'index.js'),loader:'js'};})}}];
 const result=await build({plugins,stdin:{contents:fixture,resolveDir:gui,loader:'tsx'},bundle:true,write:false,format:'iife',define:{'process.env.NODE_ENV':'"production"'}});
 bundles[mode]=result.outputFiles[0].text;
}
const browser=await webkit.launch({headless:process.env.KHOR_GLISSE_HEADFUL!=='1'}),results=[];
try{for(const dpr of [1,2,3])for(const mode of ['stock','patched']){
 const page=await browser.newPage({viewport:{width:390,height:700},deviceScaleFactor:dpr,isMobile:true,hasTouch:true}),errors=[];
 page.on('pageerror',e=>errors.push(e.message));
 await page.setContent('<html data-theme="dark" style="--lg-glass:rgba(40,40,40,.42);--lg-blur:6px"><meta name="viewport" content="width=device-width,initial-scale=1"><body style="margin:0;background:black;color:white"><div id="root"></div></body></html>');
 await page.addScriptTag({content:bundles[mode]});await page.locator('[data-probe] canvas').waitFor();await page.waitForTimeout(350);
 const measure=()=>{
  const c=document.querySelector('[data-probe] canvas'),p=c.getContext('2d').getImageData(0,0,c.width,c.height),w=p.width,h=p.height;
  const at=(x,y)=>{const i=(y*w+x)*4;return(p.data[i]+p.data[i+1]+p.data[i+2])*p.data[i+3]/(255*3)};
  let high=0,n=0,total=0;
  for(let y=Math.ceil(h*.9);y<h-2;y++)for(let x=Math.ceil(w*.2);x<Math.floor(w*.8);x++){
   high+=Math.abs(at(x-2,y)+at(x+2,y)-2*at(x,y))+Math.abs(at(x,y-2)+at(x,y+2)-2*at(x,y));total+=at(x,y);n++;
  }
  return{width:w,height:h,energy:high/n,mean:total/n};
 };
 await page.waitForTimeout(900);const initial=await page.evaluate(measure);console.log(mode,dpr,initial);await page.screenshot({path:path.join(out,`${mode}-dpr${dpr}-initial.png`)});assert(initial.mean>.1,'drawn rim must actually contain rendered background');
 // Background updates and odd-size target changes must refresh the sampled image.
 await page.evaluate(()=>{document.querySelector('[data-glisse-backdrop]').style.color='#ff4040';document.querySelector('[data-probe]').style.width='331px'});
 await page.waitForTimeout(350);const changed=await page.evaluate(measure);assert.equal(changed.width,331*dpr);assert.notEqual(changed.mean,initial.mean);
 await page.evaluate(()=>{document.querySelector('[data-glisse-backdrop]').style.color='white';document.querySelector('[data-probe]').style.width='365px'});await page.waitForTimeout(350);
 // Cross the resolved/sparse boundary on the same targets, then return.
 await page.evaluate(()=>document.querySelector('[data-probe]').style.setProperty('--lg-blur','27px'));
 await page.waitForTimeout(350);const wide=await page.evaluate(measure);assert(wide.mean>.1&&Number.isFinite(wide.energy),'wide-blur fallback keeps a rendered image');
 await page.evaluate(()=>document.querySelector('[data-probe]').style.setProperty('--lg-blur','6px'));await page.waitForTimeout(350);
 const frameTimes=await page.evaluate(async()=>{const lens=document.querySelector('[data-probe]'),times=[];let previous=performance.now();for(let i=0;i<45;i++)await new Promise(resolve=>requestAnimationFrame(now=>{times.push(now-previous);previous=now;lens.style.top=(30+i%20)+'px';resolve()}));return times.slice(5)});
 const p95=[...frameTimes].sort((a,b)=>a-b)[Math.floor(frameTimes.length*.95)];
 await page.screenshot({path:path.join(out,`${mode}-dpr${dpr}.png`)});assert.deepEqual(errors,[]);
 results.push({mode,dpr,...initial,frameP95:p95});await page.close();
}
 const stock=results.find(r=>r.mode==='stock'&&r.dpr===3),patched=results.find(r=>r.mode==='patched'&&r.dpr===3);
 assert(patched.energy<stock.energy*.55,`high-DPR grid energy must fall materially: ${JSON.stringify({stock,patched})}`);
 writeFileSync(path.join(out,'evidence.json'),JSON.stringify(results,null,2));console.log(JSON.stringify(results));
 console.log('PASS pinned ESM/CJS patch idempotence/guards, real WebKit DPR1/2/3 rim sampling, changed backgrounds and odd-size targets');
}finally{await browser.close()}
