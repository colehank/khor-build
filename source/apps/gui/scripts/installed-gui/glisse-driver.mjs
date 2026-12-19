// Called by the owned Windows installed launcher. No install/start/CDP attach,
// YAML, ordinary browser, fake backend, fake clock or navigation replacement.
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {mkdir,mkdtemp,readFile,writeFile,realpath} from 'node:fs/promises';
import {dirname,join,resolve,relative,isAbsolute,extname} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {windowsNativeTargetVerifier} from './glisse-windows-native.mjs';
import {buildGlisseSurfaces,sampleGlisseSurface,compareGlisseSurfaces,GLISSE_GROUPS} from './glisse-comparison.mjs';
import {controlState,clickExercise,exerciseSpecialInputs,openApplicationControl,closeApplicationControl,exerciseNavigationGuard} from './glisse-exercise.mjs';
import {startCapture} from './sampler.mjs';
import {sampleGlisseObserverCost} from './glisse-observer-cost.mjs';
import {glisseStages} from './glisse-stages.mjs';
import {controlFailure} from './control-result.mjs';

function inside(root,path){const value=relative(root,path);assert(!value.startsWith('..')&&!isAbsolute(value),'fixture asset escaped its output root');return path;}
const urls=css=>[...css.matchAll(/url\(\s*(?:"([^"]+)"|'([^']+)'|([^\s)]+))\s*\)/g)].map(match=>match[1]??match[2]??match[3]).filter(value=>!/^(data:|#)/.test(value));
async function installedAsset(page,session,frameId,url){
 try{const resource=await session.send('Page.getResourceContent',{frameId,url});return Buffer.from(resource.content,resource.base64Encoded?'base64':'utf8');}
 catch{
  const encoded=await page.evaluate(async url=>{const response=await fetch(url,{credentials:'omit',signal:AbortSignal.timeout(10_000)});if(!response.ok)throw Error('installed static asset unavailable');const bytes=new Uint8Array(await response.arrayBuffer());if(bytes.length>64*1024*1024)throw Error('installed static asset exceeds probe bound');let binary='';for(let offset=0;offset<bytes.length;offset+=32768)binary+=String.fromCharCode(...bytes.subarray(offset,offset+32768));return btoa(binary);},url);
  return Buffer.from(encoded,'base64');
 }
}
async function snapshotInstalledStyles(page,session,out){
 const root=resolve(out);await mkdir(root,{recursive:true});
 const original=new URL(page.url()),styles=await page.locator('link[rel=stylesheet]').evaluateAll(nodes=>nodes.map(node=>node.href));
 const own=styles.filter(value=>{const url=new URL(value);return url.origin===original.origin&&url.pathname.startsWith('/assets/')&&url.pathname.endsWith('.css');});
 assert.equal(own.length,1,'the installed main stylesheet must be uniquely identified');
 const tree=await session.send('Page.getResourceTree'),frameId=tree.frameTree.frame.id,cssUrl=own[0];
 const save=async url=>{const parsed=new URL(url);assert(parsed.origin===original.origin&&/^\/(assets|fonts|icons)\//.test(parsed.pathname),'only packaged static assets may enter the fixture');const path=inside(root,resolve(root,'.'+decodeURIComponent(parsed.pathname)));const bytes=await installedAsset(page,session,frameId,parsed.href);assert(bytes.length<=64*1024*1024);await mkdir(dirname(path),{recursive:true});await writeFile(path,bytes);return{path,bytes};};
 const css=await save(cssUrl),referenced=urls(css.bytes.toString('utf8'));assert(referenced.length<1000);
 for(const reference of new Set(referenced))await save(new URL(reference,cssUrl).href);
 return{appCss:css.path,assetRoot:root};
}
export async function serveFixtures(root){
 const mime={'.html':'text/html; charset=utf-8','.js':'text/javascript; charset=utf-8','.css':'text/css; charset=utf-8','.json':'application/json','.ttf':'font/ttf','.woff':'font/woff','.woff2':'font/woff2','.svg':'image/svg+xml','.png':'image/png'};
 const server=createServer(async(request,response)=>{try{assert(request.method==='GET');const url=new URL(request.url,'http://127.0.0.1');const path=inside(root,await realpath(resolve(root,'.'+decodeURIComponent(url.pathname))));const bytes=await readFile(path);response.writeHead(200,{'content-type':mime[extname(path)]??'application/octet-stream','cache-control':'no-store'});response.end(bytes);}catch{response.writeHead(404);response.end();}});
 const sockets=new Set();server.on('connection',socket=>{sockets.add(socket);socket.once('close',()=>sockets.delete(socket));});
 await new Promise((resolve,reject)=>server.once('error',reject).listen(0,'127.0.0.1',resolve));
 let closing;
 return{origin:'http://127.0.0.1:'+server.address().port,close(){return closing??=new Promise((resolve,reject)=>{
  const timer=setTimeout(()=>reject(Object.assign(Error('owned fixture close timed out'),{name:'TimeoutError'})),2000);
  server.close(error=>{clearTimeout(timer);error?reject(error):resolve();});
  // These are only connections accepted by this fixture server. A WebView
  // can leave an unfinished/keepalive request after a failed navigation.
  server.closeIdleConnections?.();server.closeAllConnections?.();for(const socket of sockets)socket.destroy();
 });}};
}
const errorFacts=error=>({type:['AssertionError','TimeoutError','Error'].includes(error?.name)?error.name:'Other',locations:controlFailure(error,0).locations.map(row=>row.source+':'+row.line+':'+row.column)});
export async function captureSpecials(page,{out,name,work,step=(_code,work)=>work()}){
 const capture=await step(10,signal=>startCapture(page,{signal}));let facts,error,trace;
 try{await step(16,()=>delay(10_000));facts=await step(17,work);}catch(failure){error=failure;}finally{try{trace=await step(15,()=>capture.stop());}catch(failure){error??=failure;}}
 try{await writeFile(join(out,name+'-special-trace.json'),JSON.stringify(trace??null));await writeFile(join(out,name+'-special.json'),JSON.stringify(error?{status:'failed',...errorFacts(error)}:{status:'passed',facts},null,2));}catch(failure){error??=failure;}if(error)throw error;return facts;
}

/** One concrete call from windows.mjs. resize is its existing native resize
 * callback, never setViewportSize. All gestures/proofs below are implemented. */
export async function checkInstalledGlisseGroups(page,{out,build,guiRoot,native,resize,repetitions=30,observerCost}){
 assert(resize&&isAbsolute(guiRoot)&&isAbsolute(out));assert(repetitions>=30);await mkdir(out,{recursive:true});
 const nativeEvents=[],results=[],guards=[],cleanupFailures=[],progress=await glisseStages(out);let caseCode=0,groupCode=0,verifier,fixtureServer,firstError;
 const step=(code,work,iteration=-1)=>progress.run(code,work,{caseCode,groupCode,iteration,cleanup:[15,22,23].includes(code),timeoutMs:code===1?60_000:code===6?120_000:[15,23].includes(code)?10_000:30_000});
 const go=url=>step(3,()=>page.goto(url,{timeout:30_000,waitUntil:'domcontentloaded'}));
 const fonts=()=>step(4,()=>page.evaluate(()=>document.fonts.ready));
 try{
 verifier=await step(1,()=>windowsNativeTargetVerifier(page,{...native,onDiagnostic:async event=>{
  nativeEvents.push(event);await writeFile(join(out,'glisse-native-proof.json'),JSON.stringify({schema:1,events:nativeEvents},null,2));
 }}));const work=await mkdtemp(join(out,'glisse-owned-'));
  await step(2,()=>resize(1200,740));await step(5,()=>page.locator('[data-landing-strip]').filter({visible:true}).first().waitFor());
  const stylesheet=await step(18,()=>snapshotInstalledStyles(page,verifier.session,join(work,'native-assets')));
  for(const [size,width,nav]of [['wide',1200,'[data-landing-strip]'],['narrow',430,'[data-float-nav]']]){
   await go(verifier.originalUrl);const outer=await step(2,()=>resize(width,740));await step(5,()=>page.locator(nav).filter({visible:true}).first().waitFor());
   const dimensions=await step(9,()=>page.evaluate(()=>({width:innerWidth,height:innerHeight})));assert(size==='wide'?dimensions.width>=900:dimensions.width<600,'native layout did not resize');
   for(const kind of ['main','import','new']){
    const caseName=size+'-'+kind,result={caseName,status:'unmeasured',groups:[]};results.push(result);caseCode=results.length;groupCode=0;
    try{
     await go(verifier.originalUrl);
     // Focused setup pages hide the narrow tab bar. Measure it on the
     // landing page before entering the page, while it is actually present.
     await step(5,()=>page.locator(nav).filter({visible:true}).first().waitFor());
     await fonts();
     const navigation=await step(9,()=>controlState(page,nav));
     const appSelector=await step(5,()=>openApplicationControl(page,{nav,kind}));await fonts();
     const shape=await step(9,()=>controlState(page,appSelector)),indices=shape.entries.filter(entry=>!entry.disabled&&(kind!=='main'||entry.landing&&!entry.more)).map(entry=>entry.index);assert(indices.length>=2);
     const appearance=await step(9,()=>page.evaluate(()=>({theme:document.documentElement.dataset.theme,coarse:matchMedia('(pointer: coarse)').matches,refraction:document.documentElement.dataset.glisseRefraction??'off'})));
     const surfaceRoot=join(work,caseName),manifest=await step(6,()=>buildGlisseSurfaces({guiRoot,...stylesheet,out:surfaceRoot,...appearance,geometry:{tabWidth:kind==='main'?shape.width:navigation.width,segmentedWidth:kind==='main'?200:shape.width,itemCount:kind==='main'?shape.entries.length:navigation.entries.length,segmentCount:kind==='main'?2:shape.entries.length}}));
     if(observerCost&&size==='wide'&&kind==='main')await progress.run(25,()=>sampleGlisseObserverCost(page,{...observerCost,out,build,verifyNativeTarget:verifier.verify,observerScript:join(surfaceRoot,manifest.observerScript),observerSha256:manifest.observerSha256}),{caseCode,timeoutMs:((observerCost.seconds??20)*4+60)*1000});
     fixtureServer=await step(19,()=>serveFixtures(surfaceRoot));verifier.allowFixture(fixtureServer.origin);
     const proof=await step(7,()=>verifier.verify(page));assert(proof.refreshHz!==null,'native display refresh is unavailable');
     for(const group of GLISSE_GROUPS){
      const application=group==='application';groupCode=GLISSE_GROUPS.indexOf(group)+1;let selector;
      if(application){await go(verifier.originalUrl);selector=await step(5,()=>openApplicationControl(page,{nav,kind}));}
      else{await go(fixtureServer.origin+'/'+group+'.html');selector=kind==='main'?'[data-s5-tab][role=tablist]':'[data-s5-segmented][role=radiogroup]';await step(5,()=>page.locator(selector).waitFor());}
      await fonts();
      const record=await sampleGlisseSurface(page,{out,build:{...build,...outer,refreshHz:proof.refreshHz},name:caseName+'-'+group,caseName,controlKind:kind==='main'?'tab-bar':'segmented',group,selector,manifest,repetitions,
       observerScript:join(surfaceRoot,manifest.observerScript),uniformObserver:true,step,verifyNativeTarget:verifier.verify,exercise:clickExercise({selector,indices,application,kind})});
      result.groups.push(record);
      await captureSpecials(page,{out,name:caseName+'-'+group,step,work:()=>exerciseSpecialInputs(page,{selector,indices,application,kind})});
      if(application)await step(20,()=>closeApplicationControl(page,kind));
     }
     await step(21,()=>{result.comparison=compareGlisseSurfaces(result.groups);assert(result.comparison.passedNumeric,'one or more same-target motion groups missed the numeric target')});result.status='passed-automated';
    }catch(error){firstError??=error;result.status='failed';result.error={...errorFacts(error),stage:progress.failure(error)};if(progress.aborted)throw error;await page.screenshot({path:join(out,caseName+'-failure.png'),timeout:5000}).catch(()=>{});}
    finally{if(fixtureServer)try{await step(22,()=>fixtureServer.close());}catch(error){firstError??=error;result.status='failed';(result.cleanupFailures??=[]).push(errorFacts(error));}fixtureServer=null;}
    await writeFile(join(out,'glisse-three-groups.json'),JSON.stringify({build,results,guards,videoRequired:true},null,2));
   }
   groupCode=0;await go(verifier.originalUrl);await step(5,()=>page.locator(nav).filter({visible:true}).first().waitFor());
   try{const facts=await captureSpecials(page,{out,name:size+'-real-navigation-guard',step,work:()=>exerciseNavigationGuard(page,{nav})});guards.push({size,status:'passed',facts});}
   catch(error){firstError??=error;guards.push({size,status:'failed',error:{...errorFacts(error),stage:progress.failure(error)}});if(progress.aborted)throw error;}
  }
 }catch(error){firstError??=error;}finally{
  for(const [code,cleanup]of [[22,()=>fixtureServer?.close()],[23,()=>verifier?.close()]])try{await step(code,cleanup);}catch(error){cleanupFailures.push(errorFacts(error));firstError??=error;}
  try{await writeFile(join(out,'glisse-three-groups.json'),JSON.stringify({build,results,guards,cleanupFailures,progress:progress.snapshot(),videoRequired:true},null,2));await progress.flush();}catch(error){firstError??=error;}
 }
 if(firstError)throw firstError;
 assert(results.length===6&&results.every(result=>result.status==='passed-automated')&&guards.length===2&&guards.every(guard=>guard.status==='passed'),'installed three-group motion or real navigation guard failed');
 return{passedAutomated:true,results,guards,videoRequired:true};
}
