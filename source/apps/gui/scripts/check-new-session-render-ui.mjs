// Real SDK/React/input render-work regression. This is not native frame proof.
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import {join,isAbsolute,basename} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
const gui=fileURLToPath(new URL('..',import.meta.url)),out=process.env.NEW_SESSION_RENDER_OUT??process.env.CHECK_OUT;
assert(out&&isAbsolute(out),'supply absolute NEW_SESSION_RENDER_OUT');await mkdir(out,{recursive:true});
const fixture=await mkdtemp(join(gui,'.new-session-render-')),results=[],engines=(process.env.NEW_SESSION_RENDER_ENGINES??'chromium,webkit').split(',');
assert(engines.every(name=>['chromium','webkit'].includes(name)));
await writeFile(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><div id="root"></div><script type="module" src="./probe.tsx"></script>');
await writeFile(join(fixture,'probe.tsx'),`
import React,{useState} from 'react';import{createRoot}from'react-dom/client';
import{SessionCreationHeader,SessionHeaderFields,SessionNameField,SessionNameInput,SessionDirectoryField,SessionMachineField}from'/src/views/NewSessionFields';
import{PathField}from'/src/components/PathField';import{MachineField}from'/src/components/MachineField';
import{speaking}from'/src/gen/catalog';import{speakLang}from'/src/lang';import{useCommittedCallback}from'/src/hooks/use-committed-callback';import{TooltipProvider}from'/src/components/ui/tooltip';
import'/src/styles/tokens.css';import'/src/styles/app.css';import'/src/styles/glisse-theme.css';
document.documentElement.dataset.glisseRefraction='off';speakLang('en');
const devices=[{id:'a'.repeat(64),name:'fixture',shown:'Fixture',me:true,sponsor:null,hosts:true,pinned:false,paused:false,vitals:null,seat:{left:0,top:0},roads:[],face:null}];
function Group({candidate,version,translated,width}){
 const memoized=candidate&&${process.env.NEW_SESSION_RENDER_BASELINE!=='1'};
 const[name,setName]=useState(''),[dir,setDir]=useState('/fixture'),[terminal,setTerminal]=useState(false),[machine,setMachine]=useState('fixture');
 const submit=useCommittedCallback(()=>window.submitted=version),cancel=useCommittedCallback(()=>window.cancelled=version),
  pickForm=useCommittedCallback(form=>setTerminal(form==='terminal')),changeDir=useCommittedCallback(setDir),pickMachine=useCommittedCallback(setMachine),intent=useCommittedCallback(()=>{});
 const Header=memoized?SessionCreationHeader:SessionHeaderFields,Name=memoized?SessionNameField:SessionNameInput,Directory=memoized?SessionDirectoryField:PathField,Machine=memoized?SessionMachineField:MachineField;
 return <section data-render-group={candidate?'candidate':'baseline'} style={{width,display:'flex',flexDirection:'column',gap:12}}>
 <Header terminal={terminal} opening={false} title={translated?'Translated creation':'Creation'} backLabel="Back" kindLabel="Form" terminalLabel="Terminal" chatLabel="GUI" onCancel={cancel} onFormChange={pickForm} onIntent={intent}/>
 <Name value={name} disabled={false} placeholder={translated?'Translated name':'Name'} onValueChange={setName} onSubmit={submit}/>
 <Directory {...(memoized?{language:speaking()}:{})} data-render-directory machine={machine} value={dir} onValueChange={changeDir} onSubmit={submit}/>
 <div data-render-machine><Machine {...(memoized?{language:speaking()}:{})} devices={devices} value={machine} onPick={pickMachine}/></div>
 <output data-render-selection>{terminal?'terminal':'gui'}</output></section>;
}
function Probe(){const[version,change]=useState(0),[translated,translate]=useState(false),[width,resize]=useState(320);return <main style={{padding:20}}>
 <button data-update onClick={()=>change(n=>n+1)}>Unrelated owner update</button><button data-translate onClick={()=>{speakLang(translated?'en':'zh');translate(on=>!on)}}>Translate</button>
 <button data-resize onClick={()=>resize(w=>w===320?360:320)}>Resize</button><button data-theme onClick={()=>document.documentElement.dataset.theme=document.documentElement.dataset.theme==='dark'?'light':'dark'}>Theme</button>
 <output data-owner-version>{version}</output><div style={{display:'flex',gap:24,width:width*2+24}}><Group width={width} version={version} translated={translated}/><Group candidate width={width} version={version} translated={translated}/></div></main>}
createRoot(document.getElementById('root')).render(<TooltipProvider><Probe/></TooltipProvider>);
`);
let server;
try{
 server=await createServer({root:gui,configFile:join(gui,'vite.config.ts'),cacheDir:join(fixture,'.vite'),optimizeDeps:{entries:[join(fixture,'index.html')]},server:{host:'127.0.0.1',port:0,hmr:false},logLevel:'error'});await server.listen();const port=server.httpServer.address().port;
 for(const engine of engines){
  const browser=await({chromium,webkit}[engine]).launch({headless:true});const page=await browser.newPage({viewport:{width:1000,height:760}});page.setDefaultTimeout(12000);
  const result={engine,passed:false},errors=[];let lsReplies=0,allDirectories;const directoriesReady=new Promise(resolve=>{allDirectories=resolve;});results.push(result);page.on('pageerror',error=>errors.push(error.name));let stage=1;
  try{
   await page.route('http://127.0.0.1:'+port+'/**',async route=>{
    if(route.request().method()==='OPTIONS'){await route.fulfill({status:204,headers:{'access-control-allow-origin':'*','access-control-allow-methods':'POST, OPTIONS','access-control-allow-headers':'content-type'}});return;}
    if(route.request().method()!=='POST'){await route.continue();return;}
    assert.equal(new URL(route.request().url()).pathname,'/ls','field regression only permits its own synthetic directory reads');
    await route.fulfill({contentType:'application/json',headers:{'access-control-allow-origin':'*'},body:JSON.stringify({path:'/fixture',entries:[],truncated:false})});if(++lsReplies>=4)allDirectories();
   });
   await page.goto('http://localhost:'+port+'/'+basename(fixture)+'/index.html?bridge='+port);
   await page.evaluate(()=>document.fonts.ready);let directoryTimer;try{await Promise.race([directoriesReady,new Promise((_,reject)=>{directoryTimer=setTimeout(()=>reject(Error('synthetic directory reads did not settle')),12000)})]);}finally{clearTimeout(directoryTimer);}
   await page.waitForFunction(()=>[...document.querySelectorAll('[data-render-group]')].every(group=>group.querySelector('.lg-input')?.style.getPropertyValue('--lg-rim')&&group.querySelector('.lg-tab-bar-glass')?.style.getPropertyValue('--lg-rim')));
   // Let the real first-lift rehearsals finish before counting owner updates.
   await page.waitForFunction(()=>!document.querySelector('[data-render-group] [inert]'));
   await page.evaluate(()=>{
    const targets=new Map(),counts={baseline:[0,0,0,0],candidate:[0,0,0,0]},nodes=[];
    for(const group of document.querySelectorAll('[data-render-group]')){
     const selected=[group.querySelector('.lg-tab-bar-glass'),group.querySelector('[data-new-session-name]').closest('.lg-input'),group.querySelector('[data-render-directory]').closest('.lg-input'),group.querySelector('[data-render-machine] .lg-input')];
     selected.forEach((node,index)=>{if(!node)throw Error('missing real SDK field');targets.set(node,[group.dataset.renderGroup,index]);nodes.push(node);});
    }
    const observer=new MutationObserver(rows=>{for(const row of rows){const[key,index]=targets.get(row.target);counts[key][index]++;}});
    for(const node of targets.keys())observer.observe(node,{attributes:true,attributeFilter:['style','data-rim']});
    window.newSessionRender={counts,observer,nodes};
   });
   stage=2;
   for(let index=1;index<=30;index++){await page.locator('[data-update]').click();await page.locator('[data-owner-version]').filter({hasText:String(index)}).waitFor();}
   await page.waitForFunction(()=>window.newSessionRender.counts.baseline.every(count=>count>=30));
   const counts=await page.evaluate(()=>structuredClone(window.newSessionRender.counts));result.counts=counts;
   assert(counts.baseline.every(count=>count>=30),'the raw SDK controls must demonstrate the same owner-render cost');
   assert.deepEqual(counts.candidate,[0,0,0,0],'unrelated discovery/owner updates refitted unchanged creation controls');
   stage=3;const candidate=page.locator('[data-render-group=candidate]');
   await candidate.locator('[data-new-session-name]').fill('Synthetic name');await candidate.locator('[data-new-session-name]').press('Enter');
   assert.equal(await page.evaluate(()=>window.submitted),30,'Enter must use the latest committed creation owner');
   await candidate.locator('[data-segment=terminal]').first().click();await candidate.locator('[data-render-selection]').filter({hasText:'terminal'}).waitFor();
   await candidate.locator('[data-segment=gui]').first().click();await candidate.locator('[data-render-selection]').filter({hasText:'gui'}).waitFor();
   assert.equal(await candidate.locator('[data-new-session-name]').inputValue(),'Synthetic name');
   stage=4;const machineLabel=await candidate.locator('[data-render-machine] input').getAttribute('aria-label'),pathPlaceholder=await candidate.locator('[data-render-directory]').getAttribute('placeholder');await page.locator('[data-translate]').click();await candidate.locator('[data-new-session-header]').getByText('Translated creation',{exact:true}).waitFor();
   assert.equal(await candidate.locator('[data-new-session-name]').getAttribute('placeholder'),'Translated name','memoization must not capture the old catalog');
   assert.notEqual(await candidate.locator('[data-render-machine] input').getAttribute('aria-label'),machineLabel,'machine labels inside a memoized field must follow the catalog');assert.notEqual(await candidate.locator('[data-render-directory]').getAttribute('placeholder'),pathPlaceholder,'path labels inside a memoized field must follow the catalog');
   const rim=()=>candidate.locator('[data-new-session-name]').evaluate(node=>node.closest('.lg-input').style.getPropertyValue('--lg-rim'));
   const oldWidth=await candidate.locator('[data-new-session-name]').evaluate(node=>node.closest('.lg-input').getBoundingClientRect().width),beforeSize=await rim();assert(beforeSize);await page.locator('[data-resize]').click();
   await page.waitForFunction(({width,rim})=>{const node=document.querySelector('[data-render-group=candidate] [data-new-session-name]').closest('.lg-input');return node.getBoundingClientRect().width>width&&node.style.getPropertyValue('--lg-rim')!==rim;},{width:oldWidth,rim:beforeSize});
   const beforeTheme=await rim();await page.locator('[data-theme]').click();await page.waitForFunction(previous=>document.querySelector('[data-render-group=candidate] [data-new-session-name]').closest('.lg-input').style.getPropertyValue('--lg-rim')!==previous,beforeTheme);
   stage=5;const back=candidate.getByRole('button',{name:'Back',exact:true});await back.hover();await page.mouse.down();await candidate.locator('[data-glass-circle][data-pressed]').waitFor();await page.mouse.up();
   assert.equal(await page.evaluate(()=>window.cancelled),30,'Back must use the latest committed cancellation owner');
   assert(await page.evaluate(()=>window.newSessionRender.nodes.every(node=>node.isConnected)),'owner updates must retain the actual SDK fields');
   assert.deepEqual(errors,[]);result.passed=true;
  }catch(error){result.stageCode=stage;result.kindCode=error.name==='TimeoutError'?3:error.code==='ERR_ASSERTION'?1:2;}
  finally{await page.evaluate(()=>{window.newSessionRender?.observer.disconnect();delete window.newSessionRender;}).catch(()=>{});await page.close();await browser.close();await writeFile(join(out,'new-session-render.json'),JSON.stringify({scope:'real SDK owner-render regression; not native performance acceptance',results}));}
 }
}finally{await server?.close();await rm(fixture,{recursive:true,force:true});}
assert.equal(results.length,engines.length);assert(results.every(result=>result.passed),'new session control rendering regression');
