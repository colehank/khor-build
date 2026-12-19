// Render the actual changed JSX consumers, without starting their domain transports.
import assert from 'node:assert/strict';
import {readFileSync,mkdirSync} from 'node:fs';
import path from 'node:path';
import {tmpdir} from 'node:os';
import {fileURLToPath} from 'node:url';
import ts from 'typescript';
import {build} from 'esbuild';
import {chromium,webkit} from 'playwright-core';
// Standard invocation covers desktop AND touch for every requested engine.
// --touch / --desktop restrict that mode matrix for focused local checks.
assert(!(process.argv.includes('--touch')&&process.argv.includes('--desktop')),'Choose only one mode override');
const modes=process.argv.includes('--touch')?[true]:process.argv.includes('--desktop')?[false]:[false,true];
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
const out=process.env.KHOR_GLISSE_COVERAGE_OUT||path.join(tmpdir(),'khor-glisse-coverage');mkdirSync(out,{recursive:true});
function nodeIn(file,predicate){const source=ts.createSourceFile(file,readFileSync(path.join(root,file),'utf8'),ts.ScriptTarget.Latest,true,ts.ScriptKind.TSX);let found;function visit(node){if(!found&&predicate(node,source))found=node;ts.forEachChild(node,visit);}visit(source);assert(found,`Missing production consumer ${file}`);return found.getText(source);}
const tag=node=>ts.isJsxElement(node)?node.openingElement:node;
const marked=(node,name)=>{const open=tag(node);return (ts.isJsxOpeningElement(open)||ts.isJsxSelfClosingElement(open))&&open.attributes.properties.some(attr=>ts.isJsxAttribute(attr)&&attr.name.getText()===name);};
const units=nodeIn('src/views/QuotaLanding.tsx',node=>ts.isJsxSelfClosingElement(node)&&marked(node,'data-quota-unit-picks'));
const sample=nodeIn('src/views/JoinMachine.tsx',(node,source)=>ts.isJsxElement(node)&&node.openingElement.tagName.getText()==='GlassSurface'&&node.getText(source).includes('data-join-pick-sample'));
const badge=nodeIn('src/views/WorkspacePane.tsx',node=>ts.isJsxElement(node)&&marked(node,'data-file-rev-chip'));
const plus=nodeIn('src/views/KeyRowEntryEditor.tsx',node=>ts.isJsxSelfClosingElement(node)&&marked(node,'data-key-step-add'));
const header=nodeIn('src/components/SessionHeader.tsx',node=>ts.isJsxOpeningElement(node)&&marked(node,'data-session-header'));
const chip=nodeIn('src/views/TermFiles.tsx',node=>ts.isJsxOpeningElement(node)&&marked(node,'data-files-machine-chip'));
const source=`import React,{useState} from 'react';import{createRoot}from'react-dom/client';import{Glass,SegmentedControl as GlassSegments}from'glisse';
import{GlassSurface}from'./src/components/GlassSurface';import{Button}from'./src/components/ui/button';import{Input}from'./src/components/ui/input';import{IconPlus}from'./src/components/icons';import{emptyKeyboardStroke}from'./src/lib/term-keyboard-layout';import{KEY_ROW_LIMITS}from'./src/lib/term-key-model';import{gui}from'./src/gen/catalog';import{cn}from'./src/lib/utils';import{useCoarse}from'./src/hooks/use-coarse';
const UNIT_PICKS=['$','¥','€','£'];const markOf=unit=>unit===null||unit.trim()===''?'$':unit;
function ExampleCode(){return <svg aria-hidden viewBox='0 0 16 16'><path d='M0 0h16v16H0z'/></svg>}
function Fixture(){const coarse=useCoarse();const[unit,setUnit]=useState(''),[steps,setSteps]=useState([emptyKeyboardStroke()]),[active,setActive]=useState(0),[keyboard,setKeyboard]=useState(false),[error,setError]=useState('old'),[allComplete,setComplete]=useState(false),[hidden,setHidden]=useState(true),[picked,setPicked]=useState('');
const fill=setPicked,photos={credential:'sample-code',device:'Sample machine',qr:null},rev={author:'Author',subject:'Revision'},shortId=()=> 'abc123',barRef=undefined;
const device={id:'measurement',name:'measurement',shown:'Measurement chip'},index=0,count=hidden?0:1,busy=false,onPick=()=>{},getState=()=>({unit,steps:steps.length,active,keyboard,error,picked});window.coverage={read:getState};
return <><div data-glisse-backdrop style={{position:'fixed',inset:0,zIndex:-2,color:'white',background:'#101010',font:'16px/24px system-ui'}}>{Array.from({length:40},(_,i)=><p key={i}>Background text {i} ABCDEF 0123456789</p>)}</div><main style={{position:'relative',padding:20,display:'grid',gap:14}}>
<Input aria-label='Unit text' value={unit} onChange={event=>setUnit(event.target.value)}/>${units}
<section>${badge}</section><section>${sample}</section><button data-complete onClick={()=>setComplete(true)}>Complete step</button><section>${plus}</section>
<button data-material-toggle onClick={()=>setHidden(value=>!value)}>Toggle material visibility</button>
${header}<Glass data-probe-header-material style={{width:320,height:44,borderRadius:20}}>Header material</Glass></header>
<section style={{position:'relative',height:50}}>${chip}Measured</Button></section>
</main></>}
createRoot(document.getElementById('root')).render(<Fixture/>);`;
const built=await build({stdin:{contents:source,resolveDir:root,loader:'tsx'},bundle:true,write:false,format:'iife',jsx:'automatic',alias:{'@':path.join(root,'src')},define:{'process.env.NODE_ENV':'"production"'}});
for(const engine of engines){
 const browser=await(engine==='webkit'?webkit:chromium).launch(launch(engine));
 try{for(const touch of modes){const page=await browser.newPage({viewport:{width:touch?390:700,height:1000},deviceScaleFactor:2,hasTouch:touch,isMobile:touch});const errors=[];page.on('pageerror',e=>{errors.push(e.message);console.error(engine,e.message);});
 await page.route('http://coverage.test/**',route=>route.fulfill({contentType:'text/html',body:'<html data-theme="dark"><style>body{margin:0;color:white}.relative{position:relative}.isolate{isolation:isolate}.invisible{visibility:hidden}.absolute{position:absolute}</style><body><div id="root"></div></body></html>'}));await page.goto('http://coverage.test/');await page.addScriptTag({content:built.outputFiles[0].text});await page.waitForFunction(()=>window.coverage);
 const unit=page.getByRole('textbox',{name:'Unit text',exact:true});assert.equal(await unit.inputValue(),'','default visual selection does not fill a blank field');
 const unitGroup=page.getByRole('radiogroup');assert(await unitGroup.evaluate(el=>el.classList.contains('lg-segmented')));
 await page.waitForFunction(()=>{const group=document.querySelector('[data-quota-unit-picks]:not([aria-hidden="true"])'),thumb=group?.querySelector('.lg-segmented-thumb');return thumb&&thumb.getBoundingClientRect().width>0;});
 const painted=await unitGroup.evaluate(group=>{const thumb=group.querySelector('.lg-segmented-thumb'),surface=getComputedStyle(thumb),at=thumb.getBoundingClientRect();if(surface.backgroundColor==='rgba(0, 0, 0, 0)'||surface.opacity==='0')return[];return [...group.querySelectorAll('[role=radio]')].filter(chip=>{const box=chip.getBoundingClientRect(),centre=box.left+box.width/2;return centre>=at.left&&centre<=at.right;}).map(chip=>chip.textContent);});assert.deepEqual(painted,['$'],'the SDK paints its thumb under the displayed default shortcut');
 await unitGroup.getByRole('radio',{name:'$',exact:true}).click();assert.equal(await unit.inputValue(),'$','reselecting the default explicitly fills the editable field');
 // Refraction copies retain old attributes while painting; only the live
 // accessible radio controller expresses the current selection.
 await unit.fill('USDT');assert.equal(await unit.inputValue(),'USDT','custom units stay unrestricted');assert.equal(await unitGroup.getByRole('radio',{checked:true}).count(),0,'a custom unit does not falsely select a shortcut');await unitGroup.getByRole('radio',{name:'€',exact:true}).click();assert.equal(await unit.inputValue(),'€');
 assert(await page.locator('[data-file-rev-chip] [data-app-glass-layer]').count()===1);await page.locator('[data-join-pick-sample]').click();assert.equal(await page.evaluate(()=>coverage.read().picked),'sample-code','native QR sample owner retains its click');
 const plusButton=page.locator('[data-key-step-add]');assert(await plusButton.isDisabled());assert(await plusButton.evaluate(el=>el.hasAttribute('data-khor-action')&&!el.classList.contains('lg-glass')),'editing steps is an ordinary content action');await page.locator('[data-complete]').click();await plusButton.click();assert.deepEqual(await page.evaluate(()=>{const{steps,active,keyboard,error}=coverage.read();return{steps,active,keyboard,error}}),{steps:2,active:1,keyboard:true,error:null});
 const header=page.locator('[data-session-header]'),chip=page.locator('[data-files-machine-chip]');assert.equal(await header.getAttribute('data-glisse-refraction'),'off');assert.equal(await chip.getAttribute('data-glisse-refraction'),'off');const hiddenWidth=await chip.evaluate(el=>el.getBoundingClientRect().width);assert(hiddenWidth>0,'measurement chips retain mounted geometry');
 await page.locator('[data-material-toggle]').click();assert.equal(await header.getAttribute('data-glisse-refraction'),null);assert.equal(await chip.getAttribute('data-glisse-refraction'),null);
 if(engine==='webkit')await page.waitForFunction(()=>document.querySelector('[data-probe-header-material] canvas'));
 await page.locator('[data-material-toggle]').click();if(engine==='webkit')await page.waitForFunction(()=>!document.querySelector('[data-probe-header-material] canvas'));
 assert.deepEqual(errors,[]);await page.screenshot({path:path.join(out,`${engine}-${touch?'touch':'desktop'}.png`)});console.log(engine,touch?'touch':'desktop','PASS actual unit/default/custom selection, revision/QR backing, standalone plus semantics, hidden-lens gates with retained measurement geometry');await page.close();}}finally{await browser.close()}
}
