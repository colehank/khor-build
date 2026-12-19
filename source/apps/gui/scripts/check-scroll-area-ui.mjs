// Focused SDK/native/TanStack integration. No full app or viewport matrix.
import assert from 'node:assert/strict';
import {mkdtempSync,mkdirSync,writeFileSync,rmSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {join,basename} from 'node:path';
import {createServer} from 'vite';
import {chromium} from 'playwright-core';

const gui=fileURLToPath(new URL('..',import.meta.url));
const evidence=process.env.SCROLL_AREA_EVIDENCE;
assert(evidence,'Provide a private evidence directory');mkdirSync(evidence,{recursive:true});
const fixture=mkdtempSync(join(gui,'.scroll-area-check-'));
writeFileSync(join(fixture,'index.html'),'<html data-theme="dark"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="data:,"><div id="root"></div><script type="module" src="./probe.tsx"></script></html>');
writeFileSync(join(fixture,'probe.tsx'),`
import React,{useState} from 'react';import{createRoot}from'react-dom/client';
import{ListPane}from'/src/components/ListPane';import{SideList}from'/src/components/SideList';
import{TooltipProvider}from'/src/components/ui/tooltip';import{band,followScrollEdge}from'/src/lib/scroll-edge';
import'/src/styles/tokens.css';import'/src/styles/app.css';import'/src/styles/glisse-theme.css';
followScrollEdge();
const rows=Array.from({length:1000},(_,i)=>({id:'session-'+i,group:'',face:{art:<span>k</span>},title:'Session '+i,sub:'Latest message '+i,find:'Session '+i,menu:[],onOpen:()=>{}}));
function Probe(){const[items,setItems]=useState(rows);window.append=()=>setItems(current=>[...current,...rows.slice(0,10).map(row=>({...row,id:row.id+'-appended'}))]);
return <TooltipProvider><div className="flex h-screen flex-col"><div ref={band} data-band className="h-20 shrink-0">会话</div>
<ListPane mark="data-list" name="Sessions" pane={null} narrow={false}><SideList virtual rows={items} query="" label={()=>'最近'}/></ListPane></div></TooltipProvider>;}
createRoot(document.getElementById('root')).render(<Probe/>);
`);
let server,browser;
const results=[];
try{
 server=await createServer({configFile:join(gui,'vite.config.ts'),root:gui,cacheDir:join(fixture,'.vite'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port:24916,strictPort:true,hmr:false},logLevel:'error'});
 await server.listen();browser=await chromium.launch({channel:'chrome',headless:true});
 const page=await browser.newPage({viewport:{width:900,height:700}});const errors=[];page.on('pageerror',error=>errors.push(error.message));
 await page.goto(`http://127.0.0.1:24916/${basename(fixture)}/index.html`);
 const view=page.locator('[data-pane-body]'),proxy=page.locator('.lg-scroller');
 const top=()=>view.evaluate(node=>node.scrollTop);
 await page.locator('[data-side-row]').first().waitFor();
 assert.equal(await view.count(),1,'Refs, reading memory and virtual rows share one content viewport');
 assert.equal(await view.locator('.lg-scroll-view').count(),0,'No nested content scroller');
 assert(await page.locator('[data-band]').evaluate(node=>node.hasAttribute('data-band-sdk')),'SDK owns the header edge');
 await view.evaluate(node=>{node.scrollTop=30000;});await page.waitForTimeout(400);
 assert(await top()>29000,'The virtual list starts far from the top');
 assert(await page.locator('[data-side-row]').count()<50,'A thousand sessions stay virtual');
 const button=page.locator('[data-scroll-to-top]:not([inert],[inert] *)');await button.click();
 await page.waitForFunction(()=>document.querySelector('[data-pane-body]').scrollTop===0,{},{timeout:4000});
 assert(await page.locator('[data-side-row="session-0"]').isVisible(),'One click reaches the real first row');
 results.push('Smooth return completes across a thousand virtual rows');

 // The SDK auxiliary bar must still lead for real input on its own track.
 await proxy.hover();await page.mouse.wheel(0,600);
 await page.waitForFunction(()=>document.querySelector('[data-pane-body]').scrollTop>100);
 await page.waitForTimeout(400);
 const at=await top();assert(at>100,'The auxiliary scrollbar remains operable');
 await view.hover();await page.mouse.wheel(0,600);await page.waitForTimeout(400);assert(await top()>at+100,'Native content wheel keeps working after scrollbar input');
 results.push('Native viewport and auxiliary scrollbar both accept user input');

 await view.evaluate(node=>{node.scrollTop=30000;});await page.waitForTimeout(400);
 const point=()=>view.evaluate(node=>{const edge=node.getBoundingClientRect().top;const row=[...node.querySelectorAll('[data-side-row]')].find(row=>row.getBoundingClientRect().bottom>edge);return{id:row.dataset.sideRow,top:row.getBoundingClientRect().top-edge};});
 const before=await point();await page.evaluate(()=>window.append());await page.waitForTimeout(250);const after=await point();
 assert.equal(after.id,before.id);assert(Math.abs(after.top-before.top)<2,'Append preserves the reading row');
 await page.emulateMedia({reducedMotion:'reduce'});await button.focus();await page.keyboard.press('Enter');
 await page.waitForFunction(()=>document.querySelector('[data-pane-body]').scrollTop===0);
 assert(await view.evaluate(node=>document.activeElement===node),'Keyboard return focuses the actual reading viewport');
 results.push('Append, reduced motion and keyboard focus retain their existing owners');
 assert.deepEqual(errors,[]);await page.screenshot({path:join(evidence,'scroll-area.png')});
 console.log(results.map(result=>'PASS '+result).join('\n'));
}finally{
 await browser?.close();await server?.close();rmSync(fixture,{recursive:true,force:true});
 writeFileSync(join(evidence,'results.json'),JSON.stringify({results,scope:'One Chromium desktop fixture; production ListPane, SideList, SDK ScrollArea and TanStack. Native iPhone acceptance remains separate.'},null,2));
}
