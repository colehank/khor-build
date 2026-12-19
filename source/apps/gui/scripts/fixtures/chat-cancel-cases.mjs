import assert from 'node:assert/strict';
// Read the native field or the rendered CodeMirror lines after file links
// activate rich input. Preserve literal whitespace; omit its empty placeholder.
export const composerText=input=>input.evaluate(el=>{
 if(el instanceof HTMLTextAreaElement||el instanceof HTMLInputElement)return el.value;
 return [...el.querySelectorAll('.cm-line')].map(line=>{const copy=line.cloneNode(true);copy.querySelectorAll('.cm-placeholder').forEach(node=>node.remove());return copy.textContent;}).join('\n');
});
export const extraCancelCases = ['new-draft-add', 'discard', 'multi-cancel', 'retry-token', 'discard-notice', 'add-notice', 'switched-notice', 'app-reopened-notice', 'discard-other-notice', 'stale-cancel-notice', 'cancel-notice', 'web-admission', 'unconfirmed', 'unconfirmed-then-cancel', 'lost-commit', 'keyed-switch', 'app-switch-close', 'app-close-late', 'narrow', 'app-narrow', 'old-owner-gone', 'late-switch-cancel', 'restart-unknown'];
export async function draftContents(page) {
  const preview = page.locator('[data-composer-attachment-preview]');
  await preview.click();
  const details = page.locator('[data-composer-attachment-details][data-expanded]');
  await details.waitFor();
  const contents = {
    files: await details.locator('[data-chat-pending-file]').count(),
    documents: await details.locator('[data-chat-doc]').count(),
  };
  await preview.click();
  await details.waitFor({state:'hidden'});
  return contents;
}

export async function exerciseCancellation(scenario, f) {
  const {page, draft, sent, session, emit, cancel, until, attach, evidence, engine} = f;
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const input = page.locator('[data-chat-input]');
  const rows = page.locator('[data-chat-cancelled-draft]');
  const sends = () => page.evaluate(() => window.__cancelWire.sends.map(send => send.args));
  const fresh = 'new text typed afterwards';
  const archive = async () => {
    await input.fill(fresh); await cancel(0);
    await until(async () => await rows.count() === 1, 'cancelled draft is retained alongside the new input');
    assert.equal(await composerText(input), fresh);
  };
  if (['new-draft-add', 'discard', 'multi-cancel', 'keyed-switch', 'app-switch-close', 'narrow', 'app-narrow'].includes(scenario)) await archive();
  if (scenario === 'new-draft-add') {
    await attach([{name: 'later.txt', mimeType: 'text/plain', buffer: Buffer.from('new selected file')}]);
    const selectedDraft=await composerText(input);
    assert(selectedDraft.includes(fresh)&&selectedDraft.includes('[later.txt]'),'the later file has its own inline field');
    await page.locator('[data-chat-draft-add]').click();
    assert.equal(await composerText(input), `${selectedDraft}\n\n${draft}`);
    assert.deepEqual(await draftContents(page), {files:3,documents:1});
    await page.locator('[data-chat-send]').click(); await until(async () => (await sends()).length === 2, 'merged input sends');
    const second = (await sends())[1];
    assert.notEqual(second.token, sent.token); assert.deepEqual(second.images, sent.images); assert.deepEqual(second.files, sent.files);
    assert(second.text.includes('/fixture/inbox/later.txt'));
  } else if (scenario === 'discard') {
    await page.locator('[data-chat-draft-drop]').click(); assert.equal(await rows.count(), 0); assert.equal(await composerText(input), fresh);
    await emit([{kind: 'send_cancelled', token: sent.token, reconnect: false}]); await wait(80);
    assert.equal(await rows.count(), 0); assert.equal(await composerText(input), fresh);
  } else if (scenario === 'multi-cancel') {
    await page.locator('[data-chat-send]').click(); await until(async () => (await sends()).length === 2, 'second send entered');
    await input.fill('third draft'); await cancel(1);
    await until(async () => await rows.count() === 2, 'both independent cancelled snapshots survive');
    await page.locator('[data-chat-draft-add]').first().click();
    await page.locator('[data-chat-draft-add]').first().click();
    assert.equal(await composerText(input), `third draft\n\n${draft}\n\n${fresh}`);
    assert.deepEqual(await draftContents(page), {files:2,documents:1});
    assert.equal(await rows.count(), 0);
  } else if (['discard-notice', 'add-notice', 'switched-notice', 'app-reopened-notice', 'discard-other-notice', 'stale-cancel-notice', 'cancel-notice'].includes(scenario)) {
    await emit([{kind: 'unsent', token: sent.token, miss: {kind: 'unreached', machine: null, raw: 'synthetic write failure'}}]);
    await until(async () => await rows.count() === 1, 'the failed token has its own recoverable snapshot');
    await page.evaluate(async id => {
      const {noticesOf} = await import('/src/lib/pill-notices.ts');
      window.__capturedRetry = noticesOf(id).flatMap(n => n.acts).find(a => a.key === 'retry').run;
      window.__capturedCancel = noticesOf(id).flatMap(n => n.acts).find(a => a.key === 'cancel').run;
    }, session);
    if (scenario === 'cancel-notice') {
      await page.evaluate(() => window.__capturedCancel());
      await until(async () => await composerText(input) === draft, 'the current failure notice still hands its own draft back to the empty composer');
      assert.equal(await rows.count(), 0); assert.deepEqual(await draftContents(page), {files:2,documents:1});
      assert.equal((await sends()).length, 1);
      const notices = await page.evaluate(async id => (await import('/src/lib/pill-notices.ts')).noticesOf(id).map(n => n.id), session);
      assert(!notices.includes(`say:${sent.token}`));
    } else if (scenario === 'discard-other-notice' || scenario === 'stale-cancel-notice') {
      await input.fill(fresh); await page.locator('[data-chat-send]').click();
      await until(async () => (await sends()).length === 2, 'a second independent send entered');
      const second = (await sends())[1];
      await emit([{kind: 'unsent', token: second.token, miss: {kind: 'unreached', machine: null, raw: 'second write failure'}}]);
      await until(async () => await rows.count() === 2, 'both failure snapshots remain recoverable');
      await page.locator(`[data-chat-cancelled-draft="${sent.token}"] [data-chat-draft-drop]`).click();
      const notices = await page.evaluate(async id => (await import('/src/lib/pill-notices.ts')).noticesOf(id).map(n => n.id), session);
      assert(notices.includes(`say:${second.token}`), 'discarding another snapshot preserves the newer failure notice');
      if (scenario === 'stale-cancel-notice') {
        await page.evaluate(() => window.__capturedCancel()); await wait(100);
        const after = await page.evaluate(async id => (await import('/src/lib/pill-notices.ts')).noticesOf(id).map(n => n.id), session);
        assert(after.includes(`say:${second.token}`), 'the captured cancel for the discarded token cannot withdraw the newer token notice');
        assert.equal(await rows.count(), 1); assert.equal(await composerText(input), '');
      }
      await page.evaluate(() => window.__cancelReact.retry());
      await until(async () => (await sends()).length === 3, 'the retained failure notice can still retry');
      assert.equal((await sends())[2].text, fresh);
    } else if (scenario === 'discard-notice' || scenario === 'add-notice') {
      await page.locator(scenario === 'discard-notice' ? '[data-chat-draft-drop]' : '[data-chat-draft-add]').click();
      assert.equal(await rows.count(), 0);
      await page.evaluate(() => window.__capturedRetry());
      await wait(100);
      assert.equal((await sends()).length, 1, 'a captured retry cannot send a snapshot after it was discarded or added to the composer');
      const notices = await page.evaluate(async id => (await import('/src/lib/pill-notices.ts')).noticesOf(id).map(n => n.id), session);
      assert(!notices.includes(`say:${sent.token}`), 'consuming a failed snapshot withdraws only its matching failure notice');
    } else if (scenario === 'switched-notice') {
      await page.evaluate(() => window.__cancelReact.switch());
      await until(() => page.evaluate(() => window.__cancelWire.polls.some(p => !p.done && p.id === 'beta')), 'the old keyed ChatView unmounted');
      await page.evaluate(() => window.__capturedRetry()); await wait(100);
      assert.equal((await sends()).length, 1, 'a captured old-view notice cannot call chatSay after keyed unmount');
    } else {
      await page.locator(`[data-tab="${session}"] [data-tab-close]`).click();
      await until(async () => await page.locator(`[data-tab="${session}"]`).count() === 0, 'the failed send tab closed');
      await page.locator('[data-row-open]').filter({hasText: 'AI Elements · 组件总览'}).first().click();
      await until(async () => await page.locator(`[data-tab="${session}"]`).count() === 1, 'the same session id reopened with a new owner');
      await page.evaluate(() => window.__capturedRetry()); await wait(100);
      assert.equal((await sends()).length, 1, 'an old notice cannot re-register its snapshot under the reopened tab owner');
      assert.equal(await rows.count(), 0);
    }
  } else if (scenario === 'retry-token') {
    await emit([{kind: 'unsent', token: sent.token, miss: {kind: 'unreached', machine: null, raw: 'synthetic write failure'}}]);
    await until(async () => await rows.count() === 1, 'the failed token has its own recoverable snapshot');
    await page.evaluate(() => window.__cancelReact.retry());
    await until(async () => (await sends()).length === 2, 'production failure notice action retries');
    const second = (await sends())[1]; assert.notEqual(second.token, sent.token); assert.equal(second.text, sent.text);
    assert.deepEqual(second.images, sent.images); assert.deepEqual(second.files, sent.files);
    await emit([{kind: 'send_cancelled', token: sent.token, reconnect: false}, {kind: 'unsent', token: null, miss: {kind: 'other', machine: null, raw: 'old protocol failure'}}]);
    await wait(80); assert.equal(await composerText(input), ''); assert.equal(await page.locator('[data-chat-stop]').count(), 1);
  } else if (scenario === 'web-admission') {
    // Production api.ts has already received a successful HTTP null reply.
    await wait(100); await cancel(0);
    await until(async () => await composerText(input) === draft, 'HTTP admission success must not release the pending snapshot');
    assert.equal((await draftContents(page)).files, 2);
  } else if (scenario === 'unconfirmed' || scenario === 'unconfirmed-then-cancel') {
    await page.evaluate(() => window.__cancelWire.sends[0].reject(new Error('synthetic RPC disconnected')));
    await until(async () => await page.locator('[data-reason=unconfirmed]').count() === 1, 'missing stable receipt becomes explicitly unconfirmed');
    assert.equal(await page.locator('[data-chat-draft-add]').count(), 0); assert.equal(await composerText(input), '');
    if (scenario === 'unconfirmed-then-cancel') {
      await cancel(0); await until(async () => await composerText(input) === draft, 'a later stable cancellation resolves uncertainty and restores once');
      await wait(1100); assert.equal(await rows.count(), 0);
    } else {
      await page.locator('[data-chat-draft-drop]').click(); await cancel(0); await wait(80);
      assert.equal(await rows.count(), 0); assert.equal(await composerText(input), '', 'discarded recovery data cannot return on a late receipt');
    }
  } else if (scenario === 'lost-commit') {
    await page.evaluate(() => window.__cancelWire.sends[0].resolve(null));
    await emit([], false, {lost: true});
    await until(async () => await page.locator('[data-reason=unconfirmed]').count() === 1, 'a lost receipt is visible even after an early successful RPC');
    assert.equal(await page.locator('[data-chat-draft-add]').count(), 0);
    await emit([{kind: 'send_committed', token: sent.token}]);
    await until(async () => await rows.count() === 0, 'authoritative commit clears unknown recovery state');
    assert.equal(await composerText(input), '');
  } else if (scenario === 'keyed-switch') {
    await page.evaluate(() => window.__cancelReact.switch());
    await until(() => page.evaluate(() => window.__cancelWire.polls.some(p => !p.done && p.id === 'beta')), 'keyed beta component mounted');
    assert.equal(await rows.count(), 0);
    await page.evaluate(() => window.__cancelReact.back());
    await until(async () => await rows.count() === 1, 'alpha cancellation data survives an actual keyed unmount/remount');
    assert.equal(await composerText(input), fresh);
    await page.locator('[data-chat-draft-add]').click(); assert.equal(await composerText(input), `${fresh}\n\n${draft}`);
    assert.equal((await draftContents(page)).files, 2);
  } else if (scenario === 'narrow' || scenario === 'app-narrow') {
    // This transport fixture owns live controls, not the separately paged body.
    const prompt = 'Pending confirmation stays above the composer.';
    await emit([{kind: 'ask', ask: 91, title: prompt, options: [['allow', 'Continue']]}]);
    await page.setViewportSize({width: 390, height: 844});
    // Actual App replaces its wide shell with its narrow shell. Wait for the
    // keyed view to remount and replay the transport's retained cursor data.
    await wait(500);
    await until(async () => {
      try { await page.locator('[data-chat-draft-add]').scrollIntoViewIfNeeded({timeout: 1000}); return true; }
      catch { return false; }
    }, 'the narrow shell settled on its recovery entry');
    await until(async () => (await page.locator('body').innerText()).includes(prompt), 'the remounted renderer restored its pending confirmation');
    await page.screenshot({path: `${evidence}/${engine}-${scenario}-cancelled-draft.png`});
    const confirmation = page.locator('[data-chat-box] [data-chat-turn-progress="confirmation"]');
    assert(await confirmation.isVisible());
    assert.equal(await input.isVisible(),false,'The confirmation takes the writing surface while the draft is retained');
    assert.equal(await composerText(input), fresh);
    f.layout = await page.evaluate(() => ({input: document.querySelector('[data-chat-box]').getBoundingClientRect().toJSON(), row: document.querySelector('[data-chat-cancelled-draft]').getBoundingClientRect().toJSON(), width: innerWidth, height: innerHeight, scrollWidth: document.documentElement.scrollWidth}));
  } else if (scenario === 'app-switch-close') {
    await page.locator('[data-tab-open="gui/ai-elements-plan"]').click();
    await until(() => page.evaluate(() => window.__cancelWire.polls.some(p => !p.done && p.id === 'gui/ai-elements-plan')), 'actual App switched to its second session');
    assert.equal(await rows.count(), 0);
    await page.locator(`[data-tab-open="${session}"]`).click();
    await until(async () => await rows.count() === 1, 'actual App preserves the original session recovery data');
    assert.equal(await composerText(input), fresh);
    await page.evaluate(async id => { const m = await import('/src/lib/chat-drafts.ts'); window.__savedBeforeClose = m.recoverableChatDrafts(id)[0].draft; }, session);
    await page.locator(`[data-tab="${session}"] [data-tab-close]`).click();
    await until(async () => await page.locator(`[data-tab="${session}"]`).count() === 0, 'actual App closed the tab');
    const closed = await page.evaluate(async id => { const m = await import('/src/lib/chat-drafts.ts'); return {count: m.recoverableChatDrafts(id).length, late: m.rememberChatDraft(window.__savedBeforeClose)}; }, session);
    assert.deepEqual(closed, {count: 0, late: null});
    await page.locator('[data-row-open]').filter({hasText: 'AI Elements · 组件总览'}).first().click();
    await until(async () => await page.locator(`[data-tab="${session}"]`).count() === 1, 'actual App reopened the same session id');
    assert.equal(await rows.count(), 0);
    assert.equal(await page.evaluate(async () => (await import('/src/lib/chat-drafts.ts')).rememberChatDraft(window.__savedBeforeClose)), null, 'the old closed-tab capability stays revoked after reopen');
  } else if (scenario === 'restart-unknown') {
    await page.evaluate(() => { window.__cancelWire.sends[0].resolve(null); window.__cancelWire.freshNextOpen = true; window.__cancelReact.reload(); });
    await until(async () => await page.locator('[data-reason=unconfirmed]').count() === 1, 'fresh attachment marks its older missing receipt unknown');
    await input.fill('new message after reconnect');
    assert.equal(await page.locator('[data-chat-stop]').count(), 0, 'the old upload busy flag does not survive a fresh attachment');
    await page.locator('[data-chat-send]').click();
    await until(async () => (await sends()).length === 2, 'the fresh attachment can send a new draft');
    assert.notEqual((await sends())[1].token, sent.token);
  } else if (scenario === 'late-switch-cancel') {
    await page.evaluate(() => window.__cancelReact.switch());
    await until(() => page.evaluate(() => window.__cancelWire.polls.some(p => !p.done && p.id === 'beta')), 'beta view mounted');
    await page.evaluate(() => window.__cancelReact.back());
    await until(() => page.evaluate(() => window.__cancelWire.polls.filter(p => !p.done && p.id === 'alpha').length >= 2), 'alpha mounted its own new reader');
    await cancel(0);
    await until(async () => await composerText(input) === draft, 'late original cancellation is restored by the current empty same-session composer');
    assert.deepEqual(await draftContents(page), {files:2,documents:1});
  } else if (scenario === 'old-owner-gone') {
    await page.evaluate(() => window.__cancelReact.switch());
    await until(() => page.evaluate(() => window.__cancelWire.polls.some(p => !p.done && p.id === 'beta')), 'keyed beta view mounted');
    await page.evaluate(() => window.__cancelReact.back());
    await input.fill('new active turn after remount');
    await page.locator('[data-chat-send]').click();
    await until(async () => (await sends()).length === 2, 'new alpha owner sent another turn');
    const newer = (await sends())[1];
    await page.evaluate(() => {
      const old = window.__cancelWire.polls.find(p => p.id === 'alpha' && !p.done);
      old.done = true;
      old.resolve({frames: [], next: 1, gone: true, lost: false, sending: 0, sending_of: 0, stall: null});
    });
    await wait(100);
    const statuses = await page.evaluate(async id => (await import('/src/lib/chat-drafts.ts')).recoverableChatDrafts(id).map(entry => ({token: entry.draft.token, reason: entry.reason})), session);
    assert(!statuses.some(entry => entry.token === newer.token), 'an old view gone reply cannot mark a newer attachment send unconfirmed');
    assert.equal(await page.locator('[data-chat-stop]').count(), 1);
  } else if (scenario === 'app-close-late') {
    await page.locator(`[data-tab="${session}"] [data-tab-close]`).click();
    await until(async () => await page.locator(`[data-tab="${session}"]`).count() === 0, 'actual App closed the active pending send');
    await cancel(0); await wait(100);
    const count = await page.evaluate(async id => (await import('/src/lib/chat-drafts.ts')).recoverableChatDrafts(id).length, session);
    assert.equal(count, 0, 'late cancelled receipt does not resurrect a closed tab');
    assert.equal(await rows.count(), 0);
  } else { throw new Error(`No cancellation case: ${scenario}`); }
}
