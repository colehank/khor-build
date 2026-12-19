import assert from 'node:assert/strict';

export async function checkAgentSetup(page,mobile,capture){
  // This setup case explicitly advertises a Harness CLI and an extension.
  // The ordinary Lab inventory intentionally contains only Claude and Codex.
  await page.evaluate(()=>{
    const original=window.fetch;
    window.fetch=async(input,init)=>{
      const request=new Request(input,init),url=new URL(request.url);
      const body=url.pathname==='/api/session_import'?await request.clone().json():null;
      const response=await original(input,init);
      if(body?.action?.kind!=='inventory'||!response.ok)return response;
      const reply=await response.json();
      reply.value.agents.push(...[
        {id:'dsh',name:'DeepSeek Harness',registry:'dsh',road:'native-acp'},
        {id:'reviewer',name:'reviewer',registry:'reviewer-acp',road:'registry-acp'},
      ].map(agent=>({...agent,program:'/preview/bin/'+agent.id,config:'/preview/config/'+agent.id,said:agent.name,capabilities:['run','terminal','acp']})));
      return Response.json(reply);
    };
  });
  if(mobile){
    const band=page.locator('[data-session-screen] > [data-session-bar] [data-deck-band]:visible').first();
    const title=band.locator('button[data-deck-title]');
    await (await title.count()?title:band).press('ArrowUp');
    await page.locator('[data-tab-sheet-new]:visible').click();
  }
  else await page.locator('[data-session-tabs] [data-tab-new]:visible').first().click();
  const body=page.locator('[data-new-session-sidebar]:visible,[data-new-session-page]:visible');await body.waitFor();
  await page.locator('[data-new-session-form-switch]:visible').getByRole('radio',{name:'对话',exact:true}).click();
  const launch=body.locator('[data-new-session-launch] input,[data-new-session-launch] textarea');
  const select=async label=>{await launch.click();await page.getByRole('option').filter({has:page.getByText(label,{exact:true})}).click();};
  const read=async()=>{
    const setup=body.locator('[data-acp-setup]');await setup.waitFor();
    const advanced=setup.locator('details');if(!await advanced.evaluate(el=>el.open))await advanced.locator('summary').click();
    const retry=setup.getByRole('alert').getByRole('button',{name:'重试',exact:true});if(await retry.count())await retry.click();
    return setup;
  };
  const machine=await body.locator('[data-new-session-machines]').getAttribute('data-machine');
  const directory=body.locator('[data-new-session-dir]');
  const original=await directory.inputValue();
  await directory.fill('/preview/new-session-directory/nested');
  await body.locator('[data-new-session-directory-missing]').waitFor();
  assert.equal(await body.locator('[data-new-session-directory-missing]').innerText(),'此目录不存在，创建会话时将新建');
  const parent=await page.evaluate(async(machine)=>(await(await fetch('/api/ls',{method:'POST',body:JSON.stringify({machine,path:'/preview'})})).json()),machine);
  assert(!parent.entries.some(entry=>entry.name==='new-session-directory'),'Typing a new directory must not create it');
  await capture('missing-directory');
  await directory.fill(original);
  await body.locator('[data-new-session-directory-missing]').waitFor({state:'detached'});
  await launch.click();
  for(const name of ['Codex','Claude','DeepSeek Harness'])assert.equal(await page.getByRole('option').filter({has:page.getByText(name,{exact:true})}).count(),1,'One GUI entry for '+name);
  assert(!(await page.locator('[data-choice-option^="agent:"]').allTextContents()).some(label=>/acp/i.test(label)),'Protocol suffixes never appear in agent choices');
  await page.locator('[data-choice-option="agent:codex"]').click();
  for(const name of ['Codex','Claude']){
    await select(name);const setup=await read();
    await setup.locator('[data-acp-setup-ready]').waitFor();
    assert.match(await setup.innerText(),new RegExp('已连接 '+name));
    assert.match(await setup.innerText(),new RegExp('登录由此机器上的 '+name+' 管理'));
    assert.equal(await setup.locator('[role=alert]').count(),0);
  }
  await select('reviewer');const other=await read();await other.locator('[data-acp-setup-ready]').waitFor();
  assert.equal((await other.locator('[data-acp-setup-ready]').innerText()).trim(),'已连接 reviewer','Extension-reported names also omit the protocol suffix');
  await select('DeepSeek Harness');const dsh=await read();await dsh.locator('[data-acp-setup-ready]').waitFor();
  assert.equal((await dsh.locator('[data-acp-setup-ready]').innerText()).trim(),'已连接 DeepSeek Harness');
  assert.match(await dsh.locator('[data-dsh-credentials]').innerText(),/所选电脑/);
  assert.equal(await dsh.getByText('附加工作目录（每行一个，位于执行机器）',{exact:true}).count(),0);
  assert.equal(await body.locator('[data-new-session-launch] [data-brand-mark="dsh"]').count(),1);
  await capture('dsh-setup');
  await page.locator('[data-new-session-form-switch]:visible').getByRole('radio',{name:'终端',exact:true}).click();await select('Codex');assert.equal(await body.locator('[data-acp-setup]').count(),0,'Native terminal never sends ACP setup');
  await page.locator('[data-new-session-form-switch]:visible').getByRole('radio',{name:'对话',exact:true}).click();await select('Codex');
  await page.evaluate(()=>fetch('/api/__ai_preview/acp-setup',{method:'POST',body:JSON.stringify({fail:true})}));
  let setup=await read();await setup.locator('[role=alert]').waitFor();
  assert.equal(await setup.locator('[role=alert] > span').innerText(),'此机器的 npm 缓存不可用，修复后重试');
  await capture('setup-failure');
  await page.evaluate(()=>fetch('/api/__ai_preview/acp-setup',{method:'POST',body:JSON.stringify({fail:false})}));
  setup=await read();await setup.locator('[data-acp-setup-ready]').waitFor();
  assert.equal(await setup.locator('[role=alert]').count(),0,'Retry clears the prior error');
  const calls=await page.evaluate(async()=>await(await fetch('/api/__ai_preview/acp-setup-calls',{method:'POST',body:'{}'})).json());
  for(const agent of ['codex','claude','reviewer-acp','dsh'])assert(calls.some(call=>call.agent===agent),'Automatic capability detection reaches '+agent);
  assert(calls.filter(call=>call.agent==='codex').length>=3,'Codex detection, controlled failure and explicit retry reach real setup IO');
  assert(calls.every(call=>call.machine===machine&&call.operation==='acp_initialize'),'Setup follows the selected execution machine');
  assert(await body.evaluate(el=>el.scrollWidth<=el.clientWidth),'The actual new session page must fit its viewport');
  await capture('setup-ready');
}
