// Actual ListPane integration: one SDK edge, one native scroll port.
import assert from 'node:assert/strict';
import {mkdir, writeFile} from 'node:fs/promises';
import path from 'node:path';
import {chromium, webkit} from 'playwright-core';

const origin = process.env.LAB_ORIGIN ?? 'http://127.0.0.1:24999';
assert(['localhost', '127.0.0.1'].includes(new URL(origin).hostname), 'Use an isolated frontend Lab');
const report = process.env.LAB_REPORT ?? '/Volumes/disk0/Khor/caches/tmp/glisse-scroll-area';
await mkdir(report, {recursive:true});
const results = [];
for (const [engine, driver] of [['chromium', chromium], ['webkit', webkit]]) {
  const browser = await driver.launch({headless:true, ...(engine === 'chromium' && process.env.PLAYWRIGHT_CHROMIUM_CHANNEL!=='' ? {channel:'chrome'} : {})});
  try {
    for (const width of [390, 1280]) for (const theme of ['light', 'dark']) {
      const context = await browser.newContext({viewport:{width,height:844},deviceScaleFactor:width===390?3:1,isMobile:width===390,hasTouch:width===390,colorScheme:theme});
      try {
        const page = await context.newPage(), errors = [];
        page.on('pageerror', error => errors.push(error.message));
        await page.route('**/lab/runtime*', route => route.fulfill({
          json:{mode:'frontend',scene:'workspaces',tree:'browser-check',revision:'one'}
        }));
        await page.goto(origin + '/app/?scene=workspaces&machines=60&theme=' + theme);
        await page.locator('[data-ws-row]:visible').first().waitFor();
        assert(await page.evaluate(() => '__KHOR_LAB__' in window));
        assert(await page.locator('[data-glisse-scroll-edges]').count(), 'ListPane must hand its edge to ScrollArea');
        const port = page.locator('[data-glisse-scroll-edges]:visible').first();
        await port.waitFor();
        const geometry = async () => port.evaluate(element => {
          const area = element.parentElement, viewport = area.parentElement;
          const owner = element.closest('[data-band-over]'), head = owner?.querySelector('[data-band-sdk]');
          if (!head) throw Error('List has no SDK-owned title');
          const box = node => {const r=node.getBoundingClientRect();return {top:r.top,bottom:r.bottom,height:r.height,width:r.width};};
          const style = getComputedStyle(element), edge = area.querySelector(':scope > .lg-scroll-edge');
          return {head:box(head),port:box(element),padding:parseFloat(style.paddingTop),
            bar:area.hasAttribute('data-bar'),edgeBar:edge.hasAttribute('data-bar'),
            legacyPad:element.style.getPropertyValue('--band-pad'),
            outerMask:getComputedStyle(viewport).maskImage,
            legacyHeader:getComputedStyle(head,'::before').content,
            surfaceFilter:getComputedStyle(area).filter,
            edgeDisplay:getComputedStyle(edge).display,
            layers:[...edge.children].map(node=>{const css=getComputedStyle(node);return {blur:css.backdropFilter||css.webkitBackdropFilter,opacity:Number(css.opacity)};}),
            wash:getComputedStyle(edge,'::after').content,
            soften:area.dataset.soften,top:element.scrollTop,range:element.scrollHeight-element.clientHeight};
        });
        await page.waitForFunction(() => document.querySelector('[data-band-sdk]'));
        const before = await geometry();
        assert(before.bar && before.edgeBar, 'Public bar prop must reach both ScrollArea and its edge');
        assert.equal(before.legacyPad, '', 'Do not count the SDK bar padding twice');
        assert(Math.abs(before.padding-before.head.height)<1, JSON.stringify(before));
        assert(Math.abs(before.port.top-before.head.top)<1, 'Content runs behind the actual title');
        assert.equal(before.outerMask, 'none', 'No legacy outer viewport mask');
        assert.equal(before.legacyHeader, 'none', 'No second Khor backdrop filter');
        assert.equal(before.wash, 'none', 'A title bar must not paint the unbarred edge tint');
        assert(before.range > 600, 'Real long list must scroll');
        await port.evaluate(element => {element.scrollTop=180;});
        await page.waitForFunction(() => document.querySelector('[data-glisse-scroll-edges]')?.parentElement.hasAttribute('data-under'));
        const scrolled = await geometry();
        assert.equal(scrolled.top, 180);
        assert.equal(scrolled.range, before.range);
        assert.equal(scrolled.soften, engine === 'webkit' ? 'backdrop' : 'filter', 'Use the SDK engine-specific edge');
        assert.equal(scrolled.surfaceFilter,'none','Never rasterize the whole list to soften its header');
        assert.equal(scrolled.edgeDisplay,'block','Keep the native edge visible under the bar');
        assert(scrolled.layers.length>1 && scrolled.layers.every(layer=>/blur\(/.test(layer.blur)&&layer.opacity>0),'Keep progressive edge blur');
        assert.equal(scrolled.outerMask, 'none');
        assert.equal(scrolled.legacyHeader, 'none');
        // Search and cancellation must keep the same native viewport and position.
        const saved = await port.elementHandle();
        await page.locator('[data-search-open]:visible').first().click();
        await page.locator('[data-pane-search]:visible').first().fill('no-workspace-matches-this');
        await page.locator('[data-search-close]:visible').click();
        await page.waitForFunction(() => Math.abs((document.querySelector('[data-glisse-scroll-edges]')?.scrollTop ?? 0)-180)<1);
        assert(await saved.evaluate(element => element===document.querySelector('[data-glisse-scroll-edges]')), 'Search retains the actual scroll port');
        assert.equal(await page.locator('html').getAttribute('data-glisse-refraction'), 'off', 'Unified C native frosting stays active');
        assert.deepEqual(errors, []);
        await page.screenshot({path:path.join(report, `${engine}-${width}-${theme}.png`)});
        results.push({engine,width,theme,before,scrolled,errors});
        console.log(`PASS ${engine} ${width} ${theme}: SDK edge only, bar depth, scroll/search retention`);
      } finally { await context.close(); }
    }
  } finally { await browser.close(); }
}
await writeFile(path.join(report,'results.json'), JSON.stringify(results,null,2));
