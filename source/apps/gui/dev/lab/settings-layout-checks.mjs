import assert from 'node:assert/strict';
import path from 'node:path';
import {checkSettingsNavigationGuards} from './settings-navigation-guard-checks.mjs';

/** Real settings Sidebar + page Toolbar, inline editing and local storage. */
export async function checkSettingsLayout(browser,{port,report,width=1280,theme='dark',engine}) {
 const mobile=width<500,name=`settings-layout-${engine}-${width}-${theme}`;
 const context=await browser.newContext({viewport:{width,height:900},isMobile:mobile,hasTouch:mobile});
 const page=await context.newPage(),errors=[],evidence={};page.setDefaultTimeout(12000);
 page.on('pageerror',error=>errors.push(String(error.stack??error)));
 const environment={platform:mobile?'ios':'desktop',theme,material:'frost',opacity:60,background:theme,keyboard:0,safeTop:0,safeBottom:0};
 // Glisse can retain a painted, inert copy during a press transition.
 const back=()=>page.getByRole('button').and(page.locator('[data-more-back]')).click();
 const api=command=>page.evaluate(async command=>(await fetch('/api/'+command,{method:'POST',body:'{}'})).json(),command);
 const showCategories=async()=>{if(mobile&&!await page.locator('[data-settings-navigation]:visible').count())await back();};
 const exitSettings=async()=>{await showCategories();await page.getByRole('tab',{name:'机器',exact:true}).click();};
 const pick=async key=>{
  await showCategories();
  const navigation=page.locator('[data-settings-navigation]:not([inert] *):visible');
  await navigation.locator(`[data-more-open="${key}"]:not([inert] *)`).click();
  await page.locator(`[data-more-page="${key}"]:visible`).waitFor();
 };
 try {
  await page.goto(`http://127.0.0.1:${port}/app/?scene=devices&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
  await page.locator('[data-nav-more]:visible,[data-rail-more]:visible').first().click();
  await page.locator('[data-nav-more-page]:visible').click();
  const navigation=page.locator('[data-settings-navigation]:visible');await navigation.waitFor();
  assert.equal(await navigation.locator('[data-more-group]').count(),3,'Categories retain their three Sidebar groups');
  assert.equal(await navigation.locator('[data-more-open]').count(),8);
  if(!mobile){assert.equal(await navigation.locator('xpath=ancestor::*[@data-app-sidebar]').count(),1,'Settings retain the main app Sidebar');assert.equal(await page.locator('[data-settings-window-head] [data-more-back]:visible').count(),0,'Root settings pages have no redundant back control');assert.equal(await page.locator('[data-rail-more]').getAttribute('data-on'),'true','More remains highlighted');}
  assert.equal(await navigation.locator('[data-on=true]').count(),mobile?0:1,'Only the desktop Sidebar selects a category; narrow entries navigate');
  evidence.navigation=await navigation.evaluate(root=>({items:root.querySelectorAll('[data-more-open]').length,groups:root.querySelectorAll('[data-more-group]').length}));
  await pick('workspace');
  assert.equal(await page.locator('[data-settings-window-head]:visible').count(),mobile?1:0,'Only the narrow category needs its own navigation head');
  await showCategories();
  const workspace=page.locator('[data-more-open="workspace"]:visible');await workspace.focus();await page.keyboard.press('ArrowDown');
  assert(await page.locator('[data-more-open="appearance"]:visible').evaluate(node=>node===document.activeElement),'SDK Sidebar owns directional navigation');
  await page.keyboard.press('Enter');await page.locator('[data-more-page="appearance"]:visible').waitFor();
  await page.screenshot({path:path.join(report,name+'-navigation.png')});
  await exitSettings();await page.locator('[data-settings-shell]').waitFor({state:'detached'});
  await page.locator('[data-nav-more]:visible,[data-rail-more]:visible').first().click();await page.locator('[data-nav-more-page]:visible').click();
  if(mobile)await pick('appearance');else await page.locator('[data-more-page="appearance"]').waitFor();
  await pick('session');
  const section=page.locator('[data-more-page="session"]:visible');
  assert.equal(await page.locator('[data-settings-window-head]:visible').count(),mobile?1:0,'Desktop category roots omit a redundant title row');
  await section.locator('[data-setting-row-name="term-key-row"]').click();
  const keys=page.locator('[data-key-row-settings]:visible');await keys.waitFor();
  assert.equal(await page.locator('dialog[open]').count(),0,'Settings editing stays in the same content pane');
  await page.locator('[data-settings-toolbar] [data-key-row-add]:visible').click();await keys.locator('[data-key-entry-editor]').waitFor();
  evidence.editor=await keys.evaluate(node=>{const owner=node.closest('[data-more-page]'),body=owner.querySelector('[data-settings-scroll]'),form=node.querySelector('form');return {pane:owner.clientWidth,body:body.clientWidth,scroll:body.scrollWidth,column:node.clientWidth,form:form.getBoundingClientRect().width};});
  assert(evidence.editor.scroll<=evidence.editor.body+1&&Math.abs(evidence.editor.form-evidence.editor.column)<=1,'Key editor fills the shared reading column without horizontal overflow');
  await keys.locator('[data-skbtn="{Enter}"]').click();
  await keys.locator('[data-key-entry-name]').fill('Lab shortcut');
  await page.screenshot({path:path.join(report,name+'-editor.png')});
  const save=page.locator('[data-key-entry-save]:visible');await save.waitFor();assert(await save.isEnabled());await save.click();
  await page.locator('[data-settings-toolbar] [data-key-row-add]:visible').waitFor();assert.match(await keys.innerText(),/Lab shortcut/);
  await keys.locator('[data-key-row-edit]').filter({hasText:'Lab shortcut'}).click();
  await keys.locator('[data-key-entry-name]').fill('Unsaved shortcut');
  if(mobile)await back();else await navigation.locator('[data-more-open="workspace"]:not([inert] *)').click();
  const guard=page.locator('[data-task-discard]:visible');await guard.waitFor();
  await guard.getByRole('button',{name:'继续编辑',exact:true}).click();await guard.waitFor({state:'hidden'});await page.waitForFunction(()=>!document.querySelector('dialog[open]'));
  assert.equal(await keys.locator('[data-key-entry-name]').inputValue(),'Unsaved shortcut','Cancelling a category switch preserves the draft');
  await back();
  const discard=page.locator('[data-task-discard]:visible');await discard.waitFor();
  await discard.getByRole('button',{name:'不保存',exact:true}).click();await discard.waitFor({state:'hidden'});
  await page.waitForFunction(()=>!document.querySelector('dialog[open]'));
  await page.locator('[data-settings-toolbar] [data-key-row-add]:visible').waitFor();assert.match(await keys.innerText(),/Lab shortcut/);assert(!/Unsaved shortcut/.test(await keys.innerText()));
  await page.screenshot({path:path.join(report,name+'-keys.png')});
  if(!mobile){
   await keys.locator('[data-key-row-edit]').filter({hasText:'Lab shortcut'}).click();
   await keys.locator('[data-key-entry-name]').fill('Discard on category switch');
   await navigation.locator('[data-more-open="workspace"]').click();
   await discard.waitFor();await discard.getByRole('button',{name:'不保存',exact:true}).click();
   await page.locator('[data-more-page="workspace"]').waitFor();
   await pick('session');await page.locator('[data-setting-row-name="term-key-row"]').click();
   await page.locator('[data-settings-toolbar] [data-key-row-add]:visible').waitFor();assert.match(await keys.innerText(),/Lab shortcut/);
  }
  await page.keyboard.press('Escape');await page.locator('[data-setting-row-name="term-key-row"]').waitFor();
  await pick('about');
  await page.locator('[data-more-fact="store-path"]').waitFor();assert.match(await page.locator('[data-more-page="about"]').innerText(),/Khor 数据目录/);
  await page.screenshot({path:path.join(report,name+'-about.png')});
  await pick('store');
  const store=page.locator('[data-store]:visible');await store.waitFor();
  const devices=await api('devices');const here=devices.find(device=>device.me);assert(here);
  assert.equal(await store.getAttribute('data-store-machine'),here.name,'Storage is this installation, even when other devices exist');
  assert.equal(await store.locator('[data-store-machine-pick]').count(),0,'Remote machines are browsed elsewhere');
  evidence.store={machine:here.name,deviceCount:devices.length};
  const search=store.locator('[data-side-find-field]');await search.fill('filter');await search.press('Escape');assert.equal(await search.inputValue(),'','The search field handles Escape before settings navigation');assert(await page.locator('[data-settings-shell]').isVisible());
  if(mobile){
   await pick('about');await page.setViewportSize({width:320,height:900});
   assert(await page.locator('[data-more-fact="store-path"]').evaluate(node=>node.getBoundingClientRect().height<=parseFloat(getComputedStyle(node).lineHeight)*2),'The data folder cannot be squeezed into a character-per-line column');
   assert(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'A small screen scrolls categories without widening the document');await page.screenshot({path:path.join(report,name+'-small.png')});
  }
  await exitSettings();await page.locator('[data-settings-shell]').waitFor({state:'detached'});
  if(!mobile)assert.equal(await page.locator('[data-app-sidebar]:visible').getAttribute('aria-hidden'),null,'Leaving settings restores the app sidebar');
  evidence.navigationGuards=await checkSettingsNavigationGuards(page,{mobile,width});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
 finally{await context.close();}
 return {name,evidence,errors,passed:errors.length===0};
}
