// Production PopupButton / FilesPane; filesystem answers are explicit Windows
// fixtures. Native list_dir compatibility is separately checked on Windows.
import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,readFileSync,rmSync,mkdirSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url)),fixture=mkdtempSync(join(gui,'.windows-browse-'));
const output=process.env.CHECK_OUT??process.env.FILE_HANDOFF_OUT??mkdtempSync(join(tmpdir(),'windows-browse-proof-'));mkdirSync(output,{recursive:true});
const root=String.raw`\\?\C:\Users\admin`,sep='\\',file='报告.txt';
writeFileSync(join(fixture,'api.ts'),`export * from '/src/api.ts?fixture-original';
export const fetchRevealHere=async()=>false;
export const fetchLs=async(machine,path)=>{
 window.browseProbe.reads.push(path);const base=${JSON.stringify(root)},sep=${JSON.stringify(sep)};
 if(!path||path===base)return {path:base,entries:[{name:'anaconda3',dir:true,size:0}],truncated:false};
 if(path===base+sep+'anaconda3')return {path,entries:[{name:${JSON.stringify(file)},dir:false,size:12}],truncated:false};
 throw Error('Invalid Windows path: '+path);
};`);
writeFileSync(join(fixture,'index.html'),`<html><div id="root"></div><script type="module" src="./main.tsx"></script></html>`);
writeFileSync(join(fixture,'main.tsx'),`import React,{useState} from 'react';import {createRoot} from 'react-dom/client';
import {PopupButton} from '../src/components/ui/popup-button';import {FilesPane} from '../src/views/FilesPane';
import '../src/styles/tokens.css';import '../src/styles/app.css';import '../src/styles/glisse-theme.css';
window.browseProbe={reads:[],files:[],choices:[]};
function App(){const [path,setPath]=useState('');return <main style={{height:'100vh',display:'flex',flexDirection:'column',padding:16}}>
<div style={{width:220,flex:'none'}}><PopupButton look="glass" label="Branch" value="main" onPick={value=>window.browseProbe.choices.push(value)} choices={[
 {value:'main',label:'main',note:'Current workspace'},
 ...Array.from({length:35},(_,index)=>({value:String(index),label:'origin/ci/foreground-directory-progress-testflight-'+index+'-long-reference-name',group:'Remote branches'}))]}/></div>
<FilesPane machine="windows" here path={path} onPath={setPath} onLanded={setPath} onFile={path=>window.browseProbe.files.push(path)} open={null} readOnly/>
</main>};createRoot(document.getElementById('root')).render(<App/>);`);
let server;const results=[];
try{
 process.env.KHOR_FACE_GATE='1';
 server=await createServer({configFile:join(gui,'scripts/quality-preview.vite.ts'),root:gui,cacheDir:join(fixture,'.vite'),clearScreen:false,logLevel:'error',
  plugins:[{name:'windows-directory-answers',enforce:'pre',load(id){if(id===join(gui,'src/api.ts'))return {code:readFileSync(join(fixture,'api.ts'),'utf8'),map:null};}}],
  optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port:23861,strictPort:true,hmr:false}});await server.listen();
 for(const [name,driver]of [['chromium',chromium],['webkit',webkit]]){
  if(process.env.ENGINE&&process.env.ENGINE!==name)continue;
  const browser=await driver.launch({headless:true,...(name==='chromium'&&process.env.PLAYWRIGHT_CHROMIUM_CHANNEL?{channel:process.env.PLAYWRIGHT_CHROMIUM_CHANNEL}:{})});
  try{for(const width of [390,1200])for(const theme of ['light','dark'])for(const scope of ['files','menu']){
   const page=await browser.newPage({viewport:{width,height:720}}),errors=[];page.setDefaultTimeout(15000);page.on('pageerror',e=>errors.push(e.message));
   try{
    await page.goto(`http://127.0.0.1:23861/${fixture.split('/').at(-1)}/index.html`);await page.evaluate(theme=>document.documentElement.dataset.theme=theme,theme);
    if(scope==='files'){await page.locator('[data-files-name=anaconda3] button').first().click();await page.waitForFunction(()=>browseProbe.reads.length>=2);
    assert.deepEqual(await page.evaluate(()=>browseProbe.reads),['',root+sep+'anaconda3'],'entering a canonical Windows directory preserves backslashes');await page.locator('[data-files-name="报告.txt"]').waitFor();
    await page.locator('[data-files-name="报告.txt"] button').first().click();assert.deepEqual(await page.evaluate(()=>browseProbe.files),[root+sep+'anaconda3'+sep+file]);
    await page.locator('[data-up]').click();await page.locator('[data-files-name=anaconda3]').waitFor();assert.equal(await page.evaluate(()=>browseProbe.reads.at(-1)),root,'Up keeps the canonical drive prefix');}
    if(scope==='menu'){await page.getByRole('button',{name:'Branch: main',exact:true}).click();const card=page.locator('[data-popup-menu]:visible');await card.waitFor();
    await page.waitForFunction(()=>document.querySelector('[data-popup-menu][data-phase=open]:not([data-morphing])'));
    const geometry=await card.evaluate(menu=>[...menu.querySelectorAll('.lg-menu-item[data-popup-option]')].map(row=>{
      const box=row.getBoundingClientRect();const texts=[...row.querySelectorAll('span.block')].map(text=>{const range=document.createRange();range.selectNodeContents(text);return range.getBoundingClientRect()});
      return {value:row.dataset.popupOption,top:box.top,bottom:box.bottom,texts:texts.map(r=>({top:r.top,bottom:r.bottom}))};
    }));
    assert.equal(geometry.length,36);for(const row of geometry)for(const text of row.texts)assert(text.top>=row.top-.5&&text.bottom<=row.bottom+.5,'wrapped label/description must stay inside its own row: '+JSON.stringify(row));
    for(let i=1;i<geometry.length;i++)assert(geometry[i].top>=geometry[i-1].bottom-.5,'long branch rows never overlap');
    const last=card.locator('[data-popup-option="34"]');await last.scrollIntoViewIfNeeded();await last.click();assert.deepEqual(await page.evaluate(()=>browseProbe.choices),['34']);}
    assert.deepEqual(errors,[]);results.push({engine:name,width,theme,scope,passed:true});await page.screenshot({path:join(output,`${name}-${width}-${theme}-${scope}.png`)});
   }catch(error){results.push({engine:name,width,theme,scope,passed:false,error:String(error.stack??error),errors});await page.screenshot({path:join(output,`${name}-${width}-${theme}-${scope}-failure.png`)}).catch(()=>{});}
   await page.close();
  }}finally{await browser.close();}
 }
 writeFileSync(join(output,'results.json'),JSON.stringify(results,null,2));console.log(JSON.stringify(results));assert(results.every(row=>row.passed),'Windows browse/menu regressions; evidence '+output);
}finally{await server?.close();rmSync(fixture,{recursive:true,force:true});}
