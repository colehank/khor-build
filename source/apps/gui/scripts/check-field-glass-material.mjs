// Actual App controls: unsupported media features must not discard the glass theme.
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import {chromium} from 'playwright-core';
assert(process.env.CHECK_OUT);await fs.mkdir(process.env.CHECK_OUT,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:true}),results=[];
const measure=page=>page.evaluate(()=>{
 const selectors={back:'[data-quota-register-header] [data-glass-circle]',home:'[data-subscription-home]',input:'[data-account-name]',combo:'[data-pi-account-form] [role=combobox]',popup:'[data-account-auth]',navigation:'[data-float-nav] .lg-tab-bar-glass,[data-landing-strip] .lg-tab-bar-glass'};
 return Object.fromEntries(Object.entries(selectors).map(([name,selector])=>{
  const field=[...document.querySelectorAll(selector)].find(node=>node.getBoundingClientRect().width),node=field.closest('.lg-input')??field,style=getComputedStyle(node);
  return [name,{background:style.backgroundColor,filter:style.backdropFilter||style.webkitBackdropFilter,within:node.hasAttribute('data-within'),rim:node.hasAttribute('data-rim'),outline:style.outlineStyle}];
 }));
});
try{for(const width of (process.env.FIELD_WIDTHS??'390,1200').split(',').map(Number))for(const theme of (process.env.FIELD_THEMES??'dark,light').split(',')){
 const page=await browser.newPage({viewport:{width,height:850},isMobile:width<600,hasTouch:width<600,colorScheme:theme}),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(error.message));
 const result={width,theme};
 try{
  await page.goto('http://127.0.0.1:25000/?scene=quota&data=fixture');await page.locator('[data-pane-new]:visible').first().click();
  const combo=page.locator('[data-pi-account-form]').getByRole('combobox').first();await combo.fill('anthropic');await page.locator('[data-choice-option="anthropic"]').click();await page.locator('.lg-combobox-card').waitFor({state:'hidden'});await page.mouse.move(width-1,400);await combo.blur();
  result.normal=await measure(page);
  // An unknown media feature makes the whole negated condition unknown, not true.
  // Alias only App sheets; the pinned SDK and browser remain unmodified.
  const changed=await page.evaluate(()=>{window.__fieldGlassSheets=[];for(const sheet of document.querySelectorAll('style:not(#glisse-styles)')){const text=sheet.textContent;if(!text.includes('prefers-reduced-transparency'))continue;window.__fieldGlassSheets.push([sheet,text]);sheet.textContent=text.replaceAll('prefers-reduced-transparency','khor-unsupported-transparency');}return window.__fieldGlassSheets.length;});assert(changed>0);
  result.unsupported=await measure(page);await page.screenshot({path:process.env.CHECK_OUT+`/unsupported-${width}-${theme}.png`});
  for(const [name,material]of Object.entries(result.unsupported))assert.equal(material.background,result.unsupported.back.background,`${name}: unsupported media must keep the same material as Back`);
  for(const [name,material]of Object.entries(result.normal))assert.equal(material.background,result.normal.back.background,`${name}: normal glass tint matches Back`);
  for(const name of ['input','combo','popup'])assert.equal(result.unsupported[name].filter,result.unsupported.back.filter,`${name}: the SDK frost/finish matches Back`);
  await page.locator('[data-account-auth]').click();const surface=page.locator('[data-popup-menu]:visible > .lg-menu-surface');await surface.waitFor();result.menu=await surface.evaluate(node=>({background:getComputedStyle(node).backgroundColor,filter:getComputedStyle(node).backdropFilter}));assert(result.menu.filter.includes('blur('),'an independent menu still frosts its backdrop');await page.keyboard.press('Escape');
  await page.evaluate(()=>{for(const [sheet,text]of window.__fieldGlassSheets)sheet.textContent=text;});
  const cdp=await page.context().newCDPSession(page);result.accessibility={};
  for(const [name,value]of [['prefers-reduced-transparency','reduce'],['prefers-contrast','more']]){
   await cdp.send('Emulation.setEmulatedMedia',{features:[{name:'prefers-color-scheme',value:theme},{name,value}]});
   const materials=await measure(page);result.accessibility[name]=materials;
   assert(Object.values(materials).every(material=>material.filter==='none'),`${name}: SDK accessibility keeps frost disabled`);
   if(name==='prefers-contrast')assert(Object.values(materials).every(material=>material.outline==='solid'),'SDK high-contrast outlines remain');
  }
  assert.deepEqual(errors,[]);result.ok=true;
 }catch(error){result.ok=false;result.error=error.message;result.errors=errors;await page.screenshot({path:process.env.CHECK_OUT+`/failed-${width}-${theme}.png`});}
 results.push(result);await page.close();
}}finally{await browser.close();}
await fs.writeFile(process.env.CHECK_OUT+'/results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results.map(({width,theme,ok,error})=>({width,theme,ok,error}))));if(results.some(result=>!result.ok))process.exitCode=1;
