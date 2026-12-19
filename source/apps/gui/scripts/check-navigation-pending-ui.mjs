// Real production navigation controls + App callbacks + React transition.
// Only the destination's content completion is held by an explicit promise;
// clocks, SDK selection, router callbacks and browser input are not replaced.
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,readFile,writeFile,rm} from 'node:fs/promises';
import {join,basename,isAbsolute} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
import ts from 'typescript';

const gui=fileURLToPath(new URL('..',import.meta.url)),out=process.env.NAV_PENDING_OUT??process.env.CHECK_OUT;
assert(out&&isAbsolute(out),'provide an absolute private NAV_PENDING_OUT');await mkdir(out,{recursive:true});
const engines=(process.env.NAV_PENDING_ENGINES??'chromium,webkit').split(','),widths=(process.env.NAV_PENDING_WIDTHS??'1100,430').split(',').map(Number);
assert(engines.every(engine=>['chromium','webkit'].includes(engine))&&widths.every(width=>[1100,430].includes(width)));
const app=await readFile(join(gui,'src/App.tsx'),'utf8'),ast=ts.createSourceFile('App.tsx',app,ts.ScriptTarget.Latest,true,ts.ScriptKind.TSX);
const bindings=new Map();let wideOnGo,narrowOnGo;
function visit(node){
 if(ts.isVariableDeclaration(node)&&ts.isIdentifier(node.name)&&node.initializer)bindings.set(node.name.text,node.initializer);
 if(ts.isJsxSelfClosingElement(node)){
  const expression=node.attributes.properties.find(prop=>ts.isJsxAttribute(prop)&&prop.name.getText(ast)==='onGo')?.initializer?.expression;
  if(node.tagName.getText(ast)==='LandingStrip')wideOnGo=expression;
  if(node.tagName.getText(ast)==='FloatNav')narrowOnGo=expression;
 }
 ts.forEachChild(node,visit);
}
visit(ast);const goLanding=bindings.get('goLanding');assert(goLanding&&wideOnGo&&narrowOnGo,'use the actual App route and both navigation callbacks');
const stableBindings=new Map();
for(const expression of [wideOnGo,narrowOnGo])if(ts.isIdentifier(expression)&&expression.text!=='goLanding'){
 const initializer=bindings.get(expression.text);
 assert(initializer&&ts.isCallExpression(initializer)&&initializer.expression.getText(ast)==='useCommittedCallback','a referenced navigation event must include its actual committed hook binding');
 stableBindings.set(expression.text,initializer);
}
const declarations=['const goLanding='+goLanding.getText(ast)+';',...[...stableBindings].map(([name,initializer])=>'const '+name+'='+initializer.getText(ast)+';'),'const wideOnGo='+wideOnGo.getText(ast)+';','const narrowOnGo='+narrowOnGo.getText(ast)+';'];
const callback=ts.transpileModule(declarations.join('\n'),{compilerOptions:{target:ts.ScriptTarget.ES2022}}).outputText;
const fixture=await mkdtemp(join(gui,'.navigation-pending-check-'));
await writeFile(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
await writeFile(join(fixture,'probe.tsx'),`
import React,{Suspense,startTransition,useState,useRef} from 'react';import {createRoot} from 'react-dom/client';
import {LandingStrip} from '/src/components/LandingStrip';import {FloatNav} from '/src/components/FloatNav';
import {NavigationFeedback} from '/src/lib/navigation-feedback';import {ShellNavigation} from '/src/lib/shell-navigation';
import {useCommittedCallback} from '/src/hooks/use-committed-callback';
import {readPerformance} from '/src/lib/read-performance';import {TooltipProvider} from '/src/components/ui/tooltip';
import '/src/styles/tokens.css';import '/src/styles/app.css';import '/src/styles/glisse-theme.css';
let resolved=false,release;const destination=new Promise(resolve=>release=resolve),control={guard:null,proceed:null,obsolete:null,waiting:null};
function HeldContent({route}){if(route==='devices'&&!resolved)throw destination;return <div data-actual-content={route}>Synthetic {route}</div>;}
function Barrier(){const [open,setOpen]=useState(true),[waiting,setWaiting]=useState(false);control.waiting=setWaiting;
return <aside><button data-release onClick={()=>{resolved=true;release();setOpen(false)}}>Release content</button><output data-barrier data-open={open}/>
<button data-arm-guard onClick={()=>{control.guard=proceed=>{control.proceed=proceed;setWaiting(true)}}}>Arm leave guard</button>
{waiting&&<section data-leave-guard><button data-reject onClick={()=>{control.obsolete=control.proceed;control.proceed=null;setWaiting(false)}}>Keep editing</button>
<button data-confirm onClick={()=>{const proceed=control.proceed;control.proceed=null;control.guard=null;setWaiting(false);proceed?.()}}>Confirm destination</button></section>}
<button data-late-confirm onClick={()=>control.obsolete?.()}>Deliver old approval</button></aside>;}
const seats=['sessions','devices','workspaces'].map(key=>({key,name:key,glyph:<svg width="20" height="20"><circle cx="10" cy="10" r="6"/></svg>}));
function Shell(){
 const narrow=innerWidth<600,[landing,setLanding]=useState('sessions'),[morePage,setMorePage]=useState(null),[screen,setScreen]=useState('detail'),[folded,setFolded]=useState(false),[forgot,setForgot]=useState(0);
 const [,setSwitchingTabs]=useState(false),[navigationFeedback]=useState(()=>new NavigationFeedback()),[navigation]=useState(()=>new ShellNavigation(()=>control.guard));
 const requestNavigation=run=>navigation.request(run),forgetScroll=(_key:string)=>setForgot(value=>value+1),openRow='isolated-row',seatScreen=useRef({sessions:'detail',devices:'list',workspaces:'list'});
 const listPane={expand:()=>setFolded(false),toggle:()=>setFolded(value=>!value)};
 ${callback}
 return <main data-shell-state data-actual={landing} data-screen={screen} data-folded={folded} data-forgot={forgot} style={{height:500,padding:16}}>
 {narrow?<FloatNav seats={seats} more={[]} active={morePage===null?landing:null} feedback={navigationFeedback} moreOn={false} onGo={narrowOnGo} onMore={()=>{}} onMe={()=>{}}/>:
 <LandingStrip seats={seats} more={[]} active={morePage===null?landing:null} feedback={navigationFeedback} moreOn={false} collapsed={folded} onGo={wideOnGo} onMore={()=>{}} onMe={()=>{}}/>}
 <HeldContent route={landing}/></main>;
}
createRoot(document.getElementById('root')).render(<TooltipProvider><Barrier/><Suspense fallback={<div data-unexpected-fallback/>}><Shell/></Suspense></TooltipProvider>);
`);
const results=[];let server;
try{
 server=await createServer({root:gui,server:{host:'127.0.0.1',port:0}});await server.listen();const base=server.resolvedUrls.local[0]+basename(fixture)+'/index.html';
 for(const engine of engines){const browser=await({chromium,webkit}[engine]).launch({headless:true});
  try{for(const width of widths)for(const guarded of [false,true]){
   const page=await browser.newPage({viewport:{width,height:800}}),errors=[];page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(error.name));
   const result={engine,width,guarded,passed:false,stageCode:1};results.push(result);
   const nav=width<600?'[data-float-nav]':'[data-landing-strip]',item=key=>page.locator(nav+' [role=tab]').filter({has:page.locator('[data-landing="'+key+'"]')}).first();
   const selected=key=>page.waitForFunction(({nav,key})=>{const root=document.querySelector(nav);return [...root.querySelectorAll('[role=tab]')].some(node=>node.getAttribute('aria-selected')==='true'&&node.querySelector('[data-landing="'+key+'"]'));},{nav,key});
   try{
    await page.goto(base);await item('sessions').waitFor();await item('devices').click();await selected('devices');result.stageCode=2;
    assert.equal(await page.locator('[data-shell-state]').getAttribute('data-actual'),'sessions','the actual content transition must still be held');
    assert.equal(await page.locator('[data-unexpected-fallback]').count(),0,'the existing navigation remains mounted during a transition');
    if(guarded)await page.locator('[data-arm-guard]').click();
    result.stageCode=3;await item('sessions').click();
    if(guarded){
     result.stageCode=4;await page.locator('[data-leave-guard]').waitFor();await selected('devices');
     await page.locator('[data-reject]').click();await selected('devices');
     result.stageCode=5;await item('sessions').click();await page.locator('[data-confirm]').click();
    }
    result.stageCode=6;await selected('sessions');
    const state=()=>page.locator('[data-shell-state]').evaluate(node=>({actual:node.dataset.actual,screen:node.dataset.screen,folded:node.dataset.folded,forgot:Number(node.dataset.forgot)}));
    // App deliberately opens a wide landing's list. Narrow navigation restores
    // the seat's detail; only a true repeat is allowed to reset that seat.
    const expected={actual:'sessions',screen:width<600?'detail':'list',folded:'false',forgot:0};
    const settled=()=>page.waitForFunction(expected=>{const node=document.querySelector('[data-shell-state]');return node&&node.dataset.actual===expected.actual&&node.dataset.screen===expected.screen&&node.dataset.folded===expected.folded&&Number(node.dataset.forgot)===expected.forgot;},expected);
    await settled();result.beforeRelease=await state();assert.deepEqual(result.beforeRelease,expected,'returning to old actual content is navigation, not collapse/root reset');
    result.stageCode=7;await page.locator('[data-release]').click();await page.locator('[data-barrier][data-open=false]').waitFor({state:'attached'});
    await page.evaluate(async()=>{await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);});
    result.stageCode=8;if(guarded)await page.locator('[data-late-confirm]').click();
    await selected('sessions');await settled();result.afterRelease=await state();assert.deepEqual(result.afterRelease,expected,'late content/approval cannot reclaim the newer destination');
    assert.deepEqual(errors,[]);result.passed=true;
   }catch(error){result.kind=error.name==='TimeoutError'?'timeout':error.code==='ERR_ASSERTION'?'assertion':'operation';result.locations=[...String(error.stack).matchAll(/check-navigation-pending-ui\.mjs:(\d+):(\d+)/g)].slice(0,4).map(match=>({line:Number(match[1]),column:Number(match[2])}));await page.screenshot({path:join(out,engine+'-'+width+'-'+guarded+'-failure.png')}).catch(()=>{});}
   finally{await page.close();await writeFile(join(out,'navigation-pending.json'),JSON.stringify(results,null,2));}
  }}finally{await browser.close();}
 }
}finally{await server?.close();await rm(fixture,{recursive:true,force:true});}
console.log(JSON.stringify(results));assert(results.length===engines.length*widths.length*2&&results.every(result=>result.passed),'pending navigation race failed');
