import assert from 'node:assert/strict';
import path from 'node:path';

export async function checkSessionAttention(browser, { port, report, engine, width }) {
  const context = await browser.newContext({ viewport: { width, height: 900 } });
  const page = await context.newPage(); page.setDefaultTimeout(20000);
  const errors = []; page.on('pageerror', error => errors.push(String(error)));
  const api = (command, body = {}) => page.evaluate(async ({command, body}) => {
    const response = await fetch('/api/'+command, {method:'POST',body:JSON.stringify(body)});
    if (!response.ok) throw Error(await response.text());
    return response.json();
  }, {command, body});
  try {
    await page.goto(`http://127.0.0.1:${port}/app/?scene=list&items=5&machines=3`);
    const list = page.locator('[data-list] [data-side-list]').first();
    await list.locator('[data-side-row]').first().waitFor();
    const ids = () => list.locator('[data-side-row]').evaluateAll(rows => rows.map(row => row.dataset.sideRow));
    const initial = await ids(); assert(initial.length >= 5);
    const [pinned, one, two, three, four] = initial;
    for (const id of initial) await api('__ai_preview/session-state', {id,word:'idle'});
    await api('__ai_preview/session-state', {id:two,word:'busy'});
    await api('__ai_preview/session-state', {id:three,word:'errored'});
    await api('session_draft_edit', {revision:{id:'attention-seed',key:(four.startsWith('wide/')?'khor:':'gui:')+four,text:'unsubmitted draft',at_ms:Date.now()},parents:[]});
    await page.waitForFunction(({three,two}) => {
      const rows=[...document.querySelectorAll('[data-list] [data-side-row]')].map(row=>row.dataset.sideRow);
      return rows.indexOf(three)<rows.indexOf(two);
    },{three,two});
    const draft = list.locator(`[data-side-row="${four}"] [data-session-draft]`);
    await draft.waitFor();
    assert.equal(await draft.textContent(), '[草稿] unsubmitted draft');
    assert.equal((await ids())[0],pinned,'A pinned row remains above ordinary attention');
    const before = await ids();
    const target = list.locator(`[data-side-row="${one}"]`);
    await target.scrollIntoViewIfNeeded();
    const bounds = await target.boundingBox();
    await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);await page.mouse.down();
    await api('__ai_preview/session-state',{id:one,word:'blocked'});
    await page.waitForTimeout(2600);
    assert.deepEqual(await ids(),before,'An update cannot move a row out from under a held pointer');
    await page.mouse.move(1,899);
    await page.mouse.up();
    await page.waitForFunction(({one}) => document.querySelectorAll('[data-list] [data-side-row]')[1]?.getAttribute('data-side-row')===one,{one});
    await page.screenshot({path:path.join(report,`attention-${engine}-${width}.png`)});
    // Confirm starts delivery while editing remains live; it must not send
    // a turn. Then hold the send receipt to test a newer editor revision.
    await page.goto(`http://127.0.0.1:${port}/app/?scene=gui&items=3&machines=1`);
    const input=page.locator('[data-chat-input]:visible'),send=page.locator('[data-chat-send]:not([aria-hidden=true])');await input.waitFor();
    const text=()=>input.evaluate(node=>'value' in node?node.value:node.innerText);
    await input.fill('message before upload');await api('__ai_preview/upload-mode',{mode:'delay'});
    await page.locator('[data-lab-add]:visible').click();const picker=page.locator('[data-attachment-picker]:visible');await picker.waitFor();
    await picker.locator('[data-files-input]').setInputFiles({name:'attention-race.bin',mimeType:'application/octet-stream',buffer:Buffer.from('isolated upload race')});
    await picker.locator('[data-file-picker-confirm]').click();await picker.waitFor({state:'hidden'});
    assert(await send.isDisabled(),'An incomplete confirmed transfer blocks sending');
    await input.press('End');await page.keyboard.insertText(' draft typed while uploading');
    await page.waitForFunction(()=>{const send=document.querySelector('[data-chat-send]:not([aria-hidden=true])');return send&&!send.disabled;});
    assert.match(await text(),/draft typed while uploading/,'Delivery never clears edits made while transferring');
    assert.equal((await api('__ai_preview/says')).length,0,'Finishing the transfer never submits a turn');
    await page.evaluate(()=>{
      const original=window.fetch;window.fetch=async(input,init)=>{
        const request=new Request(input,init),response=await original(input,init);
        if(new URL(request.url).pathname.startsWith('/api/chat_say'))await new Promise(resolve=>{window.__attentionAck=resolve;});
        return response;
      };
    });
    await send.click();await page.waitForFunction(()=>typeof window.__attentionAck==='function');
    await input.fill('draft typed while sending');await page.evaluate(()=>window.__attentionAck());
    await page.waitForFunction(async()=>{
      const calls=await(await fetch('/api/__ai_preview/says',{method:'POST',body:'{}'})).json();
      return calls.some(call=>String(call.text).startsWith('message before upload')&&String(call.text).includes('draft typed while uploading'));
    });
    assert.equal(await text(),'draft typed while sending','An older send receipt never clears the newer draft');
    await page.waitForFunction(async()=>{
      const drafts=await(await fetch('/api/session_drafts',{method:'POST',body:'{}'})).json();
      return drafts.some(draft=>draft.text==='draft typed while sending')&&!drafts.some(draft=>draft.text.startsWith('message before upload'));
    });
    assert.equal(await text(),'draft typed while sending','The durable commit preserves the newer editor revision');
    await page.screenshot({path:path.join(report,`attention-upload-${engine}-${width}.png`)});
    assert.deepEqual(errors,[]);
    return {name:`${engine} ${width}: draft preview, shared attention, held-pointer stability and upload/commit race`,passed:true,errors};
  } finally { await context.close(); }
}
