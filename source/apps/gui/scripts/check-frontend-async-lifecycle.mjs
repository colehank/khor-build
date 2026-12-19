// Real production modules/components with controlled transport and hook scheduling.
// No backend, account credentials, DOM, native host or wall-clock sleeps are used.
// This does not establish browser/native rendering or same-timestamp source order.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {build} from 'esbuild';

const root=fileURLToPath(new URL('..',import.meta.url));
const results=[];
let serial=0;
const deferred=()=>{let resolve,reject;const promise=new Promise((yes,no)=>{resolve=yes;reject=no;});return {promise,resolve,reject};};
const same=(a,b)=>a&&b&&a.length===b.length&&a.every((value,index)=>Object.is(value,b[index]));
const globals=['window','document','navigator','location','fetch','CustomEvent','__asyncHooks','__asyncTransport'];
const saved=new Map(globals.map(name=>[name,Object.getOwnPropertyDescriptor(globalThis,name)]));
const put=(name,value)=>Object.defineProperty(globalThis,name,{configurable:true,writable:true,value});
const words=`export const speaking=()=>'en';const count=value=>String(value);export const gui=new Proxy({import_identified_count:count,import_selected_count:count,import_completed_count:count},{get:(target,key)=>target[key]??String(key)});export const msg=new Proxy({},{get:(_,key)=>value=>String(key)+String(value)});`;
const api=`export const khorAgent=(...args)=>globalThis.__asyncTransport.khorAgent(...args);
export const fetchDevices=(...args)=>globalThis.__asyncTransport.fetchDevices(...args);
export const importSubscription=(...args)=>globalThis.__asyncTransport.importSubscription(...args);
export const renameAccount=(...args)=>globalThis.__asyncTransport.renameAccount(...args);
export const agentFleet=(...args)=>globalThis.__asyncTransport.agentFleet(...args);
export const sessionImport=(...args)=>globalThis.__asyncTransport.sessionImport(...args);
export const openLink=async()=>{};export const said=error=>error instanceof Error?error.message:String(error);`;
const react=`export const useState=(...a)=>globalThis.__asyncHooks.state(...a);
export const useRef=(...a)=>globalThis.__asyncHooks.ref(...a);
export const memo=component=>typeof component==="function"?{renderFixture:component}:component;
export const useLayoutEffect=(run,deps)=>globalThis.__asyncHooks.effect(run,deps,true);
export const useEffect=(...a)=>globalThis.__asyncHooks.effect(...a);
export const useCallback=(...a)=>globalThis.__asyncHooks.memo(...a);
export const useMemo=(run,deps)=>globalThis.__asyncHooks.memoValue(run,deps);
export const useContext=()=>null;export const useId=()=>"synthetic-id";`;
// Only expand memoized presentational functions so controls such as Refresh
// still exercise the production callback. Real React memoization is checked
// in the dual-engine control tests.
const jsx=`export const Fragment="Fragment";export const jsx=(type,props,key)=>type?.renderFixture?type.renderFixture(props??{}):({type,props:props??{},key});export const jsxs=jsx;`;
const exportsFor=names=>names.split(' ').map(name=>`export const ${name}=${JSON.stringify(name)};`).join('\n');
const stubs={
  react,'react/jsx-runtime':jsx,'@/api':api,'@/gen/catalog':words,
  '@/components/ui/choice-field':exportsFor('ChoiceField'),
  '@/components/ui/input':exportsFor('Input SearchField'),
  '@/components/ui/select':exportsFor('Select'),
  '@/components/ui/button':exportsFor('Button'),
  '@/components/ui/popup-button':exportsFor('PopupButton'),
  '@/components/ui/dialog':exportsFor('Dialog TaskOverlay TaskActions DialogHeader DialogTitle'),
  '@/components/ui/checkbox':exportsFor('Checkbox'),
  '@/components/ui/action-menu':exportsFor('ActionMenu'),
  '@/components/ui/segmented-control':exportsFor('SegmentedControl'),
  '@/components/Avatar':exportsFor('MachineAvatar'),
  './AccountUsageSetup':exportsFor('AccountUsageSetup'),
  './SubscriptionImport':exportsFor('SubscriptionImport'),
  '@/lib/focused-page':'export const useFocusedPage=()=>{};',
  '@/components/ImportPicker':'export const importMachineAway=()=>null;',
  '@/components/ListPane':exportsFor('ListPane'),
  '@/components/SideHead':exportsFor('SideSeat'),
  '@/components/SideList':exportsFor('SideList'),
  '@/components/SessionFace':exportsFor('MachineFace')+'export const sessionKind=()=>"observe";',
  '@/components/Glass':exportsFor('GlassCircle'),
  '@/components/HeaderIdentity':exportsFor('HeaderTitle'),
  '@/components/BrandIcons':'export const sessionMark=()=>"SyntheticGlyph";',
  '@/components/icons':exportsFor('IconBack IconCheck IconClose IconFiles IconHistory IconSearch IconReload IconChevronDown'),
  '@/hooks/use-list-reading':'export const ListReadingContext={};',
  '@/lib/acp-session':'export const agentPresentation=id=>({name:id});',
  '@/lib/session-import-preview':'export const openImportPreview=async()=>{throw Error("Unexpected preview");};export const readImportMessage=async()=>{throw Error("Unexpected excerpt");};',
  '@/lib/session-import-intent':'export const claimImportIntent=async()=>{throw Error("Unexpected admission");};export const settleImportIntent=async()=>{};',
  '@/words':'export const ago=value=>String(value);',
};
async function bundle(entry,boundaries=stubs){
  const output=await build({absWorkingDir:root,entryPoints:[entry],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent',alias:{'@':root+'/src'},external:['@tauri-apps/*'],plugins:[{name:'async-lifecycle-boundaries',setup(builder){
    builder.onResolve({filter:/.*/},args=>Object.hasOwn(boundaries,args.path)?{path:args.path,namespace:'async-fixture'}:undefined);
    builder.onLoad({filter:/.*/,namespace:'async-fixture'},args=>({contents:boundaries[args.path],loader:'js'}));
  }}]});
  return output.outputFiles[0].text;
}
const importCode=code=>import('data:text/javascript;base64,'+Buffer.from(code).toString('base64')+'#'+(++serial));
let accountModule,sidebarModule,jobModule,apiCode;
const account=async()=>accountModule??=(await importCode(await bundle('src/views/PiAccount.tsx')));
const sidebar=async()=>sidebarModule??=(await importCode(await bundle('src/views/SessionImportSidebar.tsx')));
const jobs=async()=>jobModule??=(await importCode(await bundle('src/lib/pi-accounts.ts')));
async function check(group,name,run){
  try{await run();results.push({group,name,pass:true});}
  catch(error){results.push({group,name,pass:false,error:String(error?.stack??error).replace(/data:text\/javascript;base64,[A-Za-z0-9+/=]+(?:#[0-9]+)?/g,'[production bundle]')});}
}
function environment(){
  const window=new EventTarget();
  Object.assign(window,{location:{search:'',href:'https://synthetic.invalid/'},history:{replaceState(){}},localStorage:{getItem:()=>null,setItem(){}}});
  put('window',window);put('location',window.location);put('navigator',{platform:'Synthetic',userAgent:'Synthetic',maxTouchPoints:0});
  put('document',{hidden:false});
  put('CustomEvent',class extends Event{constructor(type,options){super(type);this.detail=options?.detail;}});
  return window;
}
function hooks(component,props){
  let slots=[],cursor=0,pending=[],dirty=false,tree,unmounted=false,lateSets=0;
  const runtime={
    state(initial){const index=cursor++;slots[index]??={value:typeof initial==='function'?initial():initial};return [slots[index].value,next=>{if(unmounted){lateSets++;return;}const value=typeof next==='function'?next(slots[index].value):next;if(!Object.is(slots[index].value,value)){slots[index].value=value;dirty=true;}}];},
    ref(initial){return slots[cursor++]??={current:initial};},
    effect(run,deps,layout=false){const index=cursor++;if(!same(slots[index]?.deps,deps))pending.push({index,run,deps,layout});},
    memo(run,deps){const index=cursor++;if(!same(slots[index]?.deps,deps))slots[index]={run,deps};return slots[index].run;},
    memoValue(run,deps){const index=cursor++;if(!same(slots[index]?.deps,deps))slots[index]={value:run(),deps};return slots[index].value;},
  };
  const render=()=>{put('__asyncHooks',runtime);let turns=0;do{assert(turns++<30,'hook updates did not settle');dirty=false;cursor=0;tree=component(props);const effects=pending.sort((a,b)=>Number(b.layout)-Number(a.layout));pending=[];for(const effect of effects){slots[effect.index]?.cleanup?.();slots[effect.index]={deps:effect.deps,cleanup:effect.run()};}}while(dirty);return tree;};
  const flush=async()=>{for(let i=0;i<32;i++){await Promise.resolve();if(dirty&&!unmounted)render();}};
  const find=predicate=>{const seen=new Set();function walk(value){if(!value||typeof value!=='object'||seen.has(value))return;seen.add(value);if(predicate(value))return value;for(const nested of Object.values(value)){const found=walk(nested);if(found)return found;}}return walk(tree);};
  const node=attribute=>{const found=find(value=>value.props&&Object.hasOwn(value.props,attribute));assert(found,'Missing production control '+attribute);return found;};
  const unmount=()=>{if(unmounted)return;unmounted=true;for(const slot of slots)slot?.cleanup?.();};
  render();return {render,flush,node,find,unmount,lateSets:()=>lateSets};
}

try{
  for(const scenario of ['getter-no-key','getItem-no-key','getter-link','setItem-link','restricted-history'])await check('storage',scenario,async()=>{
    const window=environment(),linked=scenario.endsWith('link')||scenario==='restricted-history';
    window.location.search=linked?'?k=synthetic-link-key&other=kept':'?other=kept';window.location.href='https://synthetic.invalid/'+window.location.search;
    let cleaned,authorization;
    window.history.replaceState=(_state,_title,url)=>{if(scenario==='restricted-history')throw Error('Synthetic history refusal');cleaned=url;};
    const storage={getItem:()=>null,setItem(){}};
    if(scenario==='getItem-no-key')storage.getItem=()=>{throw new DOMException('Synthetic storage refusal','SecurityError');};
    if(scenario==='setItem-link')storage.setItem=()=>{throw new DOMException('Synthetic storage full','QuotaExceededError');};
    if(scenario.startsWith('getter'))Object.defineProperty(window,'localStorage',{get(){throw new DOMException('Synthetic storage getter refusal','SecurityError');}});
    else window.localStorage=storage;
    put('fetch',async(_url,init)=>{authorization=init.headers.authorization;return Response.json([]);});
    apiCode??=await bundle('src/api.ts',{
      '@/lib/backend-context':'export const hasNativeBackend=()=>false;export const hasAppUpdates=()=>false;',
      './gen/catalog':words,
      './lib/native-menu-queue':'export const nativeMenuQueue=()=>{};',
      './lib/native-events':'export const listenNativeEvent=()=>()=>{};export const setWindowEventInvoker=()=>{};',
      './lib/other-windows':'export const CONFIG_TOLD="config",LOCK_TOLD="lock";export const tellOthers=()=>{};',
      './lib/term-size-hint':'export const termSizeHint=()=>{};',
    });
    const production=await importCode(apiCode);await production.fetchTabs('page');
    assert.equal(authorization,linked?'Bearer synthetic-link-key':undefined);
    if(linked&&scenario!=='restricted-history'){assert.equal(new URL(cleaned).searchParams.get('k'),null);assert.equal(new URL(cleaned).searchParams.get('other'),'kept');}
  });

  await check('cancellation','already-aborted job cannot start',async()=>{
    environment();const calls=[];put('__asyncTransport',{khorAgent:async(...args)=>{calls.push(args);return {data:{job:'synthetic-job'}};}});
    const {piJob}=await jobs(),controller=new AbortController();controller.abort();
    await assert.rejects(piJob('source',{operation:'login'},controller.signal),error=>error?.name==='AbortError');assert.equal(calls.length,0);
  });
  await check('cancellation','late start acknowledgement is cancelled without polling',async()=>{
    environment();const start=deferred(),calls=[];
    put('__asyncTransport',{khorAgent:async(_command,_home,payload)=>{calls.push(payload.operation);return {data:payload.operation==='login'?await start.promise:{status:'cancelled'}};}});
    const {piJob}=await jobs(),controller=new AbortController();const outcome=piJob('source',{operation:'login'},controller.signal).then(()=>({done:true}),error=>({error}));
    controller.abort();start.resolve({job:'synthetic-job'});const result=await outcome;
    assert.equal(result.error?.name,'AbortError');assert.deepEqual(calls,['login','cancel']);
  });
  for(const status of ['done','running'])await check('cancellation','aborted in-flight poll rejects '+status+' without progress',async()=>{
    environment();const poll=deferred(),calls=[],progress=[];
    put('__asyncTransport',{khorAgent:async(_command,_home,payload)=>{calls.push(payload.operation);return {data:payload.operation==='login'?{job:'synthetic-job'}:payload.operation==='poll'?await poll.promise:{status:'cancelled'}};}});
    const {piJob}=await jobs(),controller=new AbortController();const outcome=piJob('source',{operation:'login'},controller.signal,state=>progress.push(state)).then(()=>({done:true}),error=>({error}));
    for(let i=0;i<12;i++)await Promise.resolve();assert(calls.includes('poll'));controller.abort();poll.resolve({status});
    const result=await outcome;assert.equal(result.error?.name,'AbortError');assert.equal(progress.length,0);
  });

  const savedAccount={id:'saved-account',home:'source',name:'Synthetic account',provider:'deepseek',configured:true,default_model:'synthetic-model',auth_type:'api_key'};
  const devices=[{id:'source',me:true,hosts:true,sponsor:null,shown:'Synthetic source',name:'Synthetic source',face:null,vitals:null}];
  async function accountFixture({poll,read,usage,existing=false,doneInfo=true}={}){
    environment();const calls=[],connected=[],done=[];
    put('__asyncTransport',{
      fetchDevices:async()=>devices,
      khorAgent:async(command,home,payload={})=>{
        calls.push({command,home,operation:payload.operation,account:payload.account});
        if(command==='catalog')return {data:[{id:'deepseek',name:'Synthetic provider',chat:true,methods:[{id:'api_key',label:'Synthetic key'}]}]};
        if(command==='read')return read?await read():{accounts:[savedAccount]};
        if(payload.operation==='login')return {data:{job:'synthetic-job'}};
        if(payload.operation==='poll')return {data:poll?await poll():{status:'done',account:savedAccount.id,...(doneInfo?{accountInfo:savedAccount}:{})}};
        if(payload.operation==='usage_configure')return {data:usage?await usage():{accountInfo:savedAccount}};
        if(payload.operation==='default')return {data:{accountInfo:savedAccount}};
        if(payload.operation==='cancel')return {data:{status:'cancelled'}};
        throw Error('Unexpected account operation '+payload.operation);
      },
    });
    const {PiAccountForm}=await account();
    const f=hooks(PiAccountForm,{allowUsage:true,...(existing?{account:savedAccount}:{draft:{id:'draft',home:'source',provider:'deepseek',providerName:'Synthetic provider',name:'Synthetic account',baseUrl:'',authType:'api_key',wantModel:true,wantUsage:true,reuseKey:false,usageSource:'key',queryKey:'synthetic-query-key',subscription:null}}),onCancel:()=>{},onConnected:value=>connected.push(value.id),onDone:(_view,id)=>done.push(id)});
    await f.flush();return {...f,calls,connected,done};
  }
  await check('account','cancelled login poll cannot configure usage',async()=>{
    const poll=deferred();const f=await accountFixture({poll:()=>poll.promise});
    try{f.node('data-pi-connect').props.onClick();await f.flush();assert(f.calls.some(call=>call.operation==='poll'));f.unmount();poll.resolve({status:'done',account:savedAccount.id,accountInfo:savedAccount});await f.flush();assert.equal(f.calls.filter(call=>call.operation==='usage_configure').length,0);assert.deepEqual(f.done,[]);assert.deepEqual(f.connected,[]);}
    finally{f.unmount();}
  });
  await check('account','cancelled account read cannot configure usage',async()=>{
    const read=deferred();const f=await accountFixture({doneInfo:false,read:()=>read.promise});
    try{f.node('data-pi-connect').props.onClick();await f.flush();assert(f.calls.some(call=>call.command==='read'));f.unmount();read.resolve({accounts:[savedAccount]});await f.flush();assert.equal(f.calls.filter(call=>call.operation==='usage_configure').length,0);assert.deepEqual(f.connected,[]);assert.deepEqual(f.done,[]);}
    finally{f.unmount();}
  });
  await check('account','confirmed login identity survives capability failure and retry',async()=>{
    let attempts=0;const f=await accountFixture({usage:async()=>{if(++attempts===1)throw Error('Synthetic usage refusal');return {accountInfo:savedAccount};}});
    try{f.node('data-pi-connect').props.onClick();await f.flush();assert(f.connected.includes(savedAccount.id));assert.equal(f.calls.filter(call=>call.operation==='login').length,1);f.node('data-pi-connect').props.onClick();await f.flush();assert.equal(f.calls.filter(call=>call.operation==='login').length,1);assert.deepEqual(f.calls.filter(call=>call.operation==='usage_configure').map(call=>call.account),[savedAccount.id,savedAccount.id]);}
    finally{f.unmount();}
  });
  await check('account','late finish read cannot call onDone after departure',async()=>{
    const read=deferred();const f=await accountFixture({existing:true,read:()=>read.promise});
    try{f.node('data-pi-save-default').props.onClick();await f.flush();assert(f.calls.some(call=>call.command==='read'));f.unmount();read.resolve({accounts:[savedAccount]});await f.flush();assert.deepEqual(f.done,[]);}
    finally{f.unmount();}
  });

  const agent=name=>({agent:name,at_ms:null,status:'sessions',read:true});
  const row=name=>({agent:name,native_id:name,title:name,cwd:'/synthetic',updated_at:null,intent:'import',takeover:true,execution:'ended',existing_id:null});
  const catalog=(at_ms,names=['a','b'])=>({home:'source',at_ms,agents:[agent('a'),agent('b')],rows:names.map(row)});
  await check('catalog','only the selected import source can start a background refresh',async()=>{
    const window=environment(),timers=new Map(),started=[],calls=[],inventory=deferred();
    let next=0;
    window.setTimeout=run=>{timers.set(++next,run);return next;};
    window.clearTimeout=id=>timers.delete(id);
    const tick=()=>{assert.equal(timers.size,1);const [[id,run]]=timers;timers.delete(id);return run();};
    const fleet={agents:['a','b'].map(id=>({id,program:'/test',road:'registry-acp'}))};
    put('__asyncTransport',{
      agentFleet:async home=>{started.push(home);return home==='previous'?inventory.promise:fleet;},
      sessionImport:async(home,action)=>{
        if(action.kind==='refresh')calls.push([home,action.agent]);
        return {kind:'catalog',value:{...catalog(1),home}};
      },
    });
    const {useAgentDiscovery}=await importCode(await bundle('src/hooks/use-agent-discovery.ts'));
    const state={home:null},f=hooks(props=>useAgentDiscovery(props.home),state);
    try{
      assert.equal(timers.size,0);
      state.home='previous';f.render();
      const stale=tick();
      state.home='active';f.render();
      inventory.resolve(fleet);await stale;
      assert.deepEqual(calls,[]);
      document.hidden=true;await tick();assert.deepEqual(started,['previous']);
      document.hidden=false;await tick();
      assert.deepEqual(started,['previous','active']);
      assert.deepEqual(calls,[['active','a'],['active','b']]);
      state.home=null;f.render();assert.equal(timers.size,0);
    }finally{f.unmount();}
  });
  async function catalogFixture({installed=true}={}){
    const window=environment(),requests=[];
    put('__asyncTransport',{
      agentFleet:async()=>({agents:installed?['a','b'].map(id=>({id,program:'/synthetic',road:'registry-acp'})):[]}),
      sessionImport:(home,action)=>{
        if(action.kind==='read'&&!requests.length){requests.push({home,action,initial:true});return Promise.resolve({kind:'catalog',value:catalog(0,[])});}
        const request={home,action,...deferred()};requests.push(request);return request.promise;
      },
    });
    const {SessionImportSidebar}=await sidebar();
    const f=hooks(SessionImportSidebar,{devices,pane:null,narrow:false,previewKey:null,onCancel:()=>{},onPreview:()=>{},onImported:()=>{}});await f.flush();
    const titles=()=>{const list=f.find(value=>value.type==='SideList');assert(list,'Missing production import list');return list.props.rows.map(value=>value.title).sort();};
    const emit=value=>window.dispatchEvent(new CustomEvent('agent-catalog:updated',{detail:value}));
    const reply=(request,value)=>request.resolve({kind:'catalog',value});
    const cleanup=async()=>{f.unmount();for(const request of requests)request.resolve?.({kind:'catalog',value:catalog(0,[])});await f.flush();};
    return {...f,requests,titles,emit,reply,cleanup};
  }
  await check('catalog','a listed Khor terminal stays previewable and a list-only source offers no preview',async()=>{
    const f=await catalogFixture({installed:false});
    try{
      f.emit({home:'source',at_ms:200,agents:[agent('a'),{...agent('b'),read:false}],rows:[
        {...row('a'),existing_id:'shell/active',execution:'live',intent:null,preview_on_demand:true},
        {...row('b'),intent:'import'},
      ]});
      await f.flush();
      const items=f.find(value=>value.type==='SideList').props.rows;
      const hosted=items.find(item=>item.title==='a'),limited=items.find(item=>item.title==='b');
      assert.equal(hosted.corners.top,'import_existing');
      assert.equal(typeof hosted.onOpen,'function');
      assert.equal(hosted.sub,undefined,'scrolling must not unpack an archived transcript');
      assert.equal(hosted.after.props.disabled,true);
      assert.equal(limited.sub,'import_read_unsupported');
      assert.equal(limited.onOpen,undefined);
      assert.equal(limited.after.props.disabled,false,'a separate import offer remains available');
      f.emit({home:'source',at_ms:201,agents:[{...agent('b'),read:false}],rows:[{...row('b'),takeover:undefined}]});
      await f.flush();
      const legacyOffer=f.find(value=>value.type==='SideList').props.rows.find(item=>item.title==='b');
      assert.equal(legacyOffer.after.props.disabled,true,'an older executor without a takeover verdict cannot authorize import');
    }finally{await f.cleanup();}
  });
  await check('catalog','parallel refresh 200 then 100 keeps the newest full catalog',async()=>{
    const f=await catalogFixture();try{
      const [a,b]=f.requests.filter(request=>request.action.kind==='refresh');assert(a&&b,'Production refresh must start two workers');
      f.reply(b,catalog(200));await f.flush();assert.deepEqual(f.titles(),['a','b']);f.reply(a,catalog(100,['a']));await f.flush();assert.deepEqual(f.titles(),['a','b']);
    }finally{await f.cleanup();}
  });
  await check('catalog','failed refresh reread 100 cannot replace delivered catalog 200',async()=>{
    const f=await catalogFixture();try{
      const [a,b]=f.requests.filter(request=>request.action.kind==='refresh');a.reject(Error('Synthetic source refusal'));await f.flush();
      const fallback=f.requests.find(request=>request.action.kind==='read'&&!request.initial);assert(fallback,'Failed refresh must reread its real source');
      f.reply(b,catalog(200));await f.flush();f.reply(fallback,catalog(100,['a']));await f.flush();assert.deepEqual(f.titles(),['a','b']);
    }finally{await f.cleanup();}
  });
  await check('catalog','initial reread 100 cannot replace an update event 200',async()=>{
    const f=await catalogFixture({installed:false});try{
      f.node('data-import-refresh').props.onClick();await f.flush();const read=f.requests.find(request=>request.action.kind==='read'&&!request.initial);assert(read);
      f.emit(catalog(200));await f.flush();f.reply(read,catalog(100,['a']));await f.flush();assert.deepEqual(f.titles(),['a','b']);
    }finally{await f.cleanup();}
  });
  await check('catalog','older update event cannot replace delivered catalog 200',async()=>{
    const f=await catalogFixture({installed:false});try{f.emit(catalog(200));await f.flush();f.emit(catalog(100,['a']));await f.flush();assert.deepEqual(f.titles(),['a','b']);}
    finally{await f.cleanup();}
  });
  await check('catalog','equal timestamps retain arrival semantics without inventing a revision',async()=>{
    const f=await catalogFixture({installed:false});try{f.emit(catalog(200,['a']));await f.flush();f.emit(catalog(200,['b']));await f.flush();assert.deepEqual(f.titles(),['b']);}
    finally{await f.cleanup();}
  });
}finally{
  for(const [name,descriptor]of saved){if(descriptor)Object.defineProperty(globalThis,name,descriptor);else delete globalThis[name];}
}
const report={passed:results.filter(result=>result.pass).length,total:results.length,boundaries:['Controlled production modules/components; no DOM or native runtime verification','Catalog at_ms cannot establish source order when timestamps are equal','Cancellation does not roll back writes already committed by the source'],results};
const output=process.env.FRONTEND_ASYNC_OUT??process.env.CHECK_OUT;
if(output){await fs.mkdir(output,{recursive:true});await fs.writeFile(join(output,'results.json'),JSON.stringify(report,null,2));}
console.log(JSON.stringify(report,null,2));
if(report.passed!==report.total)process.exitCode=1;
