// Observe ordinary application requests. No request interception, data injection,
// login, or synchronous calls to the store from the measurement code.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {readFile,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {assessReadStability} from './stability-metrics.mjs';

const now=()=>Math.round(performance.now());
const errorType=error=>['Error','AbortError','TimeoutError','TypeError','SyntaxError','AssertionError'].indexOf(error?.name);
// Closed numeric diagnostics only. The Windows transport serializes an error
// as a JSON string; the plain HTTP face may return the same string unwrapped.
export function classifyReadRefusal(body) {
    let text=body.trim();
    try {const value=JSON.parse(text);if(typeof value!=='string')return 0;text=value.trim();}catch{}
    if(text.startsWith('read-generation-changed: ') || text==='read-generation-changed')return 1;
    if(text.startsWith('read-authority-denied: '))return 2;
    if(text==='configuration changed or is incomplete during read-only snapshot')return 3;
    if(text==='document transfer state busy')return 4;
    if(text==='transfer metadata must be owner-only without hard links')return 5;
    if(text==='Storage is busy. Try again shortly.')return 6;
    if(/^Permission denied(?: \(os error 13\))?$/.test(text))return 7;
    return 0;
}

export async function readRefusalSignal(reply) {
    let error_body_bytes=-1;
    try {
        if(reply.status()===401)return {error_signal_code:8,error_body_bytes};
        if(reply.status()===403)return {error_signal_code:9,error_body_bytes};
        // Do not request an unknown or oversized body. The local tiny_http
        // string response declares its exact byte length and is not compressed.
        const length=(await reply.headerValue('content-length'))?.trim();
        if(!length || !/^(?:0|[1-9][0-9]*)$/.test(length))return {error_signal_code:10,error_body_bytes};
        const declared=Number(length);
        if(!Number.isSafeInteger(declared) || declared>65536)return {error_signal_code:11,error_body_bytes};
        const bytes=await reply.body();
        error_body_bytes=bytes.length;
        if(bytes.length>65536)return {error_signal_code:11,error_body_bytes};
        if(bytes.length!==declared)return {error_signal_code:13,error_body_bytes};
        let body;
        try {body=new TextDecoder('utf-8',{fatal:true}).decode(bytes);}
        catch {return {error_signal_code:14,error_body_bytes};}
        return {error_signal_code:classifyReadRefusal(body),error_body_bytes};
    }catch(error){return {error_signal_code:12,error_body_bytes,error_inspect_type_code:errorType(error)};}
}

export async function navigate(page, destination, mark=()=>{}) {
    const item = page.locator('[data-landing="'+destination+'"]:visible').first();
    await item.waitFor({timeout:20_000});
    mark('navigation_ready');
    if (await item.getAttribute('data-on')!=='true') await item.click();
    await page.locator('[data-landing="'+destination+'"][data-on=true]:visible').first().waitFor();
    if(destination==='sessions'){
        await page.locator('[data-row^="shell/rc44-"]:visible').first().waitFor();
        mark('first_fixture_visible');
    }
}

export function observeLaunchRequests(page, timeline){
    let first;const requests=new WeakMap();
    const request=req=>{try{if(!['POST','OPTIONS'].includes(req.method()))return;const command=new URL(req.url()).pathname.replace(/^\/(?:api\/)?/,'');requests.set(req,timeline.begin(command,req.method()));if(req.method()==='POST'&&!first&&command==='sessions'){first=req;timeline.mark('first_sessions_request');}}catch{}};
    const response=reply=>{if(reply.request()===first)timeline.mark('first_sessions_response',{status:reply.status()});};
    const finished=async req=>{if(req===first)timeline.mark('first_sessions_finished');const row=requests.get(req);if(row){try{const reply=await req.response();timeline.finish(row,{status:reply?.status()??-1,failed:!reply?.ok()});}catch{timeline.finish(row,{failed:true,error_code:3});}}};
    const failed=req=>{const text=req.failure()?.errorText??'';timeline.finish(requests.get(req),{failed:true,error_code:text.includes('ABORTED')?1:text.includes('TIMED_OUT')?2:0});};
    page.on('request',request).on('response',response).on('requestfinished',finished).on('requestfailed',failed);
    return()=>page.off('request',request).off('response',response).off('requestfinished',finished).off('requestfailed',failed);
}

// Opt-in CDP events distinguish preflight/connection delay from application work.
// URLs/request IDs are used only in this private in-memory map and never exported.
export async function observeStartupNetwork(page,timeline){
    const session=await page.context().newCDPSession(page),requests=new Map();
    let firstTimestamp,serial=0;
    const stamp=timestamp=>{if(!Number.isFinite(timestamp))return {};firstTimestamp??=timestamp;return {cdp_ms:(timestamp-firstTimestamp)*1000};};
    const facts=(event,code,extra={})=>{const row=requests.get(event.requestId);if(row)timeline.network(row.command,row.method,{request:row.serial,event_code:code,...stamp(event.timestamp),...extra});};
    session.on('Network.requestWillBeSent',event=>{
        try{const url=new URL(event.request.url),method=event.request.method;if(url.hostname!=='127.0.0.1'||!['POST','OPTIONS'].includes(method))return;
            const command=url.pathname.replace(/^\/(?:api\/)?/,'');requests.set(event.requestId,{command,method,serial:++serial});facts(event,0);
        }catch{}
    });
    session.on('Network.responseReceived',event=>{
        const timing=event.response.timing??{},extra={status:event.response.status,connection_reused:!!event.response.connectionReused};
        for(const [source,target] of [['dnsStart','dns_start_ms'],['dnsEnd','dns_end_ms'],['connectStart','connect_start_ms'],['connectEnd','connect_end_ms'],['sslStart','ssl_start_ms'],['sslEnd','ssl_end_ms'],['sendStart','send_start_ms'],['sendEnd','send_end_ms'],['receiveHeadersStart','headers_start_ms'],['receiveHeadersEnd','headers_end_ms']])if(Number.isFinite(timing[source]))extra[target]=timing[source];
        facts(event,1,extra);
    });
    session.on('Network.loadingFinished',event=>{facts(event,2);requests.delete(event.requestId);});
    session.on('Network.loadingFailed',event=>{const text=event.errorText??'';facts(event,3,{error_code:text.includes('ABORTED')?1:text.includes('TIMED_OUT')?2:0,cors_error_code:event.corsErrorStatus?1:0});requests.delete(event.requestId);});
    try{await session.send('Network.enable');}catch(error){await session.detach().catch(()=>{});throw error;}
    timeline.network('','',{event_code:4});
    return async()=>{await session.detach();requests.clear();timeline.network('','',{event_code:5});};
}

export async function startupRendererObserver(page){
    await page.evaluate(()=>{
        const facts={installed_at_ms:performance.now(),lock_wait_seen_ms:-1,lock_wait_removed_ms:-1,navigation_dom_ms:-1,first_row_dom_ms:-1,longtask_supported:false,longtask_count:0,longtask_total_ms:0,longtask_max_ms:0};
        let sawLock=false;
        const inspect=()=>{
            const at=performance.now(),lock=!!document.querySelector('[data-lock-wait]');
            if(lock&&!sawLock){sawLock=true;facts.lock_wait_seen_ms=at;}
            if(sawLock&&!lock&&facts.lock_wait_removed_ms<0)facts.lock_wait_removed_ms=at;
            if(facts.navigation_dom_ms<0&&document.querySelector('[data-landing="sessions"]'))facts.navigation_dom_ms=at;
            if(facts.first_row_dom_ms<0&&document.querySelector('[data-row^="shell/rc44-"]'))facts.first_row_dom_ms=at;
        };
        inspect();const mutations=new MutationObserver(inspect);mutations.observe(document,{subtree:true,childList:true});
        let tasks;
        const record=entries=>{for(const entry of entries){facts.longtask_count++;facts.longtask_total_ms+=entry.duration;facts.longtask_max_ms=Math.max(facts.longtask_max_ms,entry.duration);}};
        try{tasks=new PerformanceObserver(list=>record(list.getEntries()));tasks.observe({type:'longtask',buffered:true});facts.longtask_supported=true;}catch{}
        window.__khorStartupObservation=()=>{inspect();mutations.disconnect();if(tasks){record(tasks.takeRecords());tasks.disconnect();}return facts;};
    });
    return()=>page.evaluate(()=>window.__khorStartupObservation?.()??{observation_missing:true});
}

export async function checkInstalledReads(nativePage, {startWeb, out, build, cli, root, helper,
    scheduler, python, env, guiPid, launchMs, seconds=1800}) {
    assert(process.env.GITHUB_ACTIONS==='true' && process.platform==='win32');
    const marker=JSON.parse(await readFile(join(root,'rc44-fixture.json'),'utf8'));
    assert(marker.scope==='rc44-isolated-read-fixture-v1' && marker.candidate===build.sha);
    assert.equal(marker.seed.seeded,139);
    const expected=Array.from({length:marker.seed.seeded},(_,n)=>
        'shell/rc44-'+marker.instance+'-'+String(n).padStart(4,'0'));
    const bridge=await nativePage.evaluate(()=>window.__KHOR_WINDOW_TRANSPORT__);
    assert(/^http:\/\/127\.0\.0\.1:\d+$/.test(bridge.url) && bridge.token);
    let phase='starting';
    const readings=[], events=[], renderSamples=[], noncommits=[], faults=[], pending=new Set(), monitors=[];
    async function observe(page,window) {
        const requests=new WeakMap();
        const seen=new Set();
        const normal=()=>phase.startsWith('single_') || phase.startsWith('double_');
        function request(req) {
            if (req.method()==='POST' && /\/(?:api\/)?sessions$/.test(new URL(req.url()).pathname))
                requests.set(req,{window,phase,start:now()});
        }
        function failed(req) {
            const record=requests.get(req);
            if(record){
                const reason=req.failure()?.errorText??'';
                const request_error_code=reason.includes('ABORTED')?1:reason.includes('TIMED_OUT')?2:reason.includes('CONNECTION_REFUSED')?3:reason.includes('CONNECTION_RESET')?4:0;
                readings.push({...record,at:now(),ok:false,failed:true,failure_code:1,request_error_code});
            }
        }
        async function response(req) {
            const record=requests.get(req);
            if(!record) return;
            let ok=false, stale=true, rows=0,status=-1,failure_code=0,error_type_code=-1,step=2,refusal={};
            try {
                const result=await req.response();
                status=result?.status()??-1;
                if(result?.ok()) {
                    step=3;
                    const ids=(await result.json()).map(row=>row.id);
                    const unique=new Set(ids); rows=ids.length;
                    ok=unique.size===ids.length && expected.every(id=>unique.has(id));
                    if(!ok)failure_code=4;
                }else {
                    failure_code=2;
                    refusal=await readRefusalSignal(result);
                }
                step=5;
                stale=await page.evaluate(()=>document.body.innerText.includes('document transfer state busy') ||
                    /Couldn.t refresh sessions|Can.t reach khor on this machine|会话刷新失败|无法连接本机/.test(document.body.innerText));
                if(normal() && stale) faults.push({window,phase,kind:'status',at:now()});
            } catch(error) {ok=false;failure_code=step;error_type_code=errorType(error);}
            const at=now();
            readings.push({...record,at,ok,stale,rows,status,failure_code,error_type_code,...refusal,duration:Math.max(0,at-record.start)});
        }
        function finished(req) {
            if(!requests.has(req)) return;
            const promise=response(req).finally(()=>pending.delete(promise));pending.add(promise);
        }
        const error=error=>faults.push({window,phase,kind:'page',at:now(),error_type_code:errorType(error)});
        page.on('request',request).on('requestfinished',finished).on('requestfailed',failed).on('pageerror',error);
        await page.evaluate(()=>window.__khorPerformance.start());
        monitors.push({
            async sample(){
                const sample=await page.evaluate(()=>window.__khorPerformance.snapshot().samples
                    .filter(s=>s.stage==='sessions.commit' || (s.stage==='sessions.read' && s.result))
                    .map(({request,duration,count,result})=>({request,duration,count,result})));
                for(const row of sample) if(!seen.has(row.request)){
                    seen.add(row.request);
                    if(row.result!=='ready') {
                        noncommits.push({window,phase,at:now(),result:row.result});
                        if(normal() && row.result!=='cancelled')faults.push({window,phase,kind:'failed',at:now()});
                        continue;
                    }
                    if(!Number.isFinite(row.duration)||row.duration<0||!Number.isFinite(row.count)||row.count<expected.length)
                        faults.push({window,phase,kind:'commit',at:now()});
                    else renderSamples.push({window,phase,at:now(),duration:row.duration,count:row.count});
                }
            },
            async stop(){
                page.off('request',request).off('requestfinished',finished).off('requestfailed',failed).off('pageerror',error);
                await page.evaluate(()=>window.__khorPerformance.stop());
            }
        });
    }
    await observe(nativePage,'native');
    const command=spawn(python,[scheduler,'--root',root,'--cli',cli,'--helper',helper,'--gui-owned-readers',
        '--backend-url',bridge.url,'--transport','window','--gui-pid',String(guiPid),
        '--evidence-dir',out,'--single-seconds',String(seconds),'--stress-seconds',String(seconds)],
        {env:{...env,RC44_API_TOKEN:bridge.token},stdio:['ignore','ignore','inherit']});
    const exited=new Promise(resolve=>{command.once('exit',resolve);command.once('error',()=>resolve(-1));});
    let web=null,offset=0,nextSample=0,nextNavigation=Infinity;
    const file=join(out,'read-stability.jsonl');
    async function tick(){
        let source;
        try {source=await readFile(file,'utf8');} catch(e){if(e.code==='ENOENT')return;throw e;}
        const end=source.lastIndexOf('\n')+1;
        const active=source.slice(offset,end).split('\n').filter(Boolean);offset=end;
        for(const entry of active) {
            const {operation,phase:next}=JSON.parse(entry);
            if(phase!==next){
                for(const m of monitors) await m.sample();
                phase=next;
            }
            if(!['phase_begin','phase_end','navigation_depart','navigation_return','lock_held','lock_released'].includes(operation))continue;
            events.push({operation,phase,at:now()});
            if(phase.startsWith('double_') && !web){
                web=await startWeb();await navigate(web,'sessions');await observe(web,'web');
                nextNavigation=now()+30_000;
            }
            if(operation==='navigation_depart') await navigate(nativePage,'devices');
            if(operation==='navigation_return') await navigate(nativePage,'sessions');
        }
        if(now()>nextNavigation && phase.startsWith('double_')){
            await navigate(nativePage,'devices');await delay(500);await navigate(nativePage,'sessions');
            nextNavigation=now()+30_000;
        }
        if(now()>nextSample) {
            for(const m of monitors) await m.sample();
            nextSample=now()+5000;
        }
    }
    let code;
    try {
        while(command.exitCode===null && command.signalCode===null && command.pid){
            await tick();await delay(phase==='forced_lock_22s'?80:500);
        }
        code=await exited;await tick();
        for(const m of monitors) {await m.sample();await m.stop();}
        await Promise.all([...pending]);
    } finally {
        if(command.exitCode===null && command.signalCode===null) command.kill();
        await writeFile(join(out,'window-observations.json'),JSON.stringify({build,readings,renderSamples,noncommits,events,faults}));
    }
    const result=assessReadStability({readings,renderSamples,events,faults,launchMs,seconds});
    await writeFile(join(out,'window-results.json'),JSON.stringify({...result,build,backgroundExit:code},null,2));
    assert.equal(code,0,'independent CLI, locking and draft checks');
    if(seconds>=1800)assert(result.passed,JSON.stringify(result.failures));
    else assert(readings.some(r=>r.ok && r.window==='native') && readings.some(r=>r.ok && r.window==='web'));
}
