import assert from 'node:assert/strict';
import path from 'node:path';

/** Only the transport response is faulted; production polling, error classes,
 * navigation and retained rows stay mounted in the complete App. */
export async function checkSessionReadErrors(browser,{port,report,engine}){
 const context=await browser.newContext({viewport:{width:1400,height:900}}),page=await context.newPage(),errors=[],evidence={};
 page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
 const captions=()=>page.locator('[data-region-caption]:visible').allTextContents();
 try{
  await page.goto(`http://127.0.0.1:${port}/app/?scene=list&data=fixture`);
  await page.locator('[data-list] [data-row]').first().waitFor();
  evidence.initialRows=await page.locator('[data-list] [data-row]').count();
  await page.evaluate(()=>{
   const original=window.fetch;
   window.__sessionReadFault='busy';
   window.fetch=async(input,...args)=>{
    const url=new URL(typeof input==='string'?input:input instanceof URL?input.href:input.url,location.href);
    if(url.pathname==='/api/sessions'){
     if(window.__sessionReadFault==='busy')return Response.json('document transfer state busy',{status:503});
     if(window.__sessionReadFault==='transport')throw new TypeError('fixture transport unavailable');
    }
    return original(input,...args);
   };
  });
  await page.waitForFunction(()=>window.__sessionReadError?.includes('document transfer state busy'));
  await page.waitForFunction(()=>[...document.querySelectorAll('[data-region-caption]')].some(node=>node.getClientRects().length&&node.textContent.trim()));
  evidence.busyCaptions=await captions();
  assert(evidence.busyCaptions.some(text=>text.includes('document transfer state busy')),'A busy document read stays a session refresh error');
  assert(!evidence.busyCaptions.some(text=>text.includes('无法连接本机')),'Local admission is not a transport outage');
  assert.equal(await page.locator('[data-list] [data-row]').count(),evidence.initialRows,'A failed refresh retains the last session rows');
  await page.getByRole('tab',{name:'机器',exact:true}).first().click();
  await page.getByRole('heading',{name:'机器',exact:true}).first().waitFor();
  evidence.machineCaptions=await captions();
  assert(!evidence.machineCaptions.some(text=>/document transfer state busy|会话刷新失败|无法连接本机/.test(text)),'A session read failure does not become another resource\'s status');
  assert(await page.evaluate(()=>window.__sessionReadError.includes('document transfer state busy')),'Navigation does not hide the stored failure by pretending the read succeeded');
  await page.evaluate(()=>window.__sessionReadFault='transport');
  await page.waitForFunction(()=>window.__sessionReadError?.includes('无法连接本机'));
  await page.waitForFunction(()=>[...document.querySelectorAll('[data-region-caption]')].some(node=>node.getClientRects().length&&node.textContent.includes('无法连接本机')));
  evidence.transportCaptions=await captions();
  await page.evaluate(()=>window.__sessionReadFault='healthy');
  await page.waitForFunction(()=>window.__sessionReadError===undefined);
  await page.waitForFunction(()=>![...document.querySelectorAll('[data-region-caption]')].some(node=>node.getClientRects().length&&node.textContent.includes('无法连接本机')));
  await page.screenshot({path:path.join(report,`session-read-errors-${engine}.png`)});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`session-read-errors-${engine}-failure.png`)}).catch(()=>{});}
 finally{await context.close();}
 return{name:`session-read-errors-${engine}`,evidence,errors,passed:errors.length===0};
}
