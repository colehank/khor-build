import assert from 'node:assert/strict';

export const AUTH_METHOD='synthetic-login';
export const AUTH_LABEL='Fixture sign in';
export const AUTH_FAILURE='认证失败：请登录后重试（synthetic credential refused）';
export const AUTH_REPLY='Authentication retry retained the same conversation';

/** Transport-only source for the real ChatView. An advertised method does not
 * establish a failure. Only an explicit authenticate result raises one. */
export function authenticationRetryFixture(id) {
  const pending=[
    {kind:'agent',name:'reg',replays:true,images:false,embeds:false,lists:false,needs_login:true},
    {kind:'capabilities',capabilities:{authMethods:[{type:'agent',id:AUTH_METHOD,name:AUTH_LABEL}]}},
  ];
  const controls=[],sent=[];
  let authenticated=false;
  return {
    controls,sent,
    takeFrames:()=>pending.splice(0),
    control(args) {
      assert.equal(args.id,id);assert(args.token);
      let data=null,error=null;
      if(args.operation==='input_capabilities')data={inputDelivery:false};
      else {
        assert.equal(args.operation,'authenticate','unexpected auth fixture control');
        assert.equal(args.payload.methodId,AUTH_METHOD);
        controls.push(structuredClone(args));
        if(controls.length===1)error=AUTH_FAILURE;
        else {assert.equal(controls.length,2,'authentication must only retry explicitly once');authenticated=true;}
      }
      pending.push({kind:'control_result',token:args.token,operation:args.operation,data,error});
      return null;
    },
    say(args) {
      assert(authenticated,'a failed authentication must not silently authorize a send');
      assert.equal(args.id,id);assert(args.token);assert.equal(sent.length,0,'the preserved draft must be sent once');
      sent.push(structuredClone(args));
      pending.push(
        {kind:'prompt_recorded',turn:'auth-retry-turn',token:args.token,start:0,end:1},
        {kind:'send_committed',token:args.token},
        {kind:'note',update:{update:{sessionUpdate:'user_message_chunk',content:{type:'text',text:args.text}}}},
        {kind:'note',update:{update:{sessionUpdate:'agent_message_chunk',content:{type:'text',text:AUTH_REPLY}}}},
        {kind:'turn',stop:'end_turn'},
      );
      return null;
    },
  };
}

/** User actions on the production App; no hook or component is substituted. */
export async function checkAuthenticationRetry(page,fixture) {
  const input=page.locator('[data-chat-input]:not([inert], [inert] *)');
  const draft='认证前保留的草稿 / preserved authentication draft';
  const alert=page.getByRole('alert').filter({hasText:AUTH_FAILURE});
  await input.waitFor();
  assert.equal((await page.locator('[data-chat-scroll]:visible').innerText()).trim(),'','blank conversation has no startup transcript');
  assert.equal(await page.locator('[data-notice-raw]').count(),0,'blank conversation exposes no raw startup evidence');
  assert.equal(await page.getByRole('button',{name:/原始消息|导出/}).count(),0,'blank conversation has no raw export button');
  assert.equal(await page.getByText(AUTH_FAILURE,{exact:true}).count(),0,'advertising a method alone is not an auth failure');
  await input.fill(draft);
  const login=async()=>{
    await page.locator('[data-lab-session-settings]:not([inert], [inert] *)').click();
    const menu=page.locator('[data-lab-preferences]:visible');await menu.waitFor();
    await menu.locator('[data-session-more-settings]').click();
    assert.equal(await menu.getByRole('menuitem',{name:/原始消息|导出/}).count(),0,'blank session has no raw export action');
    await menu.getByRole('menuitem',{name:AUTH_LABEL,exact:true}).click();
  };
  await login();await alert.waitFor();
  assert.equal(fixture.controls.length,1,'first explicit sign-in failed');
  assert.equal(await input.inputValue(),draft,'an explicit auth refusal retains the exact draft');
  assert.equal(fixture.sent.length,0,'failure must not send or implicitly retry');
  assert.equal((await page.locator('[data-chat-scroll]:visible').innerText()).includes(draft),false,'unsent draft is not recorded as a message');
  await login();await alert.waitFor({state:'hidden'});
  assert.equal(fixture.controls.length,2,'sign-in retried once through the same menu');
  assert.equal(await input.inputValue(),draft,'successful login also preserves the unsent draft');
  await page.locator('[data-chat-send]:not([inert], [inert] *)').click();
  await page.locator('[data-chat-scroll]:visible').getByText(AUTH_REPLY,{exact:true}).waitFor();
  assert.equal(fixture.sent.length,1);assert.equal(fixture.sent[0].text,draft);
  assert.equal(fixture.sent[0].id,fixture.controls[0].id,'login and send keep the original session');
  assert.equal(await input.inputValue(),'');
  assert.equal(await page.locator('[data-chat-scroll]:visible').getByText(draft,{exact:true}).count(),1,'canonical receipt replaces optimistic input without duplicate');
  assert.equal(await page.locator('[data-chat-cancelled-draft]').count(),0,'committed retry leaves no stale failed draft');
  assert.equal(await alert.count(),0,'the resolved auth failure does not remain visible');
  return {attempts:fixture.controls.length,sends:fixture.sent.length,session:fixture.sent[0].id};
}
