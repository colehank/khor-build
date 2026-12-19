// Real import controls/SDK/input; render-work regression, not native frame proof.
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import {join,isAbsolute,basename} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
import {observeControlTheme,controlThemeSettled,stopControlTheme} from "./control-theme-contract.mjs";
const gui=fileURLToPath(new URL('..',import.meta.url)),out=process.env.IMPORT_RENDER_OUT??process.env.CHECK_OUT;
assert(out&&isAbsolute(out),'supply absolute IMPORT_RENDER_OUT');await mkdir(out,{recursive:true});
const fixture=await mkdtemp(join(gui,'.import-render-')),results=[],engines=(process.env.IMPORT_RENDER_ENGINES??'chromium,webkit').split(',');
assert(engines.every(name=>['chromium','webkit'].includes(name)));
await writeFile(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
await writeFile(join(fixture,'probe.tsx'),`
import React,{useState}from'react';import{createRoot}from'react-dom/client';
import{ImportBack,ImportBackControl,ImportMachines,ImportMachineControl,ImportAgents,ImportAgentControl,ImportSearchToggle,ImportSearchControl,ImportArrangement,ImportArrangementControl,ImportActions,ImportActionControls}from'/src/views/SessionImportControls';
import{useCommittedCallback}from'/src/hooks/use-committed-callback';import{TooltipProvider}from'/src/components/ui/tooltip';import{speaking}from'/src/gen/catalog';import{speakLang}from'/src/lang';
import'/src/styles/tokens.css';import'/src/styles/app.css';import'/src/styles/glisse-theme.css';
document.documentElement.dataset.glisseRefraction='off';document.documentElement.dataset.theme='light';speakLang('en');
const machines=['a','b'].map((key,index)=>({id:key.repeat(64),name:'fixture-'+key,shown:'Fixture '+key,me:index===0,sponsor:null,hosts:true,pinned:false,paused:false,vitals:null,seat:{left:0,top:0},roads:[],face:null}));
const agents=[{agent:'fixture-a'},{agent:'fixture-b'}];
function Group({candidate,version,language,width}){
 const memoized=candidate&&${process.env.IMPORT_RENDER_BASELINE!=='1'},[home,setHome]=useState(machines[0].id),[agent,setAgent]=useState(''),[arrange,setArrange]=useState('workspace'),[searching,setSearching]=useState(false),[eligible,setEligible]=useState(0),[batch,setBatch]=useState(false);
 const cancel=useCommittedCallback(()=>window.cancelled=version),pick=useCommittedCallback(id=>{setAgent('');setHome(id);window.machinePicked=version;}),toggle=useCommittedCallback(()=>setSearching(value=>!value)),refresh=useCommittedCallback(()=>window.refreshed={version,home}),apply=useCommittedCallback(()=>window.applied={version,home,eligible});
 const Back=memoized?ImportBackControl:ImportBack,Machines=memoized?ImportMachineControl:ImportMachines,Agents=memoized?ImportAgentControl:ImportAgents,Search=memoized?ImportSearchControl:ImportSearchToggle,Arrange=memoized?ImportArrangementControl:ImportArrangement,Actions=memoized?ImportActionControls:ImportActions;
 return <section data-import-group={candidate?'candidate':'baseline'} style={{width}}>
 <div data-import-header className="flex min-w-0 w-full flex-col gap-in py-in">
 <div className="flex min-w-0 items-center gap-in"><Back language={language} disabled={batch} onCancel={cancel}/><span className="min-w-0 flex-1">Import</span><div className="min-w-0 max-w-1/2"><Machines language={language} machines={machines} home={home} disabled={batch} onPick={pick}/></div></div>
 <div className="flex min-w-0 items-center gap-in"><div className="min-w-0 flex-1"><Agents language={language} agents={agents} agent={agent} identified={2} refreshing={false} disabled={batch} onPick={setAgent}/></div><Search language={language} searching={searching} onToggle={toggle}/></div>
 <div className="flex min-w-0 items-center justify-between gap-in"><Arrange language={language} arrange={arrange} onChange={setArrange}/><Actions language={language} refreshing={false} batch={batch} refreshDisabled={batch} canImport={eligible>0} imported={0} showCompleted={false} eligible={eligible} onRefresh={refresh} onApply={apply}/></div>
 </div><output data-arrange>{arrange}</output><button data-enable onClick={()=>setEligible(2)}>Enable synthetic choice</button><button data-batch onClick={()=>setBatch(value=>!value)}>Toggle batch</button></section>;
}
function Probe(){const[version,update]=useState(0),[language,setLanguage]=useState(speaking()),[width,resize]=useState(340);return <main style={{padding:20}}>
 <button data-update onClick={()=>update(value=>value+1)}>Unrelated owner update</button><button data-language onClick={()=>{speakLang(language==='en'?'zh':'en');setLanguage(speaking());}}>Language</button><button data-resize onClick={()=>resize(value=>value===340?380:340)}>Resize</button><button data-theme onClick={()=>document.documentElement.dataset.theme=document.documentElement.dataset.theme==='dark'?'light':'dark'}>Theme</button>
 <output data-version>{version}</output><div style={{display:'flex',gap:24}}><Group width={width} version={version} language={language}/><Group candidate width={width} version={version} language={language}/></div></main>;}
createRoot(document.getElementById('root')).render(<TooltipProvider><Probe/></TooltipProvider>);
`);
let server;
try{
 server=await createServer({root:gui,configFile:join(gui,'vite.config.ts'),cacheDir:join(fixture,'.vite'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port:0,hmr:false},logLevel:'error'});await server.listen();const port=server.httpServer.address().port;
 for(const engine of engines){
  const browser=await({chromium,webkit}[engine]).launch({headless:true}),page=await browser.newPage({viewport:{width:1100,height:760}}),result={engine,passed:false},errors=[];results.push(result);page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(error.name));let stage=1;
  try{
   await page.goto('http://127.0.0.1:'+port+'/'+basename(fixture)+'/index.html');await page.evaluate(()=>document.fonts.ready);
   await page.waitForFunction(()=>[...document.querySelectorAll('[data-import-group]')].every(group=>group.querySelector('[data-import-refresh]')?.style.getPropertyValue('--lg-rim')&&group.querySelector('.lg-tab-bar-glass')?.style.getPropertyValue('--lg-rim')));
   await page.waitForFunction(()=>!document.querySelector('[data-import-group] [inert]'));
   await page.evaluate(()=>{
    const selectors=['[data-import-header] [data-glass-circle]','[data-import-machines]','[data-import-detect]','[data-import-search-toggle]','[data-import-refresh]','[data-import-confirm]'],owners=new Map(),counts={baseline:Array(6).fill(0),candidate:Array(6).fill(0)},nodes=[];
    for(const group of document.querySelectorAll('[data-import-group]'))selectors.forEach((selector,index)=>{const node=group.querySelector(selector)?.closest('.lg-glass');if(!node)throw Error('actual import SDK field missing');owners.set(node,[group.dataset.importGroup,index]);nodes.push(node);});
    const observer=new MutationObserver(rows=>{for(const row of rows){const[key,index]=owners.get(row.target);counts[key][index]++;}});for(const node of owners.keys())observer.observe(node,{attributes:true,attributeFilter:['style','data-rim']});window.importRender={counts,nodes,observer};
   });
   stage=2;for(let index=1;index<=30;index++){await page.locator('[data-update]').click();await page.waitForFunction(value=>document.querySelector('[data-version]').textContent===String(value),index);}
   await page.waitForFunction(()=>window.importRender.counts.baseline.every(value=>value>=30));
   result.ownerCounts=await page.evaluate(()=>structuredClone(window.importRender.counts));assert(result.ownerCounts.baseline.every(value=>value>=30));assert.deepEqual(result.ownerCounts.candidate,[0,0,0,0,0,0],'unchanged import controls refitted on owner updates');
   stage=3;const candidate=page.locator('[data-import-group=candidate]');
   for(let index=0;index<30;index++){const key=index%2?'workspace':'recent';await candidate.locator('[data-segment='+key+']').first().click();await page.waitForFunction(value=>document.querySelector('[data-import-group=candidate] [data-arrange]').textContent===value,key);}
   await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));result.afterArrangement=await page.evaluate(()=>structuredClone(window.importRender.counts.candidate));assert.deepEqual(result.afterArrangement,[0,0,0,0,0,0],'arrangement changes refitted unrelated header controls');
   await page.evaluate(()=>window.importRender.observer.disconnect());
   stage=4;const confirm=candidate.locator('[data-import-confirm]');assert(await confirm.isDisabled());await candidate.locator('[data-enable]').click();await confirm.waitFor();assert(await confirm.isEnabled());await confirm.click();
   assert.deepEqual(await page.evaluate(()=>window.applied),{version:30,home:'a'.repeat(64),eligible:2},'Apply must read the latest committed eligible selection');
   await candidate.locator('[data-import-detect]').click();await page.getByRole('menuitemradio',{name:'fixture-b',exact:true}).click();assert((await candidate.locator('[data-import-detect]').innerText()).includes('fixture-b'));
   await candidate.locator('[data-import-machines]').click();await page.getByRole('menuitemradio',{name:/Fixture b/}).click();assert.equal(await page.evaluate(()=>window.machinePicked),30);assert(!(await candidate.locator('[data-import-detect]').innerText()).includes('fixture-b'),'machine change clears the old agent filter');
   await candidate.locator('[data-import-refresh]').click();assert.deepEqual(await page.evaluate(()=>window.refreshed),{version:30,home:'b'.repeat(64)},'Refresh must use the newly selected home');
   await candidate.locator('[data-batch]').click();assert(await candidate.locator('[data-import-machines]').isDisabled());assert.equal(await confirm.getAttribute('aria-busy'),'true');await candidate.locator('[data-batch]').click();
   stage=5;result.stepCode=1;const oldLabel=await candidate.locator('[data-import-refresh]').getAttribute('aria-label');await page.locator('[data-language]').click();assert.notEqual(await candidate.locator('[data-import-refresh]').getAttribute('aria-label'),oldLabel,'memo must not freeze catalog words');
   result.stepCode=2;await page.evaluate(()=>document.fonts.ready);await page.waitForFunction(()=>!document.querySelector('[data-import-group=candidate] [data-morphing]'));await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
   result.stepCode=3;await page.evaluate(observeControlTheme,{selector:'[data-import-group=candidate] .lg-tab-bar-glass',themedSelector:'[data-import-group=candidate] [data-import-confirm]'});await page.locator('button[data-theme]').click();await page.waitForFunction(controlThemeSettled);result.theme=await page.evaluate(stopControlTheme);
   result.stepCode=4;const controlWidth=await candidate.locator('[data-import-detect]').evaluate(node=>node.getBoundingClientRect().width),beforeSize=await candidate.locator('[data-import-detect]').evaluate(node=>node.style.getPropertyValue('--lg-rim'));result.controlWidthBefore=controlWidth;assert(beforeSize);await page.locator('[data-resize]').click();await page.waitForFunction(({width,rim})=>{const node=document.querySelector('[data-import-group=candidate] [data-import-detect]');return node.getBoundingClientRect().width>width&&node.style.getPropertyValue('--lg-rim')!==rim;},{width:controlWidth,rim:beforeSize});
   result.stepCode=5;const back=candidate.locator('[data-import-header] [data-glass-circle]').first();await back.hover();await page.mouse.down();await page.waitForFunction(()=>document.querySelector('[data-import-group=candidate] [data-import-header] [data-glass-circle]').hasAttribute('data-pressed'));await page.mouse.up();assert.equal(await page.evaluate(()=>window.cancelled),30);
   assert(await page.evaluate(()=>window.importRender.nodes.every(node=>node.isConnected)),'actual SDK fields were replaced');assert.deepEqual(errors,[]);result.passed=true;
  }catch(error){result.stageCode=stage;result.kindCode=error.name==='TimeoutError'?3:error.code==='ERR_ASSERTION'?1:2;result.line=Number(error.stack?.match(/check-import-controls-render-ui\.mjs:(\d+)/)?.[1]??0);result.layout=await page.evaluate(()=>{const group=document.querySelector('[data-import-group=candidate]'),detect=group?.querySelector('[data-import-detect]'),back=group?.querySelector('[data-import-header] [data-glass-circle]');return{themeCode:document.documentElement.dataset.theme==='light'?1:document.documentElement.dataset.theme==='dark'?2:0,groupWidth:group?.getBoundingClientRect().width??0,controlWidth:detect?.getBoundingClientRect().width??0,morphing:group?.querySelectorAll('[data-morphing]').length??0,pressed:!!back?.hasAttribute('data-pressed')};}).catch(()=>null);}
   finally{await page.evaluate(stopControlTheme).catch(()=>{});await page.evaluate(()=>{window.importRender?.observer.disconnect();delete window.importRender;}).catch(()=>{});await page.close();await browser.close();await writeFile(join(out,'import-controls-render.json'),JSON.stringify({scope:'real import control render lifecycle, not native performance acceptance',results}));}
 }
}finally{await server?.close();await rm(fixture,{recursive:true,force:true});}
assert.equal(results.length,engines.length);assert(results.every(row=>row.passed),'import control rendering regression');
