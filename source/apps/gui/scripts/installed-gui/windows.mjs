// CI only. Own the installation, the process, the WebView2 profile and every
// synthetic home. Never attach to an existing desktop app or use its account.
import assert from 'node:assert/strict';
import {execFile, spawn} from 'node:child_process';
import {randomUUID} from 'node:crypto';
import {mkdir,mkdtemp,realpath,writeFile} from 'node:fs/promises';
import {createServer} from 'node:net';
import {isAbsolute,join,relative,resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {promisify} from 'node:util';
import {chromium} from 'playwright-core';
import {checkNavigation} from './navigation.mjs';
import {prepareInstalledReading,checkInstalledReadingMatrix} from './reading-matrix.mjs';
import {checkInstalledReads,navigate,observeLaunchRequests,observeStartupNetwork,startupRendererObserver} from './read-stability.mjs';
import {createLaunchTimeline} from './metrics.mjs';

const exec=promisify(execFile);
async function port(){
    const socket=createServer();
    await new Promise((resolve,reject)=>socket.once('error',reject).listen(0,'127.0.0.1',resolve));
    const {port}=socket.address();await new Promise(resolve=>socket.close(resolve));return port;
}
async function isolatedNetwork(env){
    const dir=join(env.KHOR_HOME,'.khor');
    await mkdir(dir,{recursive:true});
    await writeFile(join(dir,'relays.json'),JSON.stringify({relays:[{url:'http://127.0.0.1:9'}],only_mine:true}));
    env.KHOR_NO_MDNS='1';
}
function isBundled(url){
    try{const parsed=new URL(url);return ['http:','https:'].includes(parsed.protocol) && parsed.hostname==='tauri.localhost';}
    catch{return false;}
}
async function appPage(launcher,endpoint,timeline){
    const deadline=Date.now()+60_000;
    while(Date.now()<deadline && launcher.exitCode===null && !launcher.launchError) {
        const targets=await fetch(endpoint+'/json/list',{signal:AbortSignal.timeout(1000)})
            .then(async r=>{const value=await r.json();timeline.poll();if(r.ok)timeline.mark('debug_endpoint_ready',{status:r.status});return value;}).catch(error=>{timeline.poll(error);return[];});
        if(targets.some(t=>t.type==='page' && isBundled(t.url))) {
            timeline.mark('bundled_target_seen');
            const browser=await chromium.connectOverCDP(endpoint,{timeout:15_000});
            timeline.mark('cdp_connected');
            // A target can appear on /json/list before Playwright observes
            // its initial navigation. Stay on the same private endpoint and
            // count the wait against the original startup deadline.
            while(browser.isConnected()&&Date.now()<deadline&&launcher.exitCode===null){
                const page=browser.contexts().flatMap(c=>c.pages()).find(p=>!p.isClosed()&&isBundled(p.url()));
                if(page){
                    page.setDefaultTimeout(25_000);
                    return {browser,page};
                }
                await delay(50);
            }
            await browser.close().catch(()=>{});
            throw new Error('isolated WebView2 page missing');
        }
        await delay(50);
    }
    if(launcher.launchError)throw launcher.launchError;
    throw new Error('packaged WebView2 window did not appear');
}
async function pair(cli,env,dir){
    const peer={...env,KHOR_HOME:join(dir,'peer'),KHOR_NAME:'read-peer',KHOR_RUNTIME_DIR:join(dir,'peer-runtime'),KHOR_WEB_PORT:'0'};
    await isolatedNetwork(peer);
    const serve=spawn(cli,['serve'],{env:peer,stdio:'ignore'});
    try{
        const {access}=await import('node:fs/promises');
        const ready=join(peer.KHOR_HOME,'.khor','endpoint.json');
        const until=Date.now()+45000;
        while(!await access(ready).then(()=>true,()=>false)){
            assert(serve.exitCode===null && Date.now()<until,'peer startup failed');
            await delay(100);
        }
        const ticket=await exec(cli,['invite'],{env:peer,timeout:30000});
        const joining=spawn(cli,['pair','-'],{env,stdio:['pipe','ignore','ignore'],timeout:90000});
        joining.stdin.end(ticket.stdout);
        const result=await new Promise(resolve=>joining.once('exit',resolve));
        assert.equal(result,0,'isolated peer pairing failed');
        return {peer,serve};
    } catch {serve.kill();throw new Error('isolated peer failed to pair');}
}
async function main(){
    const [suite,dir,sha,installer,output,python,helper,legacyCli,legacyBridge]=process.argv.slice(2);
    assert(process.platform==='win32' && process.env.GITHUB_ACTIONS==='true' && process.env.RUNNER_ENVIRONMENT==='github-hosted');
    assert(['read','smoke','rail','rail-focus','tool-wire','reading','missing','scroll-control','navigation','glisse'].includes(suite));
    assert(/^[0-9a-f]{40}$/.test(sha) && /^[0-9a-f]{64}$/.test(installer));
    const temp=await realpath(process.env.RUNNER_TEMP);
    const inside=relative(temp,await realpath(dir));
    assert(inside && !inside.startsWith('..') && !isAbsolute(inside));
    const cli=join(dir,'khor.exe'), application=join(dir,'khor-gui.exe');
    const out=resolve(output), scheduler=resolve(import.meta.dirname,'../../../../scripts/rc44_read_stability.py');
    await mkdir(out,{recursive:true});
    const base=await mkdtemp(join(temp,'khor-ui-'));
    const system=Object.fromEntries(Object.entries(process.env).filter(([key])=>
        /^(SystemRoot|WinDir|ComSpec|TEMP|TMP|Path|PATHEXT|ProgramFiles(?:\(x86\))?|ProgramData|LOCALAPPDATA|APPDATA|USERPROFILE|OS|PROCESSOR_ARCHITECTURE)$/i.test(key)));
    const info=JSON.parse((await exec(cli,['_release_info'],{env:system})).stdout);
    assert.equal(info.build.source,sha);
    const build={sha,installer,version:info.build.version,platform:'Windows',suite};
    const debug=await port(),webPort=await port();
    assert.notEqual(debug,webPort);
    let env={...system,KHOR_NAME:'rc44-fixture',KHOR_HOME:join(base,'store'),KHOR_VENDOR_HOME:join(base,'vendors')};
    const workload=suite==='read'||suite==='smoke';
    let manifest;
    if(workload){
        const {stdout}=await exec(python,[scheduler,'--prepare','--candidate-sha',sha,'--cli',cli,
            '--helper',helper,'--evidence-dir',base],{env,timeout:150_000});
        env.KHOR_HOME=JSON.parse(stdout).root;env.KHOR_VENDOR_HOME=join(env.KHOR_HOME,'vendors');
    } else if(suite==='rail'||suite==='rail-focus'||suite==='tool-wire'||suite==='reading'||suite==='missing'||suite==='scroll-control') {
        const root=await mkdtemp(join(base,'sources-'));
        const isolation={root,store:join(root,'store'),home:join(root,'home'),workspace:join(root,'workspace')};
        const prepared=await prepareInstalledReading({isolation,cli,python,performance:!['rail','rail-focus','tool-wire'].includes(suite),missing:suite==='missing',legacyCli,legacyBridge,out:join(base,'manifest')});
        manifest=prepared.manifest;env={...system,...prepared.env};
    }
    // Offline reading fixtures deliberately disable direct IP transports.
    // The paired case needs a real direct route between the two local homes.
    // Keep discovery off and the sole relay on the unused loopback port.
    if(suite==='tool-wire')delete env.KHOR_RELAY_ONLY;
    await isolatedNetwork(env);
    Object.assign(env,{KHOR_WEB_PORT:String(webPort),KHOR_RUNTIME_DIR:join(base,'runtime'),KHOR_READ_TRACE:'1',LANG:'en_US.UTF-8'});
    const appEnv={...env,WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port='+debug,
        WEBVIEW2_USER_DATA_FOLDER:join(base,'private-webview-'+randomUUID())};
    if(workload)appEnv.KHOR_GUI_TRACE='1';
    let browser,web,peer,app;
    const log=[],rounds=[],stops=[];
    let launchMs;
    async function saveRounds(){
        if(workload)await writeFile(join(out,'startup-rounds.json'),JSON.stringify({schema:1,planned_rounds:3,completed_rounds:rounds.filter(row=>Number.isFinite(row.launchMs)).length,all_within_2s:rounds.length===3&&rounds.every(row=>row.launchMs>0&&row.launchMs<=2000),rounds,stops}));
    }
    async function launchRound(index){
        const start=performance.now(),startup=createLaunchTimeline();
        let measured,rendererTiming,rendererObservation,page,error_type_code=-1,collectStartup=true;
        startup.mark('spawn_requested');
        app=spawn(application,[],{env:appEnv,cwd:base,stdio:['ignore','ignore','pipe']});
        const launched=app;
        startup.mark('spawn_returned');launched.once('error',error=>{launched.launchError=error;});
        let buffer='';
        launched.stderr.setEncoding('utf8').on('data',chunk=>{
            const lines=(buffer+chunk).split('\n');buffer=lines.pop().slice(-65536);
            for(const line of lines){
                if(line.startsWith('KHOR_READ_METRICS ')){
                    try{log.push({...JSON.parse(line.slice('KHOR_READ_METRICS '.length)),launch_index:index});}catch{}
                }else if(collectStartup){if(line.startsWith('[transport] '))startup.transport(line.slice('[transport] '.length).trim());else startup.native(line.trim());}
            }
        });
        try{
            const target=await appPage(launched,'http://127.0.0.1:'+debug,startup);
            browser=target.browser;page=target.page;
            if(workload){
                const stopObserving=observeLaunchRequests(page,startup);
                let stopRenderer,stopNetwork;
                const domReady=()=>startup.mark('dom_ready');page.once('domcontentloaded',domReady);
                try{
                    if(process.env.KHOR_STARTUP_NETWORK_TRACE==='1')stopNetwork=await observeStartupNetwork(page,startup);
                    stopRenderer=await startupRendererObserver(page);
                    await navigate(page,'sessions',stage=>startup.mark(stage));
                    measured=performance.now()-start;
                    rendererTiming=await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>{
                        const timing=performance.getEntriesByType('navigation')[0];
                        resolve({sample_at_ms:performance.now(),time_origin_ms:performance.timeOrigin,
                            ...Object.fromEntries(['startTime','fetchStart','responseEnd','domInteractive','domContentLoadedEventEnd','loadEventEnd'].filter(key=>Number.isFinite(timing?.[key])).map(key=>[key,timing[key]]))});
                    })));
                    if(rendererTiming.domContentLoadedEventEnd>0)startup.mark('dom_ready');
                    startup.mark('first_fixture_raf');
                }finally{
                    if(stopNetwork)await stopNetwork().catch(()=>{});
                    stopObserving();page.off('domcontentloaded',domReady);
                    if(stopRenderer)rendererObservation=await stopRenderer().catch(()=>({observation_missing:true}));
                }
            }
        }catch(error){error_type_code=['Error','TimeoutError','TypeError','AssertionError'].indexOf(error.name);throw error;}
        finally{
            collectStartup=false;
            const record={round_index:index,kind_code:index===0?0:1,profile_reused:index>0,runtime_reused:index>0,launchMs:measured,startup:startup.snapshot(),rendererTiming,rendererObservation,error_type_code,first_list_missing:measured===undefined};
            rounds.push(record);
            if(workload&&index===0)await writeFile(join(out,'first-list.json'),JSON.stringify({build,...record}));
            await saveRounds();
        }
        return page;
    }
    async function stopRound(index,page){
        const facts={round_index:index,completed:false};stops.push(facts);let stage=0;
        try{
        const record=join(base,'rc44-startup-tree-'+index+'.json');
        const controlEnv={...env,GITHUB_ACTIONS:process.env.GITHUB_ACTIONS,RUNNER_ENVIRONMENT:process.env.RUNNER_ENVIRONMENT};
        const common=[scheduler,'--root',env.KHOR_HOME,'--evidence-dir',base,'--tree-record',record];
        const capture=JSON.parse((await exec(python,[...common,'--capture-owned-tree','--gui-pid',String(app.pid)],{env:controlEnv,timeout:15000})).stdout);
        Object.assign(facts,capture);
        assert.equal(capture.errors,0,'cannot establish complete owned app tree');
        stage=1;
        let native_close_ok=false;
        try{native_close_ok=await page.evaluate(async()=>{
            const transport=window.__KHOR_WINDOW_TRANSPORT__;if(!transport)return false;
            return(await fetch(transport.url+'/window_close',{method:'POST',headers:{'content-type':'application/json','X-Khor-Window-Token':transport.token},body:'{}'})).ok;
        });}catch{}
        facts.native_close_ok=native_close_ok;stage=2;
        const retired=JSON.parse((await exec(python,[...common,'--retire-owned-tree'],{env:controlEnv,timeout:25000})).stdout);
        Object.assign(facts,retired);
        assert.equal(retired.remaining,0,'previous app tree still alive');
        await browser?.close().catch(()=>{});browser=null;
        stage=3;
        const debugClosed=await fetch('http://127.0.0.1:'+debug+'/json/list',{signal:AbortSignal.timeout(1000)}).then(()=>false,()=>true);
        assert(debugClosed,'previous debug endpoint still alive');
        Object.assign(facts,{completed:true,debug_closed:debugClosed});
        }catch(error){
            facts.error_stage_code=stage;facts.exit_code=Number.isFinite(error.code)?error.code:-1;
            try{const detail=JSON.parse(error.stdout);for(const key of ['resource_error_code','resource_stage_code','winerror'])if(Number.isFinite(detail[key]))facts[key]=detail[key];}catch{}
            throw error;
        }finally{await saveRounds();}
    }
    try{
        const resources=async()=>{
            assert.equal(app.exitCode,null);
            const {stdout}=await exec(python,[scheduler,'--observer-resources','--gui-pid',String(app.pid)],{
                env:{...env,GITHUB_ACTIONS:process.env.GITHUB_ACTIONS,RUNNER_ENVIRONMENT:process.env.RUNNER_ENVIRONMENT},
                timeout:15000,
            });
            return JSON.parse(stdout);
        };
        let page=await launchRound(0);
        launchMs=rounds[0].launchMs;
        if(workload){
            // Preserve every first/reopen round. Reuse the exact profile and
            // runtime, with no executable/resource pre-read between launches.
            for(let index=1;index<3;index++){await stopRound(index-1,page);page=await launchRound(index);}
            await checkInstalledReads(page,{build,out,cli,helper,root:env.KHOR_HOME,
                launchMs,python,scheduler,env,guiPid:app.pid,seconds:suite==='smoke'?60:1800,
                async startWeb(){
                    peer=await pair(cli,env,base);
                    let key;
                    try {
                        const link=(await exec(cli,['web'],{env,timeout:30000})).stdout.match(/http:\/\/\S+\?k=\S+/)?.[0];
                        key=new URL(link).searchParams.get('k');
                    }catch{throw new Error('isolated app did not supply web control');}
                    assert(key);
                    web=await chromium.launch();
                    const secondary=await web.newPage();
                    try{await secondary.goto('http://127.0.0.1:'+webPort+'/?k='+encodeURIComponent(key));}
                    catch{throw new Error('second app window failed to open');}
                    return secondary;
                }});
        }else if(suite==='tool-wire'){
            await page.waitForSelector('[data-landing-strip]');
            const {installedPage,assertIsolatedHome}=await import('./sampler.mjs');
            const {runInstalledToolWire}=await import('./tool-wire.mjs');
            await installedPage(page,build);
            await assertIsolatedHome(page,manifest.homeId);
            const report=await runInstalledToolWire(page,{
                root:join(base,'h3-source'),cli,build,viewerHomeId:manifest.homeId,out,
            });
            assert(report.passed&&report.stageCode===8&&report.checks.length===6);
        }else if(suite==='scroll-control'){
            await page.waitForSelector('[data-landing-strip]');
            const {diagnoseScroll}=await import('./scroll-control.mjs');
            await diagnoseScroll(page,{out,manifest,build,resources,native:{endpoint:'http://127.0.0.1:'+debug,appPid:app.pid,
                application,python,webviewProfile:appEnv.WEBVIEW2_USER_DATA_FOLDER}});
        }else if(suite==='missing'){
            await page.waitForSelector('[data-landing-strip]');
            const {checkInstalledMissing}=await import('./missing.mjs');
            await checkInstalledMissing(page,{manifest,out,build,native:{endpoint:'http://127.0.0.1:'+debug,appPid:app.pid,
                application,python,webviewProfile:appEnv.WEBVIEW2_USER_DATA_FOLDER}});
        }else if(suite==='reading'){
            await page.waitForSelector('[data-landing-strip]');
            const {checkLoadedPaths}=await import('./reading-paths.mjs');
            await checkLoadedPaths(page,{manifest,out,build});
        }else if(suite==='rail'||suite==='rail-focus'){
            const cases=suite==='rail-focus'?['codex-preview','dsh-legacy','acp-write']:null;
            const matrix=await checkInstalledReadingMatrix(page,{isolation:manifest.isolation,manifest,out,build,cases});
            const expected=new Set(cases?cases.map(name=>name.replace('-', '/')):['codex','claude','dsh','acp'].flatMap(provider=>
                ['legacy','preview','write'].map(surface=>provider+'/'+surface)));
            for(const row of matrix.results)assert(expected.delete(row.provider+'/'+row.surface),
                'unexpected or duplicate installed reading case');
            assert(expected.size===0 && matrix.passed,'missing, blocked or failed installed reading case');
        }else{
            await page.waitForSelector('[data-landing-strip]');
            async function resize(width,height){
                const control=resolve(import.meta.dirname,'../../../../scripts/resize-installed-window.py');
                const {stdout}=await exec(python,[control,String(app.pid),application,String(width),String(height)],{timeout:15000});
                return JSON.parse(stdout);
            }
            if(suite==='glisse'){
                const {checkInstalledGlisseGroups}=await import('./glisse-driver.mjs');
                await checkInstalledGlisseGroups(page,{out,build,observerCost:{resources,seconds:20},guiRoot:resolve(import.meta.dirname,'../..'),resize,
                    native:{endpoint:'http://127.0.0.1:'+debug,appPid:app.pid,application,python,
                        webviewProfile:appEnv.WEBVIEW2_USER_DATA_FOLDER},repetitions:30});
            }else await checkNavigation(page,{out,build,resize});
        }
    }finally{
        await saveRounds();
        await web?.close().catch(()=>{});
        await browser?.close().catch(()=>{});
        if(peer) {
            await exec(cli,['quit'],{env:peer.peer,timeout:10_000}).catch(()=>{});
            if(peer.serve.exitCode===null)peer.serve.kill();
        }
        if(app?.pid&&!app.launchError&&app.exitCode===null && app.signalCode===null){
            const done=new Promise(resolve=>app.once('exit',resolve));
            app.kill();await done;
        }
        await writeFile(join(out,'native-read-metrics.json'),JSON.stringify(log));
    }
}
main().catch(e=>{
    // A Playwright error can include URLs and input text. Keep only the failing
    // source location and the error type on a public runner.
    console.error(e.code??e.name,String(e.stack).split('\n').filter(s=>s.includes('installed-gui/') && /^\s*at /.test(s)).slice(0,4));
    process.exitCode=1;
});
