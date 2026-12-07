// Production composer/search/form consumers, with the real app styles.
import assert from 'node:assert/strict';
import path from 'node:path';
import {mkdir} from 'node:fs/promises';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';
const root=fileURLToPath(new URL('..',import.meta.url));
const out=process.env.KHOR_GLISSE_BUSINESS_OUT||'/Volumes/disk0/Khor/caches/tmp/glisse-business';
await mkdir(out,{recursive:true});
const server=await createServer({root,configFile:path.join(root,'vite.config.ts'),cacheDir:path.join(out,'vite-cache'),server:{port:0,host:'127.0.0.1'},optimizeDeps:{entries:['scripts/fixtures/glisse-business.tsx']},plugins:[{name:'business-fixture',configureServer(s){s.middlewares.use((req,res,next)=>{
 if(req.url!='/business-proof')return next();res.setHeader('Content-Type','text/html');res.end('<!doctype html><html data-theme="dark"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><body><div id="root"></div><script type="module">import R from "/@react-refresh";R.injectIntoGlobalHook(window);window.$RefreshReg$=()=>{};window.$RefreshSig$=()=>type=>type;window.__vite_plugin_react_preamble_installed__=true;</script><script type="module" src="/scripts/fixtures/glisse-business.tsx"></script></body></html>');
 });}}]});
await server.listen();
const port=server.httpServer.address().port;
try{for(const engine of ['chromium','webkit']){
 const browser=await(engine==='chromium'?chromium:webkit).launch({headless:true,...(engine==='chromium'?{channel:'chrome'}:{})});
 try{for(const mobile of [false,true]){
  const page=await browser.newPage({viewport:mobile?{width:390,height:844}:{width:1100,height:900},isMobile:mobile,hasTouch:mobile,deviceScaleFactor:mobile?3:1}),errors=[];
  page.on('pageerror',e=>{errors.push(e.message);console.error(engine,e.message)});
  await page.goto(`http://127.0.0.1:${port}/business-proof`);
  const state=async()=>JSON.parse(await page.locator('[data-readout]').textContent());
  await page.locator('[data-readout]').waitFor();
  const draft=page.getByRole('textbox',{name:'Draft',exact:true});await draft.focus();
  const send=page.locator('[data-compose-proof]').getByRole('button',{name:'发送',exact:true});
  await send.click();assert.equal((await state()).sent,1);assert(await draft.evaluate(el=>document.activeElement===el),'send keeps the editor focused');
  assert.equal(await send.evaluate(el=>Math.round(el.getBoundingClientRect().height)),mobile?36:32,'composer actions retain the existing inner geometry');
  assert.equal(await page.locator('[data-compose-proof]').getByRole('button',{name:'添加到对话',exact:true}).evaluate(el=>el.classList.contains('lg-glass')),false,'add is quiet inside the shared composer');
  await page.locator('[data-chat-stop]').click();assert.equal((await state()).stopped,1);
  await page.locator('[data-compose-proof] button').filter({has:page.locator('svg')}).first().click();assert.equal((await state()).added,1);
  assert.equal(await page.locator('[data-busy-proof] button').getAttribute('aria-busy'),'true');
  assert(await page.locator('[data-busy-proof] button').isDisabled());
  const search=page.getByRole('searchbox',{name:'Content search',exact:true});await search.fill('中文');
  await search.dispatchEvent('keydown',{key:'Enter',isComposing:true});assert.equal((await state()).entered,0,'IME confirmation is not a search action');
  await search.press('Enter');assert.equal((await state()).entered,1);
  await page.locator('.content-search-field').getByRole('button',{name:'Clear',exact:true}).click();assert.equal((await state()).query,'');assert(await search.evaluate(el=>document.activeElement===el),'native clear keeps editing focus');
  const imported=page.getByRole('searchbox',{name:'Import search',exact:true});await imported.fill('remote');await page.locator('[data-import-find]').getByRole('button',{name:'Clear',exact:true}).click();assert.equal((await state()).importQuery,'');
  await page.getByRole('checkbox',{name:'Agree',exact:true}).click();await page.getByRole('button',{name:'确认',exact:true}).click();assert.deepEqual((await state()).answer,{action:'accept',content:{agree:true}});
  await page.getByRole('button',{name:'Axis',exact:true}).click();
  const choices=page.getByRole('radiogroup',{name:'Axis',exact:true});await choices.getByRole('radio',{name:'CPU',exact:true}).click();
  assert.equal(await choices.getByRole('radio',{name:'CPU',exact:true}).getAttribute('aria-checked'),'true');
  await page.keyboard.press('Escape');
  const details=page.locator('[data-composer-attachment-details]'),owner=await details.elementHandle();
  assert.equal(await details.locator('[data-app-glass-layer]').count(),0,'closed attachments do not register invisible glass lenses');
  await page.locator('[data-composer-attachment-preview]').click();await details.waitFor({state:'visible'});
  assert.equal(await details.locator('[data-app-glass-layer]').count(),1);assert(await details.evaluate((el,before)=>el===before,owner),'expansion preserves the measured DOM owner');
  await page.locator('[data-composer-attachment-preview]').click();await page.waitForFunction(()=>!document.querySelector('[data-composer-attachment-details] [data-app-glass-layer]'));
  assert.deepEqual(errors,[]);await page.screenshot({path:path.join(out,`${engine}-${mobile?'touch':'desktop'}.png`)});await page.close();
 }}finally{await browser.close()}
}console.log('PASS production composer actions/focus/loading, SDK geometry under app styles, search clear/IME and agent boolean form in Chromium/WebKit desktop and touch');}finally{await server.close()}
