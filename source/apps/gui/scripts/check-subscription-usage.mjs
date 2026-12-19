// Started by check-subscription-usage.py while both real GUI bridges are up.
// Only delay/failure cases intercept a response. No stored accounts or logins.
import assert from 'node:assert/strict';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {basename, join} from 'node:path';
import {createServer} from 'vite';
import {chromium, webkit} from 'playwright-core';

const [port, local, peer] = process.argv.slice(2);
assert(/^\d+$/.test(port) && [local, peer].every(id => /^[0-9a-f]{64}$/.test(id)));
const gui = process.cwd();
const fixture = mkdtempSync(join(gui, '.khor-usage-check-'));
let server;
try {
  writeFileSync(join(fixture, 'index.html'), '<div id="root"></div><script type="module" src="./probe.tsx"></script>');
  writeFileSync(join(fixture, 'probe.tsx'), `
import React from 'react';
import {createRoot} from 'react-dom/client';
import {flushSync} from 'react-dom';
import {SubscriptionUsage} from '/src/views/SubscriptionUsage';
import {gui} from '/src/gen/catalog';
window.expectedNoModels=gui.usage_no_models;
import {TooltipProvider} from '/src/components/ui/tooltip';
import '/src/styles/tokens.css';
import '/src/styles/app.css';
import '/src/styles/glisse-theme.css';
const root = createRoot(document.getElementById('root'));
window.selectHome = (home, mine) => flushSync(() => root.render(
  <TooltipProvider><SubscriptionUsage key={home} account={{mine, reading:{home,provider:'codex'}}}
    board={[]} hidden={false} /></TooltipProvider>));
`);
  server = await createServer({root:gui, cacheDir:join(fixture,'.vite'), logLevel:'error',
    optimizeDeps:{entries:[join(fixture,'index.html')]}, server:{host:'127.0.0.1',hmr:false,
      proxy:{'/api/':{target:'http://127.0.0.1:'+port, rewrite:path=>path.slice(4)}}}});
  await server.listen();
  const engines = process.env.QUALITY_ENGINES?.includes('webkit') ? [chromium,webkit] : [chromium];
  for (const engine of engines) {
    const browser = await engine.launch({headless:true});
    try {
      const page = await browser.newPage({viewport:{width:430,height:932},hasTouch:true,colorScheme:'dark'});
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      page.setDefaultTimeout(15000);
      const choose = home => page.evaluate(([id,mine])=>window.selectHome(id,mine),[home,home===local]);
      const expectModel = async name => {
        await page.locator('[data-usage-key-model="codex-'+name+'"]').first().waitFor();
        assert.equal(await page.locator('[data-usage-key-model]').count(),1);
        assert.equal(await page.locator('[data-usage-synced]').count(),Number(name==='source'));
      };
      await page.goto('http://127.0.0.1:'+server.httpServer.address().port+'/'+basename(fixture)+'/index.html');
      await page.waitForFunction(()=>!!window.selectHome);
      await choose(peer);
      await expectModel('source');
      await choose(local);
      await expectModel('viewer');

      let release;
      const held = new Promise(resolve => { release=resolve; });
      let started, finished;
      const pending = new Promise(resolve => { started=resolve; });
      const flushed = new Promise(resolve => { finished=resolve; });
      let mode='hold';
      await page.route('**/usage',async route=>{
        if (route.request().postDataJSON().home !== peer) return route.continue();
        if (mode==='hold') {
          const response=await route.fetch();
          started();
          await held;
          await route.fulfill({response});
          finished();
        } else if (mode==='missing') {
          await route.fulfill({json:{home:peer,usage:null,age_ms:null}});
        } else if (mode==='no-models'||mode==='other-models') {
          const scoped=await (await route.fetch()).json();
          assert.equal(scoped.usage.days.length,1);
          const other={...scoped.usage.days[0],category:'claude'};
          scoped.usage.days.push(other);
          const models=mode==='other-models'?[{...other,model:'unrelated'}]:[];
          await route.fulfill({json:{...scoped,usage:{...scoped.usage,models}}});
        } else if (mode==='legacy') {
          await route.fulfill({json:{models:[],days:[],unreadable:0,today:null}});
        } else await route.continue();
      });
      await choose(peer);
      await pending;
      assert.equal(await page.locator('[data-usage-chart]').count(),0,'previous machine must disappear synchronously');
      await choose(local);
      await expectModel('viewer');
      release();
      await flushed;
      await expectModel('viewer');
      mode='missing';
      await choose(peer);
      await page.locator('[data-usage-mute]').waitFor();
      mode='legacy';
      await page.getByRole('status').getByRole('button').waitFor();
      assert.equal(await page.locator('[data-usage-chart]').count(),0,'never substitute network totals');
      mode='real';
      await page.getByRole('status').getByRole('button').click();
      await expectModel('source');
      for(const coverage of ['no-models','other-models']){
        await choose(local); await expectModel('viewer');
        mode=coverage; await choose(peer);
        await page.locator('[data-usage-chart="day"]').waitFor();
        assert.equal(await page.locator('[data-usage-daily-only]').textContent(),await page.evaluate(()=>window.expectedNoModels));
        assert.equal(await page.locator('[data-usage-key-model], [data-usage-zone="stats"]').count(),0);
        const total=await page.locator('[data-usage-day-total]').evaluateAll(days=>days.reduce((n,x)=>n+Number(x.dataset.usageDayTotal),0));
        assert.equal(total,4242+13,'include cached input once and only the chosen vendor');
      }
      assert.deepEqual(errors,[]);
      console.log('PASS',engine.name(),'430px Codex local, remote, late answer, missing cache, legacy bridge, retry, days without model breakdown');
    } finally {
      await browser.close();
    }
  }
} finally {
  await server?.close();
  rmSync(fixture,{recursive:true,force:true});
}
