import assert from 'node:assert/strict';
import path from 'node:path';
import {DECK_ACTION_REACH} from '../../src/lib/deck-intent.ts';

const independentKhorSession = 'wide/agent-' + 'a'.repeat(64);

export async function checkConversationNavigation(browser,{port,report,engine,workspace=false,khor=true,width=390}) {
  const name=`conversation-navigation-${workspace?'workspace':'main'}-${khor?'khor':'acp'}-${width}-${engine}`;
  const context=await browser.newContext({viewport:{width,height:844},isMobile:true,hasTouch:true});
  const page=await context.newPage(),errors=[],geometry=[];
  page.setDefaultTimeout(15000);
  page.on('pageerror',error=>errors.push(String(error)));
  try {
    const scene=workspace?'workspace':khor?'khor':'gui';
    await page.goto(`http://127.0.0.1:${port}/app/?scene=${scene}&items=3&machines=1${workspace&&khor?'&khor=independent':''}`);
    if(workspace) {
      const back=page.locator('[data-ws-mid] [data-session-bar] [data-back]:visible');
      await back.waitFor();await back.click();
      await page.locator('[data-workspace-navigation][data-seat="workspace"] [role="radio"][data-workspace-view="sessions"]').click();
      await page.locator(`[data-ws-sessions-list] [data-row="${khor?independentKhorSession:'gui/ai-elements-review'}"] [data-row-open]`)
        .getByText(khor?'khor · 网络任务':'AI Elements · 组件总览',{exact:true}).click();
    }
    const frame=page.locator(workspace?'[data-ws-sessions] [data-session-screen]:visible':'[data-session-screen][data-session-navigation-root]:visible');
    await frame.locator(khor?'[data-machine-chat-scroll]':'[data-chat-scroll]').waitFor();
    await page.evaluate(async()=>{await document.fonts.ready;await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));});
    assert.equal(await frame.locator('[data-session-header]:visible').count(),1,`${name}: every conversation has its conversation header`);
    assert.equal(await frame.locator('[data-session-header][data-band-reach] [data-lab-model-back][data-glass-circle]').count(),1,'The conversation header provides the shared Back control alongside edge navigation');
    assert.equal(await frame.locator('[data-session-header] [data-lab-session-settings]').count(),0);
    await frame.locator('[data-chat-box] [data-lab-dock-settings]:visible').waitFor();
    assert.equal(await frame.locator('[data-deck-pill-row]:visible').count(),0,'A conversation must not fall back to the terminal bottom deck');
    const headerFace = frame.locator('[data-session-avatar] [data-side-face]');
    await headerFace.waitFor();
    assert.deepEqual(await headerFace.evaluate(face => [face.offsetWidth,face.offsetHeight]),[36,36],
      'The narrow touch header face and external halo occupy44px');
    const measure=()=>frame.evaluate(root=>{
      const box=element=>{if(!element)return null;const r=element.getBoundingClientRect();return {top:r.top,bottom:r.bottom,left:r.left,right:r.right};};
      const header=root.querySelector('[data-session-header]');
      const capsule=root.querySelector('[data-chat-box]'),avatar=root.querySelector('[data-session-avatar]');
      return {header:box(header),identity:box(header.querySelector('[data-session-identity]')),scroll:box(root.querySelector('[data-band-scroll]')),padding:parseFloat(getComputedStyle(root.querySelector('[data-machine-chat-scroll],[data-chat-scroll]')).paddingTop),capsule:box(capsule),avatar:box(avatar),height:innerHeight,
        title:box(header?.querySelector('[data-session-header-title]')),sameTitle:avatar?.closest('button')===header.querySelector('[data-session-header-title]')?.closest('button')&&avatar?.closest('button')?.getAttribute('aria-label')==='打开会话底栏：'+header?.querySelector('[data-session-header-title]')?.textContent,back:box(header?.querySelector('[data-lab-model-back]:not([inert])')),newSession:box(header?.querySelector('[data-session-new]'))};
    });
    const check=async phase=>{
      const g=await measure();geometry.push({phase,...g});
      assert(g.header&&g.scroll&&g.capsule&&g.avatar,'The actual thread, header, composer and avatar must be mounted');
      assert(Math.abs(g.header.top-g.scroll.top)<=1 && g.scroll.top+g.padding>=g.header.bottom-1,'The transcript scrolls beneath the header and the first message clears it');
      assert(g.sameTitle&&g.title,'Avatar and title identify the same session');
      assert(g.back && g.newSession && g.back.right<=g.identity.left && g.identity.left<=g.avatar.left && g.avatar.right<=g.title.left && g.title.right<=g.identity.right+1 && g.identity.right<=g.newSession.left,'Back precedes the identity and the single New action');
      assert(g.avatar.top>=g.header.top&&g.avatar.bottom<=g.header.bottom&&Math.abs(g.avatar.top+g.avatar.bottom-g.title.top-g.title.bottom)<2,'Avatar and title are vertically centered');
      assert(g.capsule.bottom<=g.height+1&&g.header.top>=0,'Controls stay inside the visible viewport');
      await page.screenshot({path:path.join(report,`${name}-${phase}.png`)});
    };
    await check('rest');
    for (const target of ['[data-session-avatar]','[data-session-header-title]']) {
      await frame.locator(target).tap();
      const sheet=page.locator('[data-mobile-content-sheet]:visible');
      await sheet.locator('[data-content-deck]:visible').first().waitFor();
      assert.equal(await page.locator('[data-lab-left-fan]').count(),0);
      await sheet.locator('.mobile-content-scrim').click({position:{x:8,y:8}});
      await sheet.waitFor({state:'hidden'});
    }
    const identity=frame.locator('[data-session-identity]');
    const anchor=await identity.boundingBox();
    const x=anchor.x+anchor.width/2, y=anchor.y+anchor.height/2;
    await page.mouse.move(x,y);await page.mouse.down();
    const fan=page.locator('[data-lab-left-fan][data-fan-placement="bottom"]');
    await fan.waitFor();
    const bottom=await frame.locator('[data-session-composer]').boundingBox(),bounds=await fan.boundingBox();
    assert(Math.abs(bounds.y+bounds.height-bottom.y)<=1,'The selector ends at this conversation’s composer');
    const touch=await identity.evaluate(el=>parseFloat(getComputedStyle(el).getPropertyValue('--touch')));
    await page.mouse.move(x,y+touch*(DECK_ACTION_REACH.bottom.overview+.4));
    await fan.locator('[data-lab-fan-overview][data-active]').waitFor();
    await page.mouse.up();
    await page.locator('[data-tab-sheet]:visible').waitFor();
    await page.keyboard.press('Escape');
    await page.locator('[data-tab-sheet]').waitFor({state:'hidden'});
    const controls=frame.locator('[data-composer-actions]');
    if(khor){
      const permission=controls.getByRole('button',{name:'执行权限：逐项确认',exact:true});
      assert.equal(await permission.count(),1,'Khor exposes its approval policy directly in the composer');
      const add=await controls.locator('[data-lab-add]').boundingBox(),policy=await permission.boundingBox();
      const model=await controls.locator('[data-lab-dock-settings]').boundingBox();
      assert(add.x+add.width<=policy.x+1 && policy.x+policy.width<=model.x+1);
      await permission.tap();
      const info=page.getByRole('dialog',{name:'逐项确认',exact:true});
      await info.getByText('只读工具直接运行，其他工具每次执行前都需要你确认',{exact:true}).waitFor();
      assert.equal(await info.getByRole('menuitemradio').count(),0);
      await page.keyboard.press('Escape');
      await info.waitFor({state:'hidden'});
    }else{
      const sizes=await controls.evaluate(row=>['[data-chat-mode-menu]','.lab-model-summary > span','[data-lab-effort]'].map(selector=>getComputedStyle(row.querySelector(selector)??(()=>{throw new Error('Missing composer label '+selector)})()).fontSize));
      assert.equal(new Set(sizes).size,1,'Permission, model and reasoning use the same font size');
      const permissions=controls.locator('[data-chat-mode-menu]');
      await permissions.click();
      const choices=page.getByRole('menuitemradio');
      assert(await choices.count()>1);
      const glyphs=choices.locator('[data-permission-label] svg');
      assert.equal(await glyphs.count(),await choices.count(),'Every permission has a leading glyph');
      assert(await glyphs.evaluateAll(icons=>icons.every(icon=>{
        const glyph=icon.getBoundingClientRect(),title=icon.closest('[data-permission-label]').querySelector('[data-permission-title]').getBoundingClientRect();
        return icon.clientWidth===14 && icon.clientHeight===14 && Math.abs(glyph.y+glyph.height/2-title.y-title.height/2)<1;
      })),'Each permission glyph aligns with its own title');
      await page.keyboard.press('Escape');
    }
    await frame.locator('[data-lab-session-settings]:visible').click();
    const preferences=page.locator('[data-lab-preferences]:visible');
    await preferences.waitFor();
    if(khor){
      await preferences.locator('[data-session-more-settings]').click();
      assert.equal(await preferences.getByText('逐项确认',{exact:true}).count(),0);
      await preferences.getByRole('menuitemcheckbox',{name:'自动压缩'}).waitFor();
    }
    await page.keyboard.press('Escape');
    await page.setViewportSize({width,height:480});
    await page.waitForFunction(()=>document.getElementById('root')?.getBoundingClientRect().bottom<=innerHeight+1);
    await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    await check('short-viewport');
    const guiGap = await frame.locator('[data-session-identity]').evaluate(button =>
      button.querySelector('[data-session-header-title]').getBoundingClientRect().left -
      button.querySelector('[data-side-face]').getBoundingClientRect().right);
    await page.goto(`http://127.0.0.1:${port}/app/?scene=terminal`);
    const current = page.locator('[data-band-seg="cur"]:visible').first();
    await current.locator('[data-deck-face] [data-side-face]').waitFor();
    const termGap = await current.evaluate(row =>
      row.querySelector('[data-deck-title]').getBoundingClientRect().left -
      row.querySelector('[data-deck-face] [data-side-face]').getBoundingClientRect().right);
    assert(Math.abs(guiGap-termGap)<=1,'The visible avatar-to-title gap matches the terminal bottom bar');
    assert.deepEqual(errors,[]);
  } catch(error) {
    errors.push(String(error));
    await page.screenshot({path:path.join(report,`${name}-failure.png`)}).catch(()=>{});
  } finally {await context.close();}
  return {name,errors,geometry};
}
