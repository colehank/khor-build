import assert from 'node:assert/strict';
import path from 'node:path';

/** A top file toolbar cannot reserve the phone deck's space below the reader. */
export async function checkFileInsets(browser,{port,report,engine}){
 const context=await browser.newContext({viewport:{width:1500,height:900}}),page=await context.newPage(),errors=[],evidence=[];
 page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
 const environment={platform:'desktop',theme:'dark',material:'frost',opacity:60,background:'dark',keyboard:0,safeTop:0,safeBottom:0};
 const back=()=>page.locator('[data-content-toolbar="file"] [data-content-back]:visible').click();
 try{
  await page.goto(`http://127.0.0.1:${port}/app/?scene=content&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
  const khor=page.locator('[data-side-row] [data-kind-mark="khor"]').first();await khor.waitFor();
  assert.equal(await khor.locator('[data-brand-mark="khor"]').count(),1,'Khor conversations use their line logo in the shared session mark');
  await back();
  const picker=page.locator('[data-content-picker]:visible');await picker.waitFor();
  await picker.locator('[data-file-path$="/office"]').click();
  for(const file of ['项目周报.docx','阶段汇报.pptx','验收台账.xlsx']){
   await picker.locator(`[data-file-path$="/office/${file}"]`).click();
   const office=page.locator('[data-office-preview][data-ready]:visible');await office.waitFor();
   await office.locator('canvas').first().waitFor({state:'visible'});
   const measurement=await office.evaluate(node=>{
    const host=node.closest('[data-file-page]'),frame=host.getBoundingClientRect(),r=node.getBoundingClientRect(),preview=node.closest('[data-file-preview]');
    return{format:node.dataset.officePreview,gap:frame.bottom-r.bottom,height:r.height,bottomDeck:host.hasAttribute('data-file-bottom-deck'),padding:parseFloat(getComputedStyle(preview).paddingBottom)};
   });
   evidence.push(measurement);
   assert(!measurement.bottomDeck&&measurement.padding===0&&Math.abs(measurement.gap)<=1,'Every embedded Office reader reaches the same content boundary without a phantom deck');
   await page.screenshot({path:path.join(report,`file-inset-${engine}-${measurement.format}.png`)});
   await back();await picker.waitFor();
  }
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,`file-inset-${engine}-failure.png`)}).catch(()=>{});}
 finally{await context.close();}
 return{name:`file-insets-${engine}`,evidence,errors,passed:errors.length===0};
}
