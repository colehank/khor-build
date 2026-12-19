import assert from 'node:assert/strict';
import {mkdtempSync, writeFileSync, rmSync, mkdirSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {basename, join} from 'node:path';
import {tmpdir} from 'node:os';
import {createServer} from 'vite';
import {chromium, webkit} from 'playwright-core';
import {listAtHome, listFocusVisible, listReadingAt} from './lib/list-scroll-position.mjs';
import {checkListScrollAnchor} from "./check-list-scroll-anchor.mjs";

checkListScrollAnchor();

const gui = fileURLToPath(new URL('..', import.meta.url));
const fixture = mkdtempSync(join(gui, '.list-scroll-check-'));
const out = join(process.env.RUNNER_TEMP || tmpdir(), 'khor-list-scroll-evidence');
mkdirSync(out, {recursive: true});
writeFileSync(join(fixture, 'index.html'), '<html data-narrow data-theme="dark"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="data:,"><div id="root"></div><script type="module" src="./probe.tsx"></script></html>');
writeFileSync(join(fixture, 'probe.tsx'), `
import React,{useState} from 'react';import {flushSync} from 'react-dom';import {createRoot} from 'react-dom/client';
import {useStableListOrder} from '/src/hooks/use-stable-list-order';
import {ListPane} from '/src/components/ListPane';import {SideList} from '/src/components/SideList';
import {TooltipProvider} from '/src/components/ui/tooltip';import {band,followScrollEdge} from '/src/lib/scroll-edge';
import '/src/styles/tokens.css';import '/src/styles/app.css';import '/src/styles/glisse-theme.css';
window.refreshes=0;window.actions=[];followScrollEdge();
const virtual=new URLSearchParams(location.search).has("virtual");
const rows=Array.from({length:virtual?1000:50},(_,i)=>({id:'session-'+i,group:i<8?'pin':'',pinned:i<8,face:{art:<span>k</span>},title:'Session '+i,sub:'Latest message '+i,find:'Session '+i,
menu:[{key:'pin',label:'置顶',run:()=>window.actions.push('pin')},{key:'delete',label:'删除',destructive:true,run:()=>window.actions.push('delete')}],onOpen:()=>{}}));
function Probe(){
const [items,setItems]=useState(rows);
const [query,setQuery]=useState('');
window.moveRow=(id,index,pinned=false)=>flushSync(()=>setItems(current=>{
  const row=current.find(row=>row.id===id);
  const next=current.filter(row=>row.id!==id);
  next.splice(index,0,pinned?{...row,group:'pin',pinned}:row);
  return next;
}));
window.filterList=setQuery;
window.refreshRow=id=>setItems(current=>current.map(row=>row.id===id?{...row,sub:'Updated reading'}:row));
return <TooltipProvider><div data-nav-host data-nav-shown className="relative flex h-screen flex-col overflow-hidden">
<div ref={band} data-band data-side-l0 className="flex h-20 flex-none items-center px-page text-title">会话</div>
<div className="relative flex min-h-0 flex-1 flex-col overflow-hidden"><ListPane mark="data-list" name="Sessions" pane={null} narrow onRefresh={async()=>{window.refreshes++;}}><SideList virtual={virtual} rows={items} query={query} label={group=>group==='pin'?'置顶':'最近'}/></ListPane></div>
</div></TooltipProvider>;
}
function OrderProbe(){
 const root=React.useRef(null);
 const [items,setItems]=useState(rows);
 window.refreshOrder=()=>flushSync(()=>setItems(current=>current.map(row=>({...row}))));
 window.expandOrder=()=>flushSync(()=>setItems(([first,...other])=>[{...first,expanded:true},...other]));
 window.insertOrder=()=>flushSync(()=>setItems(current=>[{id:'first',group:''},...current]));
 const ordered=useStableListOrder(items,root,true,'');
 return <div data-order-port style={{height:128,overflow:'auto',overflowAnchor:'none'}}>
   <div ref={root}>{ordered.map(row=><div key={row.id} data-side-row={row.id} style={{height:row.expanded?48:32}}>{row.id}</div>)}</div>
 </div>;
}
import {TabStrip} from '/src/browse/TabStrip';
import {SettingsProvider} from '/src/settings';
const app=createRoot(document.getElementById('root'));
if(location.search==='?tabs'){
 document.documentElement.removeAttribute('data-narrow');
 window.renderStrip=(active='a',ids=['a','b','c'])=>flushSync(()=>app.render(
  <SettingsProvider value={[]}><TooltipProvider><div style={{width:'100%'}}>
    <TabStrip faces={ids.map(id=>({id,label:id,path:''}))} active={active} onFocus={()=>{}} onClose={()=>{}}/>
  </div></TooltipProvider></SettingsProvider>
 ));
 window.renderStrip();
}else app.render(location.search==='?order'?<OrderProbe/>:<Probe/>);
`);

let server, browser;
const results = [];
try {
  server = await createServer({configFile: join(gui, 'vite.config.ts'), root: gui, cacheDir: join(fixture, '.vite'), optimizeDeps: {entries: [join(fixture, 'index.html')]}, server: {host: '127.0.0.1', port: 23839, strictPort: true, hmr: false}, logLevel: 'error'});
  await server.listen();
  const port = server.httpServer.address().port;
  for (const [name, engine] of [['chromium', chromium], ...(process.env.QUALITY_ENGINES?.includes('webkit') ? [['webkit', webkit]] : [])]) {
    browser = await engine.launch({headless: true, ...(name === 'chromium' && process.env.KHOR_TEST_CHROME ? {channel: 'chrome'} : {})});
    const page = await browser.newPage({viewport: {width: 390, height: 844}, isMobile: true, hasTouch: true});
    page.setDefaultTimeout(12000);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(`http://127.0.0.1:${port}/${basename(fixture)}/index.html`);
    await page.locator('[data-side-row="session-49"]').waitFor({state: 'attached'});
    const portBox = page.locator('[data-pane-body]');
    const geometry = () => portBox.evaluate(el => ({height: el.clientHeight, content: el.scrollHeight, owner: el.hasAttribute('data-band-scroll')}));
    const before = await geometry();
    assert(before.content > before.height * 2, 'the fixture must have a scrollable list');
    assert(before.owner, 'the fixed heading must own the list scroll port');
    const touch = (type, x, y, cancelable = true, target = '[data-pane-body]', count = 1) => page.evaluate(({type, x, y, cancelable, target, count}) => {
      const el = document.querySelector(target);
      const point = {identifier: 1, target: el, clientX: x, clientY: y};
      const points = type === 'touchend' || type === 'touchcancel' ? [] : Array.from({length: count}, (_, i) => i === 0 ? point : {...point, identifier: i + 1, clientX: x + 20});
      // WebKit exposes Touch but disallows constructing it. This fixture tests the DOM event boundary.
      const event = new Event(type, {bubbles: true, cancelable});
      Object.defineProperties(event, {touches: {value: points}, targetTouches: {value: points}, changedTouches: {value: [point]}});
      el.dispatchEvent(event);
      return event.defaultPrevented;
    }, {type, x, y, cancelable, target, count});
    const frame = () => page.evaluate(() => new Promise(requestAnimationFrame));

    await touch('touchstart', 200, 400);
    await touch('touchmove', 200, 330);
    await portBox.evaluate(el => {el.scrollTop = 80;});
    await touch('touchmove', 200, 430, false); await frame();
    assert.equal(await page.locator('[data-pull-host]').count(), 0, 'reversing an established native scroll must not transform its scroll port');
    assert.deepEqual(await geometry(), before, 'continuous scrolling must keep one port and stable content geometry');
    await touch('touchcancel', 200, 430);
    assert.equal(await page.evaluate(() => window.refreshes), 0);

    await portBox.evaluate(el => {el.scrollTop = 0;}); await frame();
    await touch('touchstart', 200, 200);
    assert.equal(await touch('touchmove', 200, 360), true);
    await touch('touchcancel', 200, 360); await frame();
    assert.equal(await page.evaluate(() => window.refreshes), 0, 'OS gesture cancellation must not start a refresh');
    await page.waitForFunction(() => !document.querySelector('[data-pull-host]'));
    await touch('touchstart', 200, 200); await touch('touchmove', 200, 360);
    await touch('touchstart', 200, 360, true, '[data-pane-body]', 2); await frame();
    assert.equal(await page.locator('[data-pull-host]').count(), 0, 'a second finger must release the pull transform');
    await touch('touchcancel', 200, 360);

    const row = '[data-side-row="session-1"] [data-side-open]';
    await touch('touchstart', 300, 230, true, row);
    await touch('touchmove', 150, 233, true, row);
    await touch('touchend', 150, 233, true, row); await frame();
    assert.equal(await page.locator('[data-row-revealed]').count(), 1, 'horizontal list actions must still open');
    assert.equal(await page.locator('[data-pull-host]').count(), 0);
    assert.equal(await page.locator('[data-row-revealed] [data-row-action="pin"]').count(), 1);
    assert.equal(await page.locator('[data-row-revealed] [data-row-action="delete"]').count(), 1);

    await touch('touchstart', 200, 200);
    await touch('touchmove', 200, 360);
    await touch('touchend', 200, 360);
    await page.waitForFunction(() => window.refreshes === 1 && !document.querySelector('[data-pull-host]'));
    assert.deepEqual(await geometry(), before);
    const returnTop = portBox.locator('[data-scroll-to-top]');
    assert.equal(await returnTop.count(), 0, 'return to top stays hidden near the start');
    await portBox.evaluate(el => {
      el.scrollTop = el.clientHeight * 2;
      const other = document.createElement('div');
      other.dataset.otherScroll = '';
      other.style.cssText = 'position:fixed;left:-200px;top:0;width:120px;height:80px;overflow:auto;pointer-events:none';
      other.innerHTML = '<div style="height:400px"></div>';
      document.body.append(other);
      other.scrollTop = 100;
    });
    await returnTop.waitFor();
    await page.mouse.move(0,0);
    const measureReturn = () => returnTop.evaluate(async button => {
      await new Promise(requestAnimationFrame);
      await Promise.allSettled(button.getAnimations().map(animation => animation.finished));
      const style = getComputedStyle(button);
      const glyph = getComputedStyle(button.querySelector('[data-control-icon] svg')).stroke;
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = 1;
      const ctx = canvas.getContext('2d', {willReadFrequently:true});
      const pixel = (...layers) => {
        ctx.clearRect(0, 0, 1, 1);
        for (const color of layers) {
          ctx.fillStyle = color;
          ctx.fillRect(0, 0, 1, 1);
        }
        return [...ctx.getImageData(0, 0, 1, 1).data];
      };
      const luminance = rgb => rgb.slice(0, 3).map(value => value / 255)
        .map(value => value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4)
        .reduce((sum, value, index) => sum + value * [.2126, .7152, .0722][index], 0);
      // The SDK finish/refraction is covered by material checks. This flat
      // compositing assertion uses the app's actual allowed canvas bases.
      const contrasts = ['--background','--canvas-solid'].map(name=>style.getPropertyValue(name).trim()).map(backdrop => {
        const surface = luminance(pixel(backdrop, style.backgroundColor));
        const ink = luminance(pixel(backdrop, style.backgroundColor, glyph));
        return (Math.max(ink, surface) + .05) / (Math.min(ink, surface) + .05);
      });
      return {
        alpha: pixel(style.backgroundColor)[3] / 255,
        expectedAlpha: pixel(style.getPropertyValue('--glass-control-medium-fill'))[3] / 255,
        rim: pixel(getComputedStyle(button, '::before').backgroundColor)[3],
        contrast: Math.min(...contrasts),
        blur: style.backdropFilter || style.webkitBackdropFilter,
      };
    });
    for (const theme of ['light', 'dark']) {
      await page.evaluate(scheme => { document.documentElement.dataset.theme = scheme; }, theme);
      const material = await measureReturn();
      assert(Math.abs(material.alpha - material.expectedAlpha) < 1 / 255, `${theme} scrolling control shares the global balanced glass: ${JSON.stringify(material)}`);
      assert(material.rim > 0 && material.contrast >= 4.5, `${theme} rim and arrow must stay legible: ${JSON.stringify(material)}`);
    }
    if (name === 'chromium') {
      const media = await page.context().newCDPSession(page);
      await media.send('Emulation.setEmulatedMedia', {features:[{name:'prefers-reduced-transparency',value:'reduce'}]});
      const solid = await measureReturn();
      assert.equal(solid.alpha, 1, 'reduced transparency draws a solid scrolling control');
      assert.equal(solid.blur, 'none');
      await media.send('Emulation.setEmulatedMedia', {features:[]});
      await media.detach();
    }
    assert.equal(await page.locator('[data-other-scroll]').evaluate(el => el.scrollTop), 100, 'the independent scrollport starts away from the top');
    const buttonBox = await returnTop.boundingBox();
    const viewportBox = await portBox.boundingBox();
    assert(buttonBox.y >= viewportBox.y && buttonBox.y + buttonBox.height < viewportBox.y + viewportBox.height,
      'the return control floats inside its scrollport');
    assert.deepEqual(await geometry(), before, 'revealing the control does not change the list height');
    await returnTop.focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => document.querySelector('[data-pane-body]').scrollTop === 0);
    await returnTop.waitFor({state:'detached'});
    assert.equal(await page.locator('[data-other-scroll]').evaluate(el => el.scrollTop), 100, 'the other scrollport keeps its place');
    assert.equal(await portBox.evaluate(el => document.activeElement === el), true, 'keyboard focus returns to the list');
    await page.goto(`http://127.0.0.1:${port}/${basename(fixture)}/index.html?virtual`);
    await page.locator('[data-side-row="session-0"] [data-side-open]').focus();
    assert(await page.locator('[data-side-row]').count() < 40, 'the long side list only mounts nearby rows');
    await page.keyboard.press('End');
    await page.waitForFunction(listFocusVisible, {row: 'session-999'});
    await page.keyboard.press('ArrowUp');
    await page.waitForFunction(listFocusVisible, {row: 'session-998'});
    await page.keyboard.press('Home');
    await page.waitForFunction(listAtHome);
    await page.keyboard.press('ArrowDown');
    await page.waitForFunction(listFocusVisible, {row: 'session-0'});
    await page.keyboard.press('ArrowUp');
    await page.waitForFunction(listAtHome);
    assert(await page.locator('[data-side-row]').count() < 40, 'jumping between the ends keeps the list virtual');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await portBox.evaluate(el => { el.scrollTop = 30_000; });
    // A retained End range can still be mounted after scrollTop changes.
    // Wait for the requested origin and an actually intersecting row together;
    // return its identity and offset from that same browser observation.
    const anchor = await page.waitForFunction(listReadingAt, {top: 30_000, after: 100});
    const reading = await anchor.jsonValue();
    await anchor.dispose();
    assert(reading && Number(reading.id.split('-').at(-1)) > 100, 'scrolled into the middle of the collection');
    const readingRow = page.locator(`[data-side-row="${reading.id}"]`);
    const waitForAnchor = async () => {
      try {
        await page.waitForFunction(({id, offset}) => {
          const el = document.querySelector('[data-pane-body]');
          const row = el?.querySelector(`[data-side-row="${id}"]`);
          return row && Math.abs(row.getBoundingClientRect().top - el.getBoundingClientRect().top - offset) < 2;
        }, reading);
      } catch (error) {
        const current = await portBox.evaluate((el, id) => {
          const row = el.querySelector(`[data-side-row="${id}"]`);
          return { scroll: el.scrollTop, offset: row && row.getBoundingClientRect().top - el.getBoundingClientRect().top };
        }, reading.id);
        throw new Error(`Reading position moved from ${JSON.stringify(reading)} to ${JSON.stringify(current)}`, { cause: error });
      }
    };
    await page.evaluate(id => window.refreshRow(id), reading.id);
    await readingRow.getByText('Updated reading').waitFor();
    await waitForAnchor();
    await page.evaluate(() => window.moveRow('session-900', 10));
    await waitForAnchor();
    await page.evaluate(() => window.moveRow('session-10', 0, true));
    await waitForAnchor();
    const readingButton = readingRow.locator('[data-side-open]');
    await readingButton.focus();
    await page.evaluate(id => window.filterList(id.replace('session-', 'Session ')), reading.id);
    await page.waitForFunction(() => document.querySelectorAll('[data-side-row]').length === 1);
    assert.equal(await readingButton.evaluate(el => el === document.activeElement), true, 'a still matching row retains focus when the list becomes short');
    await page.evaluate(() => window.filterList(''));
    await page.waitForFunction(() => document.querySelectorAll('[data-side-row]').length > 1);
    assert.equal(await readingButton.evaluate(el => el === document.activeElement), true, 'clearing the filter retains the focused row');
    await page.goto(`http://127.0.0.1:${port}/${basename(fixture)}/index.html?order`);
    const orderPort = page.locator('[data-order-port]');
    await orderPort.evaluate(node => new Promise(resolve => {
      node.addEventListener('scroll', () => requestAnimationFrame(() => resolve()), {once:true});
      node.scrollTop = 320;
    }));
    const reads = await orderPort.evaluate(node => {
      const bounds = node.getBoundingClientRect;
      let reads = 0;
      node.getBoundingClientRect = () => { reads++; return bounds.call(node); };
      try { for (let i=0; i<10; i++) window.refreshOrder(); }
      finally { delete node.getBoundingClientRect; }
      return reads;
    });
    assert.equal(reads, 0, 'unrelated commits must not remeasure an unchanged list');
    const pinned = page.locator('[data-side-row="session-10"]');
    const top = () => pinned.evaluate(node => node.getBoundingClientRect().top);
    const beforeExpansion = await top();
    await page.evaluate(async () => {
      window.expandOrder();
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
    });
    const initial = await top();
    assert.equal(initial, beforeExpansion + 16, 'a real resize moved the reading anchor');
    await page.evaluate(() => window.insertOrder());
    await page.locator('[data-side-row="first"]').waitFor({state:'attached'});
    assert.equal(await top(), initial, 'inserting above the reader must preserve its position');

    // History and shell updates can commit frequently while the tab strip stays put.
    await page.goto(`http://127.0.0.1:${port}/${basename(fixture)}/index.html?tabs`);
    await page.locator('[data-tab="a"]').waitFor({state:'attached'});
    const tabReads = await page.evaluate(async () => {
      await document.fonts.ready;
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const tabs = [...document.querySelectorAll('[data-tab-strip] > [data-tab]')];
      if (tabs.length !== 3) throw Error('expected three real tabs');
      let calls = 0;
      for (const tab of tabs) {
        const bounds = tab.getBoundingClientRect;
        tab.getBoundingClientRect = () => { calls++; return bounds.call(tab); };
      }
      try { for (let i=0; i<10; i++) window.renderStrip(); }
      finally { for (const tab of tabs) delete tab.getBoundingClientRect; }
      return calls;
    });
    assert.equal(tabReads, 0, 'unrelated commits must not remeasure unchanged tabs');
    await page.evaluate(() => window.renderStrip('c'));
    await page.locator('[data-tab="c"][data-on="true"]').waitFor({state:'attached'});
    await page.evaluate(() => window.renderStrip('d',['d','c','a']));
    await page.locator('[data-tab="d"][data-on="true"]').waitFor({state:'attached'});
    assert.equal(await page.locator('[data-tab="b"]').count(), 0);
    assert.deepEqual(errors, []);
    results.push({engine: name, syntheticTouchBoundary: true, geometry: before, realIphoneGesture: 'pending'});
    await browser.close(); browser = null;
  }
  console.log('List scroll UI: native ownership, direction reversal, cancellation, refresh and horizontal actions passed');
} catch (error) {
  if (browser) {
    const page = browser.contexts()[0]?.pages()[0];
    try { await page?.screenshot({path: join(out, 'failure.png')}); } catch {}
    try {
      const position = await page?.evaluate(() => {
        const port = document.querySelector('[data-pane-body]');
        const view = port?.getBoundingClientRect();
        const active = document.activeElement;
        return {scrollTop: port?.scrollTop, viewport: view && {top: view.top, bottom: view.bottom},
          scrollPadding: port && {top: getComputedStyle(port).scrollPaddingTop, bottom: getComputedStyle(port).scrollPaddingBottom},
          focusedRow: active?.closest('[data-side-row]')?.getAttribute('data-side-row'),
          focusedGroup: active?.getAttribute('data-side-group'),
          mounted: [...(port?.querySelectorAll('[data-side-row]') ?? [])].map(row => {
            const bounds = row.getBoundingClientRect();
            return {id: row.dataset.sideRow, top: bounds.top, bottom: bounds.bottom,
              intersects: !!view && bounds.bottom > view.top && bounds.top < view.bottom,
              sub: row.querySelector('[data-side-sub]')?.textContent};
          })};
      });
      writeFileSync(join(out, 'failure-position.json'), JSON.stringify(position, null, 2));
    } catch {}
  }
  throw error;
} finally {
  writeFileSync(join(out, 'report.json'), JSON.stringify(results, null, 2));
  await browser?.close(); await server?.close(); rmSync(fixture, {recursive: true, force: true});
}
