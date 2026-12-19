// Controlled component diagnosis; no native keyboard or Safari acceptance.
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {readFileSync,writeFileSync,mkdirSync,mkdtempSync,statfsSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {createHash} from 'node:crypto';
import {fileURLToPath} from 'node:url';
import {join} from 'node:path';
import {chromium,webkit} from 'playwright-core';

const gui=fileURLToPath(new URL('..',import.meta.url));
const scenarios=process.env.COMPOSE_SCENARIOS??'all';
assert(['all','parent','transitions','disclosure'].includes(scenarios),'Unknown COMPOSE_SCENARIOS');
const transitionsOnly=scenarios==='transitions',disclosureOnly=scenarios==='disclosure';
const port=Number(process.env.COMPOSE_PORT??23844),base=`http://127.0.0.1:${port}`;
const engines=(process.env.COMPOSE_ENGINES??'chrome,webkit').split(',');
for(const engine of engines)assert(['chrome','webkit'].includes(engine),`Unknown engine ${engine}`);
assert.equal(new Set(engines).size,engines.length,'Duplicate engines');
const out=process.env.COMPOSE_OUT??mkdtempSync(join(tmpdir(),'khor-compose-'));mkdirSync(out,{recursive:true});
const files=['src/hooks/use-compose-layout.ts','src/hooks/use-chat-scroll.ts','src/views/Composer.tsx','src/components/SessionBar.tsx','src/styles/session-layout.css','lab/scroll-compose.tsx','lab/scroll-compose.html','scripts/check-scroll-compose.mjs'];
const hashes=()=>Object.fromEntries(files.map(file=>[file,createHash('sha256').update(readFileSync(join(gui,file))).digest('hex')]));
const report={head:execFileSync('git',['rev-parse','HEAD'],{cwd:gui,encoding:'utf8'}).trim(),files:hashes(),boundary:'Real production components/CSS; fixed parent epoch, stable/fresh log reference; browser component diagnosis only. No synthetic keyboard or native Safari claim.',results:[]};
const save=()=>writeFileSync(join(out,'results.json'),JSON.stringify(report,null,2));
const free=()=>{for(const path of [gui,out,tmpdir()]){const s=statfsSync(path);assert(s.bavail*s.bsize>=5*1024**3,`${path} below5GiB`);}};
let server,browser,log='';
try{
  free();
  server=spawn(process.execPath,['--input-type=module','-e',`import{createServer}from'vite';const s=await createServer({configFile:'vite.config.ts',cacheDir:${JSON.stringify(join(out,'vite-cache'))},server:{host:'127.0.0.1',port:${port},strictPort:true,hmr:false}});await s.listen();console.log('COMPOSE_READY');process.on('SIGTERM',async()=>{await s.close();process.exit(0)});`],{cwd:gui,env:{...process.env,KHOR_FACE_GATE:'1'},detached:true,stdio:['ignore','pipe','pipe']});
  report.server={pid:server.pid,pgid:server.pid,port,cwd:gui};save();
  for(const stream of [server.stdout,server.stderr])stream.on('data',chunk=>{log+=chunk;});
  const deadline=Date.now()+30000;while(!log.includes('COMPOSE_READY')){assert(server.exitCode===null&&Date.now()<deadline,log);await new Promise(resolve=>setTimeout(resolve,100));}
  for(const engine of engines){
    browser=await(engine==='chrome'?chromium:webkit).launch({headless:true,...(engine==='chrome'?{channel:(process.env.PLAYWRIGHT_CHROMIUM_CHANNEL??'chrome')||undefined}:{})});
    for(const size of (scenarios==='all'||disclosureOnly?['short','long']:[]))for(const virtual of [false,true]){
      free();const context=await browser.newContext({viewport:{width:402,height:714}}),page=await context.newPage();
      const result={engine,scenario:'disclosure-data-intent',size,virtual,errors:[]};report.results.push(result);page.on('pageerror',error=>result.errors.push(error.message));
      try{
        await page.goto(`${base}/lab/scroll-compose.html?disclosure=${size}&virtual=${Number(virtual)}`);
        await page.locator('[data-reasoning-toggle]').waitFor();
        await page.waitForFunction(()=>window.__composeFixture.intent().requests>0&&window.__composeFixture.intent().shown!==null);
        await page.evaluate(()=>window.__composeFixture.toBottom());await page.waitForTimeout(250);
        result.before=await page.evaluate(()=>window.__composeFixture.intent());
        assert.equal(result.before.readingLatest,true);assert.equal(result.before.following,true);
        await page.locator('[data-reasoning-toggle]').click();
        await page.waitForFunction(()=>document.querySelector('[data-reasoning-toggle]')?.getAttribute('aria-expanded')==='true');
        assert.equal(await page.locator('[data-reasoning-toggle]').getAttribute('aria-expanded'),'true');
        await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
        await page.waitForFunction(()=>[...document.querySelectorAll('[data-slot="trace-collapsible-content"]')].every(node=>
          node.getAnimations({subtree:true}).filter(animation=>Number.isFinite(animation.effect?.getComputedTiming().endTime))
            .every(animation=>animation.playState==='finished')));
        await page.waitForFunction(before=>{const now=window.__composeFixture.intent();return now.requests>before.requests&&now.shown!==before.shown;},result.before);
        result.after=await page.evaluate(()=>window.__composeFixture.intent());
        assert.equal(result.after.following,false,'the actual disclosure keeps its geometry owner');
        assert.equal(result.after.readingLatest,true,'disclosure alone does not express leaving latest');
        if(size==='long'){
          result.lateLayout=await page.evaluate(async()=>{
            const node=document.querySelector('[data-reasoning-toggle]'),scroll=document.querySelector('[data-compose-scroll]');
            const before=node.getBoundingClientRect().top,offset=scroll.scrollTop;
            // Model a delayed native/virtualizer layout write, with no wheel,
            // touch or key input granting a new reader position.
            scroll.scrollTop+=48;const written=scroll.scrollTop;
            await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
            return{before,after:node.getBoundingClientRect().top,offset,written,intent:window.__composeFixture.intent()};
          });
          assert(result.lateLayout.written-result.lateLayout.offset>40,'The delayed layout write has actual scroll room');
          assert(Math.abs(result.lateLayout.after-result.lateLayout.before)<3,
            'A layout-only scroll must preserve the inspected disclosure: '+JSON.stringify(result.lateLayout));
          assert.equal(result.lateLayout.intent.readingLatest,true,'A layout write is not new reader intent');
          const bounds=await page.locator('[data-compose-scroll]').boundingBox();await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);await page.mouse.wheel(0,-500);
          await page.waitForFunction(()=>!window.__composeFixture.intent().readingLatest);await page.waitForTimeout(600);
          result.paused=await page.evaluate(()=>window.__composeFixture.intent());await page.waitForTimeout(650);
          result.quiet=await page.evaluate(()=>window.__composeFixture.intent());
          assert.equal(result.quiet.requests,result.paused.requests,'real user upscroll pauses actual Source/Reader IO');
          assert.equal(result.quiet.shown,result.paused.shown,'paused reader did not consume a new source page');
        }
        const prior=await page.evaluate(()=>window.__composeFixture.intent());await page.evaluate(()=>window.__composeFixture.toBottom());
        await page.waitForFunction(before=>{const now=window.__composeFixture.intent();return now.requests>before.requests&&now.shown!==before.shown;},prior);
        result.resumed=await page.evaluate(()=>window.__composeFixture.intent());
        assert.equal(result.resumed.following,true);assert.equal(result.resumed.readingLatest,true);assert.deepEqual(result.errors,[]);result.status='passed';
      }catch(error){result.status='failed';result.error=error.stack??String(error);result.diagnosis=await page.evaluate(()=>({intent:window.__composeFixture.intent(),trace:window.__composeFixture.trace()})).catch(()=>null);process.exitCode=1;}
      finally{console.log(`${result.status} ${engine} disclosure=${size}`);save();await context.close();}
    }
    for(const probe of (transitionsOnly||disclosureOnly?[]:[false,true]))for(const long of [false,true])for(const reader of [false,true])for(const changeRevision of [false,true]){
      free();const context=await browser.newContext({viewport:{width:402,height:714},hasTouch:true,isMobile:false});const page=await context.newPage();
      const result={engine,version:browser.version(),probe,long,reader,changeRevision,errors:[]};report.results.push(result);page.on('pageerror',error=>result.errors.push(error.message));
      try{
        await page.goto(`${base}/lab/scroll-compose.html?probe=${Number(probe)}`);const field=page.locator('[data-composer-text]');await field.waitFor();
        await field.fill(long?'draft words '.repeat(24):'short');await field.evaluate(el=>el.blur());
        await page.evaluate(()=>window.__composeFixture.toBottom());await page.waitForTimeout(300);
        if(reader){const bounds=await page.locator('[data-compose-scroll]').boundingBox();await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);await page.mouse.wheel(0,-500);await page.waitForTimeout(350);}
        result.before=await page.evaluate(()=>window.__composeFixture.snapshot('setup'));
        assert.equal(result.before.active,'BODY');assert(reader?result.before.gap>100:Math.abs(result.before.gap)<=2,'setup establishes the selected scroll owner');
        result.after=await page.evaluate(change=>window.__composeFixture.rerender(change),changeRevision);
        result.readings=await page.evaluate(()=>window.__composeFixture.observe(600));
        assert.deepEqual(result.errors,[]);
        const visible=result.readings.filter(value=>value.reason==='after-parent-render'||value.reason==='animation-frame');
        if(reader)assert(visible.every(value=>value.first===result.before.first&&Math.abs(value.firstOffset-result.before.firstOffset)<=2),'Parent render changes the reading anchor');
        else assert(visible.every(value=>Math.abs(value.gap)<=2),'Parent render temporarily leaves the live tail');
        result.status='passed';
      }catch(error){result.status='failed';result.error=error.stack??String(error);result.diagnosis=await page.evaluate(()=>({intent:window.__composeFixture.intent(),trace:window.__composeFixture.trace()})).catch(()=>null);process.exitCode=1;}
      finally{console.log(`${result.status} ${engine} probe=${probe} long=${long} reader=${reader} freshRevision=${changeRevision}`);save();await context.close();}
    }
    for(const reader of (scenarios!=='parent'&&!disclosureOnly?[false,true]:[])){
      const context=await browser.newContext({viewport:{width:402,height:714},hasTouch:true});
      const page=await context.newPage();
      const result={engine,scenario:'draft-and-width-transitions',reader,errors:[],steps:[]};report.results.push(result);
      page.on('pageerror',error=>result.errors.push(error.message));
      try{
        await page.goto(`${base}/lab/scroll-compose.html`);const field=page.locator('[data-composer-text]');await field.waitFor();
        await field.fill('draft words '.repeat(24));await field.evaluate(el=>el.blur());
        await page.evaluate(()=>window.__composeFixture.toBottom());await page.waitForTimeout(300);
        if(reader){const b=await page.locator('[data-compose-scroll]').boundingBox();await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.wheel(0,-500);await page.waitForTimeout(350);}
        const anchor=await page.evaluate(()=>window.__composeFixture.snapshot('transition-setup'));
        for(const [name,draft,width] of [['short','short',402],['empty','',402],['long-again','draft words '.repeat(24),402],['wide','draft words '.repeat(24),700],['narrow','draft words '.repeat(24),320],['clear-narrow','',320]]){
          await page.setViewportSize({width,height:714});await field.fill(draft);await field.evaluate(el=>el.blur());await page.waitForTimeout(300);
          const value=await page.evaluate(name=>window.__composeFixture.snapshot(name),name);result.steps.push(value);
          assert.equal(await page.locator('[data-chat-box]').evaluate(el=>el.style.minHeight),'','Measurement restores inline minimum height');
          if(reader){assert.equal((await page.evaluate(()=>window.__composeFixture.intent())).following,false,'Draft and width changes must preserve reading intent even when a shorter line layout clamps at the end');if(width===402)assert(value.first===anchor.first&&Math.abs(value.firstOffset-anchor.firstOffset)<=2,'Draft height changes move the reading anchor');}
          else assert(Math.abs(value.gap)<=2,'Draft or width transition leaves the live tail');
          if(!draft)assert(value.cap<=50,'Clearing the draft restores the compact composer');
        }
        assert.deepEqual(result.errors,[]);result.status='passed';
      }catch(error){result.status='failed';result.error=error.stack??String(error);result.diagnosis=await page.evaluate(()=>({intent:window.__composeFixture.intent(),trace:window.__composeFixture.trace()})).catch(()=>null);process.exitCode=1;}
      finally{console.log(`${result.status} ${engine} draft-and-width-transitions reader=${reader}`);save();await context.close();}
    }
    if(!disclosureOnly){
      const context=await browser.newContext({viewport:{width:402,height:714}}),page=await context.newPage();
      const result={engine,scenario:'growing-text-remeasure-keeps-tail',errors:[]};report.results.push(result);
      try{
        await page.goto(`${base}/lab/scroll-compose.html`);const field=page.locator('[data-composer-text]');await field.waitFor();
        await field.fill('draft words '.repeat(24));await field.evaluate(el=>el.blur());
        await page.evaluate(()=>window.__composeFixture.toBottom());await page.waitForTimeout(300);
        result.before=await page.evaluate(()=>window.__composeFixture.snapshot('before-remeasure'));
        assert(Math.abs(result.before.gap)<=2,'Remeasure starts at the live tail');
        result.after=await page.evaluate(()=>window.__composeFixture.rerender(false));
        assert(Math.abs(result.after.gap)<=2,'Text measurement must not temporarily clamp the live tail');
        result.transitions=[];
        for(const draft of ['short','draft words '.repeat(24),'']){
          const value=await page.evaluate(value=>window.__composeFixture.draft(value),draft);result.transitions.push(value);
          assert(Math.abs(value.gap)<=2,'React draft layout must reconcile the tail before paint');
        }
        const bounds=await page.locator('[data-compose-scroll]').boundingBox();
        await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);await page.mouse.wheel(0,-300);
        await page.waitForFunction(()=>!window.__composeFixture.intent().following);
        await page.waitForTimeout(350);
        result.history=await page.evaluate(()=>{
          const box=document.querySelector('[data-compose-scroll]');box.scrollTop-=80;const chosen=box.scrollTop;
          const after=window.__composeFixture.rerender(false);return {chosen,after};
        });
        assert(Math.abs(result.history.after.top-result.history.chosen)<=2,'An unrelated React render must not undo ordinary history scrolling');
        result.status='passed';
      }catch(error){result.status='failed';result.error=error.stack??String(error);result.diagnosis=await page.evaluate(()=>({intent:window.__composeFixture.intent(),trace:window.__composeFixture.trace()})).catch(()=>null);process.exitCode=1;}
      finally{console.log(`${result.status} ${engine} growing-text-remeasure`);save();await context.close();}
    }
    if(!disclosureOnly){
      const context=await browser.newContext({viewport:{width:402,height:714}}),page=await context.newPage();
      const result={engine,scenario:'delayed-layout-scroll-and-reader-intent',errors:[]};report.results.push(result);
      page.on('pageerror',error=>result.errors.push(error.message));
      try{
        await page.goto(`${base}/lab/scroll-compose.html`);await page.locator('[data-composer-text]').waitFor();
        await page.evaluate(()=>window.__composeFixture.toBottom());await page.waitForTimeout(300);
        await page.setViewportSize({width:402,height:684});
        // The browser can restore an old offset after ResizeObserver and its
        // follow-up frame. This models that late layout scroll, not user input.
        await page.evaluate(async()=>{await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);await new Promise(resolve=>setTimeout(resolve,350));
          const box=document.querySelector('[data-compose-scroll]');box.scrollTop-=12;box.dispatchEvent(new Event('scroll'));});
        result.afterLayout=await page.evaluate(()=>window.__composeFixture.snapshot('delayed-layout'));
        assert(Math.abs(result.afterLayout.gap)<=2,'A late layout scroll must not retire the live tail');
        assert.equal(await page.evaluate(()=>window.__composeFixture.intent().following),true);
        await page.locator('[data-compose-scroll]').evaluate(box=>box.addEventListener('wheel',()=>{
          window.__composeFollowingBeforeDefault=window.__composeFixture.intent().following;
        },{once:true,passive:true}));
        const bounds=await page.locator('[data-compose-scroll]').boundingBox();
        await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);await page.mouse.wheel(0,-300);
        assert.equal(await page.evaluate(()=>window.__composeFollowingBeforeDefault),false,'Reader intent pauses following before the browser applies a wheel or resize');
        await page.waitForFunction(()=>!window.__composeFixture.intent().following);
        await page.waitForFunction(()=>{const box=document.querySelector('[data-compose-scroll]');return box.scrollHeight-box.clientHeight-box.scrollTop>100;});
        result.afterInput=await page.evaluate(()=>window.__composeFixture.snapshot('real-reader-input'));
        assert(result.afterInput.gap>100,'Real reader input still takes ownership during layout settling');
        assert.deepEqual(result.errors,[]);result.status='passed';
      }catch(error){result.status='failed';result.error=error.stack??String(error);result.diagnosis=await page.evaluate(()=>({intent:window.__composeFixture.intent(),trace:window.__composeFixture.trace()})).catch(()=>null);process.exitCode=1;}
      finally{console.log(`${result.status} ${engine} delayed-layout-scroll-and-reader-intent`);save();await context.close();}
    }
    if(!disclosureOnly)for(const input of ['pointer','space']){
      const context=await browser.newContext({viewport:{width:402,height:714}}),page=await context.newPage();
      const result={engine,scenario:'control-shrink-is-not-reader-scroll',input,errors:[]};report.results.push(result);
      page.on('pageerror',error=>result.errors.push(error.message));
      try{
        await page.goto(`${base}/lab/scroll-compose.html?control=1`);await page.locator('[data-composer-text]').waitFor();
        await page.evaluate(()=>window.__composeFixture.toBottom());await page.waitForTimeout(300);
        result.before=await page.evaluate(()=>window.__composeFixture.snapshot('before-control'));
        assert(Math.abs(result.before.gap)<=2,'Control action starts at the live tail');
        const control=page.locator('[data-lab-shrink]');
        if(input==='pointer')await control.click();else await control.press('Space');
        await page.evaluate(async()=>{await new Promise(requestAnimationFrame);await new Promise(requestAnimationFrame);});
        result.after=await page.evaluate(()=>window.__composeFixture.snapshot('after-control'));
        result.intent=await page.evaluate(()=>window.__composeFixture.intent());
        assert(result.after.total<result.before.total,'The actual action must shrink transcript layout');
        assert(Math.abs(result.after.gap)<=2,'Control layout change stays at the live tail');
        assert.equal(result.intent.following,true,'Activating a control does not express upward reading');
        assert.equal(result.intent.readingLatest,true,'A control must not pause canonical body loading');
        const bounds=await control.boundingBox();await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);await page.mouse.wheel(0,-250);
        await page.waitForFunction(()=>!window.__composeFixture.intent().readingLatest);
        assert.deepEqual(result.errors,[]);result.status='passed';
      }catch(error){result.status='failed';result.error=error.stack??String(error);console.error(result.error);process.exitCode=1;}
      finally{console.log(`${result.status} ${engine} control-shrink input=${input}`);save();await context.close();}
    }
    await browser.close();browser=null;
  }
}catch(error){report.error=error.stack??String(error);process.exitCode=1;}
finally{
  await browser?.close();if(server?.exitCode===null){process.kill(-server.pid,'SIGTERM');await new Promise(resolve=>{server.once('exit',resolve);setTimeout(()=>{if(server.exitCode===null)process.kill(-server.pid,'SIGKILL');resolve();},4000);});}
  report.finalFiles=hashes();report.changedDuringRun=files.filter(file=>report.files[file]!==report.finalFiles[file]);if(report.changedDuringRun.length)process.exitCode=1;
  writeFileSync(join(out,'server.log'),log);save();console.log(out);
}
