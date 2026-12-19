// Build only on the designated build host. The native runner owns installation,
// same-WebView surface loading and all actual navigation/gesture triggers.
import assert from 'node:assert/strict';
import {readFile,writeFile,mkdir,copyFile,realpath,readdir} from 'node:fs/promises';
import {join,dirname,resolve,relative,isAbsolute,extname} from 'node:path';
import {createRequire} from 'node:module';
import {createHash} from 'node:crypto';
import {setTimeout as delay} from 'node:timers/promises';
import {startCapture,rendererNow,safeName} from './sampler.mjs';
import {summarizeInstalledControl,installedControlActions} from './metrics.mjs';
import {controlNumericVerdict} from './control-result.mjs';
export const GLISSE_GROUPS=['sdk','styled-empty','application'];
const hash=value=>createHash('sha256').update(value).digest('hex');
const below=(root,path)=>{const rel=relative(root,path);assert(!rel.startsWith('..')&&!isAbsolute(rel),'stylesheet asset escaped compiled output');return path;};
export async function installGlisseObserver(page,observerScript,expectedHash){
 assert(observerScript&&isAbsolute(observerScript),'supply the observation-only sampler artifact');
 const observer=await readFile(observerScript,'utf8');assert.equal(hash(observer),expectedHash);
 await page.evaluate(()=>window.__khorPerformance?.stop());
 // Evaluate only our verified observer. The App's CSP, callbacks, clocks and
 // SDK state remain unchanged; production timing hooks stay disabled.
 await page.evaluate(observer);
}
export function glisseControlImplementation(control){
 // Both SDK SegmentedControl and disabled-item RadioGroup have radiogroup
 // semantics. Only the latter lacks the shared Segments spring controller.
 return control.hasAttribute('data-navigation-glass-native')?'native-navigation':control.matches('.lg-radio-group')||control.querySelector('.lg-radio')?'glisse-radio-group':control.querySelector('.lg-tab,.lg-tab-lens,.lg-segmented-thumb')?'glisse':'unknown';
}

/** appCss is an already-built CSS asset, assetRoot its dist root. No Vite,
 * Cargo, dependency installation or product bundle is triggered here. */
export async function buildGlisseSurfaces({guiRoot,appCss,assetRoot,out,geometry,coarse=false,refraction='off',theme='dark'}){
 for(const path of [guiRoot,appCss,assetRoot,out])assert(isAbsolute(path),'pass absolute build-host paths');
 assert(['light','dark'].includes(theme)&&['off','on'].includes(refraction));
 assert(geometry&&Number.isFinite(geometry.tabWidth)&&Number.isFinite(geometry.segmentedWidth)&&geometry.tabWidth>0&&geometry.segmentedWidth>0);assert(Number.isInteger(geometry.itemCount)&&Number.isInteger(geometry.segmentCount));assert(geometry.itemCount>=2&&geometry.itemCount<=6);assert(geometry.segmentCount>=2&&geometry.segmentCount<=4);
 const require=createRequire(join(guiRoot,'package.json')),sdkEntry=require.resolve('glisse'),sdkPackage=JSON.parse(await readFile(join(dirname(sdkEntry),'../package.json'),'utf8'));
 assert.equal(sdkPackage.version,'1.0.2','comparison must use the frozen Glisse version');
 const lock=JSON.parse(await readFile(join(guiRoot,'package-lock.json'),'utf8')),locked=lock.packages['node_modules/glisse'];assert.equal(locked.version,'1.0.2');assert(locked.integrity);
 await mkdir(out,{recursive:true});assert.equal((await readdir(out)).length,0,'build surfaces in a fresh output directory');
 const root=await realpath(assetRoot),cssPath=below(root,await realpath(appCss)),css=await readFile(cssPath,'utf8');await mkdir(join(out,'app-assets'),{recursive:true});
 let rewritten=css;const replacements=new Map();
 for(const match of css.matchAll(/url\(\s*(?:"([^"]+)"|'([^']+)'|([^\s)]+))\s*\)/g)){
  const url=match[1]??match[2]??match[3];if(/^(?:data:|#)/.test(url))continue;
  assert(!/^(?:https?:|\/\/)/.test(url),'fixture assets must remain offline');
  const path=decodeURIComponent(url.split(/[?#]/)[0]),source=below(root,await realpath(path.startsWith('/')?join(root,path.slice(1)):resolve(dirname(cssPath),path)));
  const bytes=await readFile(source),name=hash(bytes).slice(0,16)+extname(source);await writeFile(join(out,'app-assets',name),bytes);replacements.set(match[0],'url("./'+name+'")');
 }
 for(const [from,to]of replacements)rewritten=rewritten.replaceAll(from,to);
 await writeFile(join(out,'app-assets/app.css'),rewritten);
 const source=`
import React,{useState,useLayoutEffect} from 'react';
import {createRoot} from 'react-dom/client';
import {TabBar,SegmentedControl} from 'glisse';
import {installReadPerformance,readPerformance} from './src/lib/read-performance';
const group=document.documentElement.dataset.s5Group,styled=group==='styled-empty';
installReadPerformance();document.documentElement.dataset.glisseRefraction=${JSON.stringify(refraction)};
window.__khorGlisseSurface={schema:1,group,sdk:'1.0.2',style:styled?'compiled-khor':'sdk-only',control:'unmodified SDK'};
const geometry=${JSON.stringify(geometry)},icon=<svg width="20" height="20" viewBox="0 0 24 24" aria-hidden><circle cx="12" cy="12" r="6" fill="currentColor"/></svg>;
const items=count=>Array.from({length:count},(_,index)=>({value:String(index),label:'Item '+(index+1),icon}));
function Fixture(){
 const [tab,setTab]=useState('0'),[segment,setSegment]=useState('0');
 useLayoutEffect(()=>{readPerformance('selection.commit')},[tab,segment]);
 const controlled=(value,onValueChange)=>styled?{value,onValueChange}:{defaultValue:'0',onValueChange};
 return <main style={{padding:24,display:'grid',gap:32}}>
  <div style={{width:geometry.tabWidth,containerType:'inline-size'}}>
   <TabBar data-s5-tab data-float-nav aria-label="Comparison tabs" items={items(geometry.itemCount)} {...controlled(tab,setTab)} style={{'--lg-tab-width':
     'calc((100cqw - 2 * var(--lg-tab-inset)) / '+geometry.itemCount+')'}} className={styled?'khor-glisse-control min-w-0':undefined}/>
  </div>
  <div style={{width:geometry.segmentedWidth}}>
   <SegmentedControl data-s5-segmented data-segmented aria-label="Comparison segments" items={items(geometry.segmentCount).map(({value,label})=>({value,label}))}
    {...controlled(segment,setSegment)} size={${coarse}?'lg':'md'} className={styled?'khor-glisse-control':undefined} style={{width:'100%'}}/>
  </div>
 </main>;
}
createRoot(document.getElementById('root')).render(<Fixture/>);
`;
 const {build}=require('esbuild');
 const observer=await build({stdin:{contents:"import {installReadPerformance} from './src/lib/read-performance';installReadPerformance();",resolveDir:guiRoot,loader:'ts'},outfile:join(out,'observer-sampler.js'),bundle:true,format:'iife',platform:'browser',target:['chrome120','safari17'],write:false});
 for(const output of observer.outputFiles)await writeFile(output.path,output.contents);
 const bundle=await build({stdin:{contents:source,resolveDir:guiRoot,loader:'tsx'},outfile:join(out,'glisse-surfaces.js'),bundle:true,format:'iife',platform:'browser',target:['chrome120','safari17'],jsx:'automatic',write:false,legalComments:'eof'});
 for(const output of bundle.outputFiles)await writeFile(output.path,output.contents);
 await copyFile(join(dirname(sdkEntry),'../LICENSE'),join(out,'Glisse-LICENSE'));
 for(const group of ['sdk','styled-empty'])await writeFile(join(out,group+'.html'),'<!doctype html><html lang="en" data-theme="'+theme+'" data-s5-group="'+group+'"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">'+(group==='styled-empty'?'<link rel="stylesheet" href="./app-assets/app.css">':'')+'<style>body{margin:0;background:'+(theme==='dark'?'#171b23':'#f4f5f7')+';color:'+(theme==='dark'?'white':'#101114')+';font-family:system-ui}</style></head><body><div id="root"></div><script src="./glisse-surfaces.js"></script></body></html>');
 const manifest={schema:1,observerScript:'observer-sampler.js',observerSha256:hash(observer.outputFiles[0].contents),sdk:'1.0.2',lockIntegrity:locked.integrity,sdkEntrySha256:hash(await readFile(sdkEntry)),appCssSha256:hash(css),geometry,coarse,refraction,theme,
  groups:[{group:'sdk',html:'sdk.html',selection:'SDK defaultValue'},{group:'styled-empty',html:'styled-empty.html',selection:'controlled immediate React state'},{group:'application',html:null,selection:'actual installed application route/guard'}]};
 await writeFile(join(out,'glisse-surfaces.json'),JSON.stringify(manifest,null,2));return manifest;
}

/** verifyNativeTarget must inspect the native runner's actual connection, not
 * set a DOM flag. It returns {runtime:'WebView2'|'WKWebView',targetProof:string}.
 * The same proof is required across all three surfaces. */
export async function sampleGlisseSurface(page,{out,build,name,caseName=name,controlKind,group,selector,repetitions=30,exercise,verifyNativeTarget,manifest,observerScript,uniformObserver=false,step=(_code,work)=>work()}){
 safeName(name);safeName(caseName);assert(['tab-bar','segmented'].includes(controlKind));assert(GLISSE_GROUPS.includes(group));assert(repetitions>=30);assert(exercise&&verifyNativeTarget);assert(build?.sha&&build?.version&&build?.installer);assert.equal(manifest.sdk,'1.0.2');
 const native=await step(7,()=>verifyNativeTarget(page));assert(['WebView2','WKWebView'].includes(native.runtime)&&native.targetProof);
 let instrumentation=group==='application'?'production':'surface-bundle';
 if(uniformObserver||!await page.evaluate(()=>!!window.__khorPerformance)){
  await step(8,()=>installGlisseObserver(page,observerScript,manifest.observerSha256));instrumentation=uniformObserver?'common-observer':'observer-only';
 }
 const control=page.locator(selector).filter({visible:true}).first(),implementation=await step(9,()=>control.evaluate(glisseControlImplementation));
 const context={...await step(9,()=>control.evaluate(control=>({width:innerWidth,height:innerHeight,dpr:devicePixelRatio,theme:document.documentElement.dataset.theme,coarse:matchMedia('(pointer: coarse)').matches,reducedMotion:matchMedia('(prefers-reduced-motion: reduce)').matches,controlWidth:control.getBoundingClientRect().width,controlHeight:control.getBoundingClientRect().height,
  group:window.__khorGlisseSurface?.group??'application',sdk:window.__khorGlisseSurface?.sdk??null,refraction:document.documentElement.dataset.glisseRefraction??'default'}))),implementation};
 assert.equal(context.group,group);if(group!=='application')assert.equal(context.sdk,'1.0.2');
 const capture=await step(10,signal=>startCapture(page,{signal}));let trace,error,baselineEnd;const actions=[];
 try{await step(11,async()=>{await delay(10_000);baselineEnd=await rendererNow(page)});for(let iteration=0;iteration<repetitions;iteration++){const began=await step(12,()=>rendererNow(page),iteration);await step(12,()=>exercise(page,{iteration,selector}),iteration);await step(13,async()=>{await delay(1200);actions.push({iteration,phase:iteration===0?'first-interaction':'repeat',began,ended:await rendererNow(page)})},iteration);await step(14,()=>capture.collect(),iteration);}}
 catch(failure){error=failure;}finally{try{trace=await step(15,()=>capture.stop());}catch(failure){error??=failure;}}
 try{assert.deepEqual(await step(7,()=>verifyNativeTarget(page)),native,'the comparison escaped its native WebView target');}catch(failure){error??=failure;}
 const metrics=trace?summarizeInstalledControl(trace):null,record={schema:1,group,name,caseName,controlKind,instrumentation,build,native,context,manifest,baselineEnd,actions,inputActions:trace?installedControlActions(trace):null,metrics,scope:'actual native renderer callbacks/SDK writes; compositor video is separate',status:error?'failed':'measured'};
 try{await mkdir(out,{recursive:true});await writeFile(join(out,name+'-trace.json'),JSON.stringify(trace?{build,baselineEnd,...trace}:null,null,2));await writeFile(join(out,name+'-surface.json'),JSON.stringify(record,null,2));}catch(failure){error??=failure;}
 if(error)throw error;assert(metrics.frames.n>0&&metrics.firstFeedbackMs.n>=repetitions,'missing actual input/feedback/frame samples');return record;
}

export function compareGlisseSurfaces(records){
 assert.equal(records.length,3);for(const group of GLISSE_GROUPS)assert.equal(records.filter(record=>record.group===group).length,1,'missing/duplicate comparison group');
 const first=records[0];for(const record of records){
  assert.equal(record.caseName,first.caseName);assert.equal(record.controlKind,first.controlKind);assert.deepEqual(record.native,first.native,'compare the same installed WebView');
  assert.equal(record.instrumentation,first.instrumentation,'comparison instrumentation differs');
  for(const key of ['sha','version','installer','platform','refreshHz'])assert.equal(record.build[key],first.build[key]);
  for(const key of ['width','height','dpr','theme','coarse','reducedMotion','refraction'])assert.equal(record.context[key],first.context[key],'comparison environment differs');
  for(const key of ['sdk','lockIntegrity','sdkEntrySha256','appCssSha256'])assert.equal(record.manifest[key],first.manifest[key]);
 }
 const incompatible=records.some(record=>record.context.implementation!=='glisse'),sharedT=records.find(record=>record.group==='sdk').metrics.baselineFrameMs;
 const checks=records.map(record=>({group:record.group,implementation:record.context.implementation,geometry:{width:record.context.controlWidth,height:record.context.controlHeight},
  inputActions:record.inputActions,frames:record.metrics.frames,firstFeedbackMs:record.metrics.firstFeedbackMs,baselineFrameMs:record.metrics.baselineFrameMs,gapsOver3T:record.metrics.gapsOver3T,
  meetsNumericTarget:record.status==='measured'&&record.actions.length>=30&&controlNumericVerdict(record.metrics,record.actions.length,sharedT).passed}));
 return{schema:1,caseName:first.caseName,controlKind:first.controlKind,sharedBaselineFrameMs:sharedT,passedNumeric:!incompatible&&!first.context.reducedMotion&&checks.every(check=>check.meetsNumericTarget),status:incompatible?'different-native-navigation-implementation':first.context.reducedMotion?'reduced-motion-separate-case':'compared',build:first.build,checks,
  videoRequired:true,scope:'three groups isolate SDK, compiled styles/controlled empty state and full application; rc43 must be run as a separate three-group baseline'};
}
