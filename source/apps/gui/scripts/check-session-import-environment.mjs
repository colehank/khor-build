// Production App -> loopback GUI core -> real Khor store -> synthetic vendors.
// No fetch interception. Each computer has its own home, PATH and Rust process.
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {randomUUID} from 'node:crypto';
import {copyFileSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {createServer} from 'node:net';
import {chromium,webkit} from 'playwright-core';
import {preview} from 'vite';
import {fakeHome,fakeUsage,keychainAsked} from './fake-home.mjs';
import {installSources} from './fixtures/import-environment.mjs';

const gui = resolve(import.meta.dirname,'..');
const target = resolve(process.env.CARGO_TARGET_DIR || join(gui,'../../target'),'debug');
const scratch = realpathSync(mkdtempSync(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-import-check-')));
const windows = process.platform==='win32';
const binary = name => windows ? name+'.exe' : name;
const channel = process.env.PLAYWRIGHT_CHROMIUM_CHANNEL || undefined;

async function freePort() {
  const socket = createServer();
  socket.listen(0,'127.0.0.1');
  await once(socket,'listening');
  const {port} = socket.address();
  await new Promise(resolve => socket.close(resolve));
  return port;
}

async function startBridge(root, env) {
  const port = await freePort();
  const child = spawn(join(root,binary('bridge')),[],{cwd:root,env:{...env,BRIDGE_PORT:String(port)},
    stdio:['ignore','pipe','inherit']});
  const stopped = once(child,'exit');
  const stop = async () => {
    if (child.exitCode===null && !child.signalCode) child.kill();
    await stopped;
  };
  async function api(command,params={}) {
    const reply = await fetch('http://127.0.0.1:'+port+'/'+command,{
      method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(params),
      signal:AbortSignal.timeout(10000)});
    const value = await reply.json();
    assert(reply.ok, command+' '+JSON.stringify(value));
    return value;
  }
  try {
    // Do not poll a port that might belong to a different process.
    const ready = await Promise.race([once(child.stdout,'data',{signal:AbortSignal.timeout(30000)}),stopped]);
    assert.match(String(ready[0]),new RegExp('bridge listening on 127\\.0\\.0\\.1:'+port+'\\b'));
    child.stdout.resume();
    const device = (await api('devices')).find(d=>d.me);
    assert(device?.id);
    return {port,stop,home:device.id,api,
      catalog:async () => (await api('session_import',{home:device.id,action:{kind:'read'}})).value,
      // Every fresh Khor network has its own broadcast board. Other rows
      // (of any kind) must only appear after confirmation.
      sessions:async () => (await api('sessions',{by:'recent'})).filter(row=>row.id!=='wide/all')};
  } catch (error) {
    await stop();
    throw error;
  }
}

// Use the web face's normal same-origin /api/ path. Forward every call,
// including lock_state, unchanged to the current isolated Rust process.
const commandPath = url => new URL(url).pathname.replace(/^\/api\//,'/');
async function checkProfile(browser, usage, profile) {
  const root = mkdtempSync(join(scratch,profile+'-'));
  const home = join(root,'home'), bin = join(home,'bin');
  // Intentionally do not inherit account credentials, an npm installation,
  // global shell profiles, user config overrides or runtime endpoints.
  const system = windows ? {
    SystemRoot:process.env.SystemRoot, WINDIR:process.env.WINDIR, ComSpec:process.env.ComSpec,
    PATHEXT:'.COM;.EXE;.BAT;.CMD', PATH:bin+';'+join(process.env.SystemRoot,'System32'),
    APPDATA:join(home,'AppData','Roaming'),LOCALAPPDATA:join(home,'AppData','Local'),
    TEMP:root,TMP:root,
  } : {PATH:bin+':/usr/bin:/bin',SHELL:'/bin/sh'};
  const env = {...system,...fakeHome(home,usage.url),USERPROFILE:home,KHOR_HOME:join(root,'store'),
    KHOR_VENDOR_HOME:home,KHOR_NAME:'isolated-'+profile,KHOR_PATH:bin,
    TMPDIR:root,LANG:'en_US.UTF-8',KHOR_INSTALL_SOURCE:join(root,binary('khor'))};
  writeFileSync(join(home,'.zprofile'),'');
  for (const name of ['.claude','.codex']) rmSync(join(home,name),{recursive:true,force:true});
  for (const name of ['khor','bridge']) copyFileSync(join(target,binary(name)),join(root,binary(name)));
  const {files,rows,customCommand,writableProgram} = installSources(home,profile);
  if(writableProgram)Object.assign(env,{KHOR_CODEX:writableProgram,CODEX_HOME:join(home,'.codex'),
    KHOR_INSTALL_SOURCE:join(root,binary('khor'))});
  const custom = profile==='custom'||profile==='faults';
  if (custom) {
    // Exercise registration via the CLI. This may itself ask for a catalog.
    execFileSync(join(root,binary('khor')),['agents','add','custom-work','--',customCommand,'--acp'],
      {cwd:root,env,timeout:30000});
  }
  if(profile==='adapters') {
    execFileSync(join(root,binary('khor')),['agents','add','codex-acp','--','npx','-y','@agentclientprotocol/codex-acp@2.2.2'],{cwd:root,env,timeout:30000});
  }
  const errors = [], actions = [], diagnostics = [];
  let bridge = await startBridge(root,env);
  let page, server;
  const close = async () => {
    await page?.close();
    await server?.close();
    await bridge.stop();
  };
  const open = async () => {
    const proxy = {'/api/':{target:'http://127.0.0.1:'+bridge.port, rewrite:path=>path.slice(4)}};
    server = await preview({root:gui,preview:{host:'127.0.0.1',port:await freePort(),strictPort:true,proxy}});
    page = await browser.newPage({locale:'en-US',viewport:{width:1260,height:940},reducedMotion:'reduce'});
    const p = page;
    p.setDefaultTimeout(20000);
    const start = Date.now();
    const event = (name, ...details) => diagnostics.push([Date.now()-start,name,p.url(),...details]);
    p.on('pageerror',error=>errors.push([Date.now()-start,p.url(),error.name,error.message,error.stack?.slice(0,500)]));
    p.on('framenavigated',frame=>{if(frame===p.mainFrame())event('commit');});
    p.on('load',()=>event('load'));
    p.on('console',msg=>{if(msg.type()==='error' || msg.text().startsWith('import-lifecycle ')) event(msg.type(),msg.text().slice(0,300));});
    p.on('requestfailed',req=>diagnostics.push([commandPath(req.url()),req.failure()?.errorText]));
    p.on('response',async res=>{
      const path = commandPath(res.url());
      if (path==='/lock_state') diagnostics.push([res.status(),path]);
      if (!res.ok() || path.startsWith('/history_') || path==='/session_content') {
        const body = await res.text().catch(()=>'');
        diagnostics.push([res.status(),path,body.slice(0,360)]);
      }
    });
    p.on('request',req=>{
      if(req.method()==='POST' && commandPath(req.url())==='/session_import')
        actions.push(req.postDataJSON().action);
    });
    await p.addInitScript(()=>{
      for(const type of ['pagehide','unhandledrejection','error']) {
        window.addEventListener(type,e=>console.debug('import-lifecycle '+type,
          e.reason?.name??'',e.reason?.message??e.message??''));
      }
      localStorage.setItem('khor.place',JSON.stringify({landing:'sessions',screen:'list'}));
      localStorage.setItem('khor.lang','zh');
    });
    const ready = p.waitForResponse(res=>commandPath(res.url())==='/lock_state');
    const [,lock] = await Promise.all([p.goto(server.resolvedUrls.local[0]),ready]);
    assert(lock.ok(),'The app could not read the isolated profile lock state');
  };
  const sidebar = async () => {
    await page.locator('[data-pane-new]:visible').first().click();
    await page.locator('[data-new-item="import"]:visible').click();
    await page.locator('[data-import-sidebar]:visible').waitFor();
    await page.locator('[data-import-refresh]:visible:enabled').waitFor();
  };
  const row = id => page.locator('[data-import-row*="'+id+'"]:visible');
  // SideSeat portals the controls and failures beside the list. They are
  // not DOM descendants of data-import-sidebar on the production shell.
  const importHeader = () => page.locator('[data-import-header]:visible');
  const methods = join(home,'methods.jsonl');
  const assertReadonly = async (region, preview=false) => {
    // The saved view has a non-editable status in the composer column.
    // The preview hides the entire column.
    if (preview) assert.equal(await region.locator('[data-composer-column]').count(),0);
    else await region.locator('[data-chat-readonly]:visible').first().waitFor();
    assert.equal(await region.locator('[data-chat-input], [data-composer-column] :is(textarea,input,[contenteditable=true])').count(),0);
    assert.equal(await region.locator('[data-notice-raw]').count(),0,'readonly history displayed raw startup noise');
    assert.equal(await region.getByRole('button',{name:/Fixture login|登录|原始消息|导出/}).count(),0,
      'an advertised login method is not an authentication failure');
  };
  try {
    const fleet = (await bridge.api('session_import',{home:bridge.home,action:{kind:'inventory'}})).value;
    const codex = fleet.agents.find(agent=>agent.id==='codex');
    assert.equal(codex.road,({empty:null,custom:null,faults:null,desktop:null,cli:'builtin',adapters:'builtin',writable:'builtin'})[profile]);
    assert.equal(!!codex.program,profile==='cli'||profile==='adapters'||profile==='writable');
    assert.equal(!!codex.config,profile!=='empty'&&!custom);
    assert.equal(fleet.runner,profile==='adapters'?'npx':null);
    if (custom) assert(!fleet.agents.some(agent=>agent.id==='custom-work'));
    else if (profile==='adapters') {
      // Explicit registration already listed this history. Installed Codex
      // can use the builtin while its manually pinned ACP source stays intact.
      const cached = await bridge.catalog();
      const source = cached.agents.find(item=>item.agent==='codex-acp');
      assert.equal(source.source,'custom');
      assert.equal(source.status,'sessions');
      assert.deepEqual(cached.rows.map(item=>[item.agent,item.native_id,item.preview,item.takeover]),
        [['codex-acp',rows[0].id,true,false]]);
    } else assert.equal((await bridge.catalog()).rows.length,0);
    assert.equal((await bridge.sessions()).length,0);
    await open();
    if (profile==='cli') {
      // Observe two actual list refreshes in an unlocked window with agents
      // on PATH. The import picker below must still discover them on demand.
      await page.locator('[data-pane-new]:visible').first().waitFor();
      const reads=await page.evaluate(()=>window.__sessionReads??0);
      await page.waitForFunction(n=>window.__sessionReads>=n+2,reads);
      assert.equal(actions.filter(a=>a.kind==='refresh').length,0,
        'a normal session list must not launch import discovery');
    }
    await sidebar();
    if (profile==='adapters') {
      await row(rows[0].id).waitFor();
      // Fresh lists are reused on open. Explicit refresh must still go
      // through the registered command and preserve its offline policy.
      const fresh = page.waitForResponse(res=>{
        const req=res.request();
        if(req.method()!=='POST'||commandPath(req.url())!=='/session_import') return false;
        const {action}=req.postDataJSON();
        return action.kind==='refresh'&&action.agent==='codex-acp';
      });
      await page.locator('[data-import-refresh]:enabled').click();
      assert((await fresh).ok());
      await page.locator('[data-import-refresh]:enabled').waitFor();
    }
    if (custom) {
      // A manually registered command can be absent from automatic detection.
      await page.locator('[data-import-detect]:enabled').click();
      await page.locator('[data-import-detected-agent="custom-work"]').click();
      const refreshCustom = () => page.waitForResponse(res => {
        const req = res.request();
        if (req.method()!=='POST' || commandPath(req.url())!=='/session_import') return false;
        const {action} = req.postDataJSON();
        return action.kind==='refresh' && action.agent==='custom-work';
      });
      if (profile==='faults') {
        for (const fault of ['list-login','list-disconnect']) {
          writeFileSync(join(home,'fault'),fault);
          const failed = refreshCustom();
          await page.locator('[data-import-refresh]:enabled').click();
          assert(!(await failed).ok(),'fault must cross the real Rust boundary');
          await page.locator('[data-import-refresh]:enabled').waitFor();
          const catalog = await bridge.catalog();
          assert.equal(catalog.agents.find(agent=>agent.agent==='custom-work')?.status,'failed');
          assert.equal((await bridge.sessions()).length,0);
          assert.equal(await page.locator('[data-import-row]').count(),0);
          // Failure must be visible as a failed source, not a successful empty catalog.
          const failedSource = importHeader().locator('details:not([data-import-capabilities]) > summary');
          await failedSource.waitFor();
          assert.equal(await failedSource.innerText(),'Some agents could not be queried');
        }
        rmSync(join(home,'fault'));
      }
      const refreshed = refreshCustom();
      await page.locator('[data-import-refresh]:enabled').click();
      assert((await refreshed).ok());
    }
    if (profile==='empty') {
      await page.locator('[data-import-detect]:enabled').click();
      await page.locator('[data-import-all-agents]').waitFor();
      assert.equal(await page.locator('[data-import-detected-agent]').count(),0);
      assert.equal(await page.locator('[data-import-row]').count(),0);
      assert(!actions.some(a=>a.kind==='refresh'));
    } else if(profile==='writable'){
      const [first,second,third]=rows;
      for(const source of rows){
        await row(source.id).waitFor();assert.equal(await row(source.id).getAttribute('data-import-intent'),'import');
        await row(source.id).locator('[data-side-open]').click();
        await page.locator('[data-import-preview]:visible [data-chat-column]').getByText(source.text,{exact:true}).first().waitFor();
        await assertReadonly(page.locator('[data-import-preview]:visible'),true);
      }
      assert.equal((await bridge.sessions()).length,0);
      writeFileSync(join(home,'fault'),'load-fail:'+first.id);
      await row(first.id).locator('[data-import-select]').click();
      await row(second.id).locator('[data-import-select]').click();
      await page.locator('[data-import-confirm]:enabled').click();
      await row(second.id).and(page.locator('[data-import-intent="open"]')).waitFor();
      await row(first.id).getByRole('alert').waitFor();
      assert.match(await row(first.id).getByRole('alert').innerText(),/unavailable|失败|启动|恢复|original/i);
      assert.equal(await row(first.id).locator('[data-import-select]').getAttribute('aria-pressed'),'true');
      assert(await row(second.id).locator('[data-import-select]').isDisabled());
      assert.equal(await importHeader().locator('[data-import-confirm]').textContent(),'Import 1');
      let saved=await bridge.sessions();assert.equal(saved.length,1);assert(saved[0].can_control);
      rmSync(join(home,'fault'));
      await page.locator('[data-import-confirm]:enabled').click();
      await row(first.id).and(page.locator('[data-import-intent="open"]')).waitFor();
      assert.equal(await row(first.id).getByRole('alert').count(),0,'successful retry retires the per-row failure');
      saved=await bridge.sessions();assert.equal(saved.length,2);assert(saved.every(item=>item.can_control));
      // A second caller races a held real original-session recovery. Its
      // different token cannot spawn another native writer or save a duplicate.
      writeFileSync(join(home,'fault'),'load-hold:'+third.id);
      const delivered=page.waitForResponse(res=>commandPath(res.url())==='/session_import'&&res.request().postDataJSON()?.action?.kind==='apply');
      await row(third.id).locator('[data-import-select]').click();
      await page.locator('[data-import-confirm]:enabled').click();
      try{
        const until=Date.now()+10000;while(!existsSync(join(home,'load-held'))){assert(Date.now()<until,'load never reached controlled native writer barrier');await new Promise(resolve=>setTimeout(resolve,20));}
        const before=readFileSync(methods,'utf8');
        await assert.rejects(bridge.api('session_import',{home:bridge.home,action:{kind:'apply',agent:third.agent,native_id:third.id,intent:'import',token:randomUUID()}}),/changing|unavailable|running|owner|writer|held|busy/i);
        assert.equal(readFileSync(methods,'utf8'),before,'contender must not reach another thread/resume');
        assert.equal((await bridge.sessions()).length,2);
      }finally{rmSync(join(home,'fault'),{force:true});}
      assert((await delivered).ok());
      await row(third.id).and(page.locator('[data-import-intent="open"]')).waitFor();
      const catalog=await bridge.catalog(),identities=rows.map(source=>({source,id:catalog.rows.find(item=>item.agent===source.agent&&item.native_id===source.id)?.existing_id}));
      assert(identities.every(item=>item.id));assert.equal(new Set(identities.map(item=>item.id)).size,3);
      const applies=actions.filter(action=>action.kind==='apply'),firstTokens=applies.filter(action=>action.native_id===first.id).map(action=>action.token);
      assert.equal(firstTokens.length,2);assert.equal(firstTokens[0],firstTokens[1],'a failed retry keeps its durable original action token');
      assert(!actions.some(action=>action.kind==='observe'||action.kind==='apply'&&action.intent!=='import'));
      const device=bridge.home;await close();bridge=await startBridge(root,env);assert.equal(bridge.home,device);await open();
      saved=await bridge.sessions();assert.equal(saved.length,3);assert(saved.every(item=>item.can_control));
      for(const {source,id}of identities){
        await page.locator('[data-row="'+id+'"]:visible [data-row-open]').first().click();
        await page.locator('[data-chat-column]:visible').getByText(source.text,{exact:true}).first().waitFor();
        assert.equal(await page.locator('[data-chat-readonly]:visible').count(),0,'saved import remains writable after bridge restart');
      }
      await sidebar();
      for(const {source,id}of identities){await row(source.id).waitFor();assert.equal(await row(source.id).getAttribute('data-import-intent'),'open');assert(await row(source.id).locator('[data-import-select]').isDisabled());assert.equal((await bridge.catalog()).rows.find(item=>item.native_id===source.id)?.existing_id,id);}
    } else {
      for (const {id,agent,text} of rows) {
        const item = row(id);
        await item.waitFor();
        assert.equal(await item.getAttribute('data-import-agent'),agent);
        assert.equal(await item.getAttribute('data-import-intent'),'preview');
        assert(actions.some(a=>a.kind==='refresh' && a.agent===agent),agent+' missing refresh request');
        if (profile==='desktop' && agent==='codex-acp')
          assert(!actions.some(a=>a.kind==='preview' && a.native_id===id),'cold history eagerly unpacked');
        await item.locator('[data-side-open]').click();
        const preview = page.locator('[data-import-preview]:visible');
        await preview.locator('[data-chat-column]').getByText(text,{exact:true}).first().waitFor();
        await assertReadonly(preview,true);
        assert(await item.locator('[data-import-select]').isDisabled(),'read-only histories cannot be admitted as imported');
      }
      if (profile==='adapters') {
        await row('limited-1').waitFor();
        assert.equal(await row('limited-1').getAttribute('data-import-intent'),'unavailable');
        assert(await row('limited-1').locator('[data-import-select]').isDisabled());
      }
      assert.equal((await bridge.sessions()).length,0,'preview or selection admitted a session');
      assert(!actions.some(a=>['apply','observe'].includes(a.kind)));
      if (profile==='faults') {
        for (const fault of ['read-login','read-disconnect']) {
          // A failed preview remains a preview failure; no row is saved.
          writeFileSync(join(home,'fault'),fault);
          await page.reload();await sidebar();await row('opaque-session').waitFor();
          await row('opaque-session').locator('[data-side-open]').click();
          await importHeader().getByRole('alert').waitFor();
          assert.equal((await bridge.sessions()).length,0);
        }
        rmSync(join(home,'fault'));
        // Concurrent previews share the per-source observation lock. Neither
        // contender may recover/create a writable session or save a row.
        writeFileSync(join(home,'fault'),'read-hold');
        const params={home:bridge.home,action:{kind:'preview',agent:'custom-work',native_id:'opaque-session'}};
        const reading=bridge.api('session_import',params).then(value=>({value}),error=>({error}));
        try{
          const until=Date.now()+5000;
          while(!existsSync(join(home,'read-held'))){assert(Date.now()<until,'synthetic read never reached its controlled barrier');await new Promise(resolve=>setTimeout(resolve,20));}
          const before=readFileSync(methods,'utf8');
          await assert.rejects(bridge.api('session_import',params),/This observation is already refreshing/);
          assert.equal(readFileSync(methods,'utf8'),before,'contender launched another provider operation');
          assert.equal((await bridge.sessions()).length,0);
        }finally{rmSync(join(home,'fault'),{force:true});}
        const finished=await reading;if(finished.error)throw finished.error;assert.equal(finished.value.kind,'previewed');
        await page.reload();await sidebar();await row('opaque-session').waitFor();await row('opaque-session').locator('[data-side-open]').click();
        await page.locator('[data-import-preview]:visible [data-chat-column]').getByText('ACP streamed history message',{exact:true}).first().waitFor();
        assert.equal(await importHeader().getByRole('alert').count(),0,'successful preview retry clears its earlier failure');
      }
      assert(await page.locator('[data-import-confirm]').isDisabled());
      assert(!actions.some(a=>['apply','observe'].includes(a.kind)),'read-only sources never persist a substitute for takeover');
      const device=bridge.home;
      await close();bridge=await startBridge(root,env);assert.equal(bridge.home,device);
      assert.equal((await bridge.sessions()).length,0,'preview survives no saved-row side effect across restart');
      await open();await sidebar();
    }
    assert(actions.some(a=>a.kind==='inventory'));
    assert.deepEqual(errors,[]);
    for (const [file,original] of files) assert.deepEqual(readFileSync(file),original);
    assert(!existsSync(join(home,'unexpected-cli')));
    assert.equal(keychainAsked(home),0);
    if (profile==='adapters' || custom) {
      const calls = readFileSync(methods,'utf8').trim().split('\n').map(line=>JSON.parse(line));
      const reader = custom?'unlisted-tool':'gemini';
      for (const agent of custom?['unlisted-tool']:['npx','gemini','opencode'])
        assert(calls.some(c=>c.agent===agent && c.method==='session/list'),agent);
      for (const call of calls.filter(c=>c.agent==='npx')) {
        assert(call.args.includes('--offline') && call.args.includes('--no'));
        assert(!call.args.includes('-y') && !call.args.includes('--prefer-offline'));
      }
      assert(calls.some(c=>c.agent===reader && c.method==='_session/read'));
      assert(calls.every(c=>['initialize','session/list'].includes(c.method) ||
        (c.agent===reader && c.method==='_session/read')),'unexpected provider method '+JSON.stringify(calls));
    } else if(profile==='writable'){
      const calls=readFileSync(methods,'utf8').trim().split('\n').map(line=>JSON.parse(line));
      assert(calls.some(call=>call.method==='thread/resume'));assert(!calls.some(call=>['thread/start','turn/start'].includes(call.method)),'takeover never creates a thread or resends history');
      for(const source of rows)assert(calls.some(call=>call.method==='thread/resume'&&call.native===source.id));
    } else assert(!existsSync(methods));
    console.log(profile+' passed. '+rows.length+' session(s) verified through the real App and Rust bridge.');
  } catch (error) {
    const state = await page?.evaluate(()=>({
      ready:document.readyState, lock:!!document.querySelector('[data-lock-wait]'),
      root:document.querySelector('#root')?.childElementCount, text:document.body.innerText.slice(0,1200),
    })).catch(()=>null);
    console.error(profile,actions,errors,diagnostics.filter(record=>typeof record[0]==='number' &&
      ['commit','load','debug','error'].includes(record[1])).slice(-60),diagnostics.slice(-25),state);
    throw error;
  } finally {
    rmSync(join(home,'fault'),{force:true});
    if(profile==='writable')for(const item of await bridge.sessions().catch(()=>[]))await bridge.api('close_session',{id:item.id}).catch(()=>{});
    await close();
  }
}

let usage;
try {
  usage = await fakeUsage();
  const failures = [];
  for (const profile of (process.env.IMPORT_PROFILES??'empty,desktop,cli,adapters,custom,faults,writable').split(',')) {
    // Give each machine its own browser process as well as its own bridge.
    const browser = await (process.env.IMPORT_ENGINE==='webkit' ? webkit.launch() : chromium.launch({channel}));
    try { await checkProfile(browser,usage,profile); }
    catch (error) { failures.push(new Error(profile,{cause:error})); }
    finally { await browser.close(); }
  }
  if (failures.length) throw new AggregateError(failures,'Import environment checks failed');
} finally {
  await usage?.close();
  rmSync(scratch,{recursive:true,force:true,maxRetries:5});
}
