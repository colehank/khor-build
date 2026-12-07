import assert from 'node:assert/strict';

/** Exercise the real Browser landing, including its no-tab branch. */
export async function checkBrowserSidebar(page,origin) {
  await page.goto(origin+'/app/?scene=browser&theme=dark');
  const sidebar=page.locator('[data-app-sidebar]');
  const more=sidebar.getByRole('button').and(sidebar.locator('[data-rail-more]'));
  const current=page.locator('[data-landing-current="browser"]');
  const fold=async()=>{
    await more.click();
    await page.locator('[data-more-landing="browser"]').click();
    await current.waitFor();
    assert.equal(await sidebar.getAttribute('aria-hidden'),'true');
    assert.equal(await current.getAttribute('aria-controls'),await sidebar.getAttribute('id'));
  };
  await fold();
  assert(await page.locator('[data-browse-empty]').isVisible(),'Empty Browser retains its content region');
  await page.locator('[data-browse-empty-open]').click();
  await more.waitFor();
  await fold();
  await current.click();
  await more.waitFor();
  await sidebar.getByRole('button').and(sidebar.locator('[data-pane-new]')).click();
  const tabs=page.locator('[data-page-tabs]');
  await tabs.waitFor();
  const held=await tabs.elementHandle();
  await fold();
  assert(await tabs.isVisible(),'Open page toolbar stays visible after Browser reselection');
  assert(await page.locator('[data-page-field-seat]').isVisible(),'Page address remains available');
  assert(await held.evaluate(el=>el.isConnected),'Sidebar folding does not remount the open page');
  await current.click();
  await more.waitFor();
}
