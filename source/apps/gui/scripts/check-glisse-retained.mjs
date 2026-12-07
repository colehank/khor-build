// The actual owner gating expressions, with a mounted editable child and SDK
// lens. No terminal/file/network transports are started by this focused probe.
import assert from 'node:assert/strict';
import {readFileSync,mkdirSync} from 'node:fs';
import path from 'node:path';
import {tmpdir} from 'node:os';
import {fileURLToPath} from 'node:url';
import ts from 'typescript';
import {build} from 'esbuild';
import {chromium,webkit} from 'playwright-core';
// QUALITY_ENGINES selects the matrix (default chromium; chrome is an alias).
// KHOR_BROWSER or --webkit selects one engine for a focused run. Managed
// Playwright browsers are the default; KHOR_TEST_CHROME opts into Chrome's
// installed channel. CHROME/WEBKIT remain optional executable overrides.
const requested=process.argv.includes('--webkit')?['webkit']:(process.env.KHOR_BROWSER||process.env.QUALITY_ENGINES||'chromium').split(',');
const engines=[...new Set(requested.map(value=>value.trim().toLowerCase()).filter(Boolean).map(value=>value==='chrome'?'chromium':value))];
assert(engines.length&&engines.every(engine=>engine==='chromium'||engine==='webkit'),'Requested engines must be chromium/chrome or webkit');
const launch=engine=>({headless:true,...((engine==='webkit'?process.env.WEBKIT:process.env.CHROME)
 ?{executablePath:engine==='webkit'?process.env.WEBKIT:process.env.CHROME}
 :engine==='chromium'&&process.env.KHOR_TEST_CHROME?{channel:'chrome'}:{})});
const root=fileURLToPath(new URL('..',import.meta.url));
const out=process.env.KHOR_GLISSE_RETAINED_OUT||path.join(tmpdir(),'khor-glisse-retained');mkdirSync(out,{recursive:true});
function gate(file,accept){const ast=ts.createSourceFile(file,readFileSync(path.join(root,file),'utf8'),ts.ScriptTarget.Latest,true,ts.ScriptKind.TSX);let result;function visit(node){if(!result&&(ts.isJsxOpeningElement(node)||ts.isJsxSelfClosingElement(node))&&accept(node,ast)){const attr=node.attributes.properties.find(attr=>ts.isJsxAttribute(attr)&&attr.name.getText(ast)==='data-glisse-refraction');if(attr)result=attr.getText(ast);}ts.forEachChild(node,visit);}visit(ast);assert(result,`No retained-owner gate ${file}`);return result;}
const marked=name=>node=>node.attributes.properties.some(attr=>ts.isJsxAttribute(attr)&&attr.name.getText()===name);
const underGate=gate('src/App.tsx',marked('data-screen-under'));
const owners=[
 ['content-position',gate('src/views/SessionContent.tsx',node=>node.tagName.getText()==='section')],
 ['content-pane',gate('src/views/SessionContent.tsx',marked('data-session-content-pane'))],
 ['workspace',gate('src/views/SideWorkspace.tsx',marked('data-side-workspace'))],
 ['workspace-tree',gate('src/views/SideWorkspace.tsx',(node,ast)=>node.getText(ast).includes('className={file !== null || commit !== null'))],
 ['machine-files',gate('src/views/MachineFiles.tsx',marked('data-files-under'))],
 ['terminal',gate('src/views/DetailPane.tsx',marked('data-kept-terminal'))],
];
const elements=owners.map(([name,expression])=>`<section key='${name}' data-retained-owner='${name}' ${expression} style={{position:'relative',height:110,overflow:'auto',visibility:shown?'visible':'hidden'}}><Glass data-owner-lens='${name}' style={{width:300,height:44,borderRadius:18}}>Retained ${name}</Glass><input aria-label='${name} draft' defaultValue='kept'/><p style={{minHeight:180}}>Mounted content survives hide and restore.</p></section>`).join('\n');
const fixture=`import React,{useState}from'react';import{createRoot}from'react-dom/client';import{Glass}from'glisse';import{useEdgeSwipe}from'./src/hooks/use-edge-swipe';
function Fixture(){const[shown,setShown]=useState(true),[globalOff,setGlobalOff]=useState(false),[leaving,setLeaving]=useState(false),[host,setHost]=useState(null);const revealing=useEdgeSwipe(host,()=>{window.backCalls=(window.backCalls||0)+1});const show=shown,visible=shown,on=shown,file=shown?null:'held-file',commit=null;window.retained={toggle:()=>setShown(value=>!value),global:()=>setGlobalOff(value=>!value),leaving:()=>setLeaving(value=>!value)};
return <><div data-glisse-backdrop style={{position:'fixed',inset:0,zIndex:-2,color:'white',background:'#18202c',font:'16px/24px system-ui'}}>{Array.from({length:48},(_,i)=><p key={i}>Backdrop text {i} ABCDEF 0123456789</p>)}</div><main data-retained-global data-glisse-refraction={globalOff?'off':undefined} style={{padding:20,display:'grid',gap:8}}>${elements}<section data-under-owner ${underGate} style={{position:'relative',height:110,visibility:leaving||revealing?'visible':'hidden'}}><Glass data-under-lens style={{width:300,height:44,borderRadius:18}}>Back destination</Glass><input aria-label='under draft' defaultValue='kept'/></section><div ref={setHost} data-back-gesture-host style={{position:'fixed',left:0,top:0,width:500,height:80}}/></main></>};createRoot(document.getElementById('root')).render(<Fixture/>);`;
const built=await build({stdin:{contents:fixture,resolveDir:root,loader:'tsx'},bundle:true,write:false,format:'iife',jsx:'automatic',define:{'process.env.NODE_ENV':'"production"'}});
// Retained-owner lifecycle checks use one fixed viewport per engine; control
// desktop/touch geometry is covered by check-glisse-coverage.mjs.
for(const engine of engines){
const browser=await(engine==='webkit'?webkit:chromium).launch(launch(engine));
try{const page=await browser.newPage({viewport:{width:500,height:1000},deviceScaleFactor:2}),errors=[];page.on('pageerror',e=>{errors.push(e.message);console.error(e.message)});await page.setContent('<html data-theme="dark"><style>body{margin:0;color:white}p{margin:4px 0}</style><body><div id="root"></div></body></html>');await page.addScriptTag({content:built.outputFiles[0].text});await page.waitForFunction(()=>window.retained);
 // An evaluate(setState) only enqueues React work. Observe each committed DOM
 // state before the next transition, including in Chromium where no lens wait
 // would otherwise separate hide/show and allow React to batch them away.
 const waitForOwners=shown=>page.waitForFunction(shown=>{const owners=[...document.querySelectorAll('[data-retained-owner]')];return owners.length===6&&owners.every(owner=>owner.getAttribute('data-glisse-refraction')===(shown?null:'off')&&owner.style.visibility===(shown?'visible':'hidden'));},shown);
 const waitForGlobal=off=>page.waitForFunction(off=>{const owner=document.querySelector('[data-retained-global]');return owner&&owner.getAttribute('data-glisse-refraction')===(off?'off':null);},off);
 await waitForOwners(true);
 const owners=page.locator('[data-retained-owner]');assert.equal(await owners.count(),6);
 await page.getByRole('textbox',{name:'content-position draft',exact:true}).fill('unsaved retained draft');
 await page.evaluate(()=>{window.originalOwners=[...document.querySelectorAll('[data-retained-owner]')];window.originalInputs=originalOwners.map(owner=>owner.querySelector('input'));originalOwners[0].scrollTop=7;window.originalScroll=originalOwners[0].scrollTop;});assert((await page.evaluate(()=>originalScroll))>0,'probe has a real retained scroll position');
 const activeUndefined=()=>page.evaluate(()=>[...document.querySelectorAll('[data-retained-owner]')].every(owner=>!owner.hasAttribute('data-glisse-refraction')));
 assert(await activeUndefined(),'active owners remove their override');
 if(engine==='webkit')await page.waitForFunction(()=>[...document.querySelectorAll('[data-owner-lens]')].every(lens=>lens.querySelector('canvas')));
 await page.evaluate(()=>retained.toggle());await waitForOwners(false);assert(await owners.evaluateAll(nodes=>nodes.every(node=>node.getAttribute('data-glisse-refraction')==='off')));
 if(engine==='webkit')await page.waitForFunction(()=>!document.querySelector('[data-owner-lens] canvas'));
 await page.evaluate(()=>retained.toggle());await waitForOwners(true);assert(await activeUndefined());
 if(engine==='webkit')await page.waitForFunction(()=>[...document.querySelectorAll('[data-owner-lens]')].every(lens=>lens.querySelector('canvas')));
 assert(await page.evaluate(()=>originalOwners.every((owner,index)=>owner===document.querySelectorAll('[data-retained-owner]')[index]&&owner.querySelector('input')===originalInputs[index])),'hide/show retains actual DOM identity');
 assert.equal(await page.getByRole('textbox',{name:'content-position draft',exact:true}).inputValue(),'unsaved retained draft');assert.equal(await page.evaluate(()=>originalOwners[0].scrollTop),await page.evaluate(()=>originalScroll),'retained scroll offset survives visibility changes');
 // The App's covered destination pauses its optics, but the real edge-swipe
 // hook reveals it through both finger movement and the settling interval.
 const under=page.locator('[data-under-owner]');assert.equal(await under.getAttribute('data-glisse-refraction'),'off');
 await page.evaluate(()=>{window.underNode=document.querySelector('[data-under-owner]');window.backTouch=(type,x)=>{const event=new Event(type,{bubbles:true,cancelable:true});Object.defineProperty(event,'touches',{value:type==='touchend'?[]:[{clientX:x,clientY:30}]});document.querySelector('[data-back-gesture-host]').dispatchEvent(event)};backTouch('touchstart',5);backTouch('touchmove',85)});
 await page.waitForFunction(()=>!document.querySelector('[data-under-owner]').hasAttribute('data-glisse-refraction'));
 if(engine==='webkit')await page.waitForFunction(()=>document.querySelector('[data-under-lens] canvas'));
 await page.waitForTimeout(20);await page.evaluate(()=>backTouch('touchmove',5));
 const settling=await page.evaluate(()=>{backTouch('touchend',5);return {active:document.documentElement.hasAttribute('data-settling'),gate:document.querySelector('[data-under-owner]').getAttribute('data-glisse-refraction')}});
 assert(settling.active&&settling.gate===null,'back destination inherits through cancel settlement');
 await page.waitForFunction(()=>document.querySelector('[data-under-owner]').getAttribute('data-glisse-refraction')==='off');
 assert.equal(await page.evaluate(()=>window.backCalls||0),0,'returning to origin cancels navigation');
 if(engine==='webkit')await page.waitForFunction(()=>!document.querySelector('[data-under-lens] canvas'));
 await page.evaluate(()=>retained.leaving());await page.waitForFunction(()=>!document.querySelector('[data-under-owner]').hasAttribute('data-glisse-refraction'));
 if(engine==='webkit')await page.waitForFunction(()=>document.querySelector('[data-under-lens] canvas'));
 await page.evaluate(()=>retained.leaving());await page.waitForFunction(()=>document.querySelector('[data-under-owner]').getAttribute('data-glisse-refraction')==='off');
 assert(await page.evaluate(()=>underNode===document.querySelector('[data-under-owner]')),'back destination stays mounted');
 await page.evaluate(()=>retained.global());await waitForGlobal(true);if(engine==='webkit')await page.waitForFunction(()=>!document.querySelector('[data-owner-lens] canvas'));
 await page.evaluate(()=>retained.leaving());await page.waitForFunction(()=>!document.querySelector('[data-under-owner]').hasAttribute('data-glisse-refraction'));
 if(engine==='webkit')assert.equal(await page.locator('[data-under-lens] canvas').count(),0,'revealed back destination inherits global off');
 await page.evaluate(()=>retained.leaving());await page.waitForFunction(()=>document.querySelector('[data-under-owner]').getAttribute('data-glisse-refraction')==='off');
 await page.evaluate(()=>retained.toggle());await waitForOwners(false);
 await page.evaluate(()=>retained.toggle());await waitForOwners(true);assert(await activeUndefined(),'show must not force on over the global diagnostic override');
 if(engine==='webkit')assert.equal(await page.locator('[data-owner-lens] canvas').count(),0,'active owners inherit global off');
 await page.evaluate(()=>retained.global());await waitForGlobal(false);if(engine==='webkit')await page.waitForFunction(()=>[...document.querySelectorAll('[data-owner-lens]')].every(lens=>lens.querySelector('canvas')));
 assert.deepEqual(errors,[]);await page.screenshot({path:path.join(out,`${engine}.png`)});console.log(engine,'PASS actual retained-owner gates, back reveal/cancel/entrance, mounted DOM/input/scroll identity, SDK lens removal/restoration and inherited diagnostic off');await page.close();
}finally{await browser.close()}
}
