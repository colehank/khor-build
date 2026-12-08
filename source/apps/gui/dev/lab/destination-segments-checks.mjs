import assert from 'node:assert/strict';

const live=':not([inert],[inert] *):visible';
const sdk=async group=>{
  assert(await group.evaluate(el=>el.classList.contains('lg-segmented')),'Fixed destinations use the real SDK SegmentedControl');
  assert.equal(await group.locator(':scope > .lg-segmented-thumb').count(),1);
  assert.equal(await group.locator(':scope > .lg-tab-lens').count(),1);
  assert.equal(await group.locator('[data-sel-ghost],[data-sel-arriving]').count(),0,'No legacy selection animation is layered over the SDK');
  const sizes=await group.evaluate(el=>({h:el.getBoundingClientRect().height,want:parseFloat(getComputedStyle(el).getPropertyValue('--glass-btn'))}));
  assert.equal(sizes.h,sizes.want,'Destination control retains the shared head height');
  const selection=await group.evaluate(el=>{
    // Compare the actual material to SDK-only markup in the same theme.
    // Normalize public geometry; selected ink is the app's brand contract.
    const reference=el.cloneNode(true),style=getComputedStyle(el);
    for(const attr of [...reference.attributes])if(attr.name!=='style'&&attr.name!=='data-size')reference.removeAttribute(attr.name);
    reference.className='lg-segmented';reference.style.position='fixed';reference.style.left='-10000px';
    for(const name of ['--lg-tab-width','--lg-tab-height','--lg-tab-inset'])reference.style.setProperty(name,style.getPropertyValue(name));
    if(el.hasAttribute('data-lifted'))reference.setAttribute('data-lifted','');
    document.body.append(reference);
    const paint=host=>{const thumb=host.querySelector('.lg-segmented-thumb'),s=getComputedStyle(thumb);return{fill:s.backgroundColor,shadow:s.boxShadow,rim:getComputedStyle(thumb,'::after').content,radius:s.borderRadius};};
    try{return{actual:paint(el),sdk:paint(reference)};}finally{reference.remove();}
  });
  assert.deepEqual(selection.actual,selection.sdk,'Segment selection retains the SDK fill and rim');
  await group.evaluate(async el=>{const selected=el.querySelector('[role=radio][aria-checked=true]');getComputedStyle(selected).color;await Promise.all(selected.getAnimations().map(animation=>animation.finished.catch(()=>{})));});
  const ink=await group.evaluate(el=>{
    const probe=document.createElement('span');probe.style.color='var(--rail-on-ink)';el.append(probe);
    const brand=getComputedStyle(probe).color;probe.remove();
    const selected=el.hasAttribute('data-lensing')?el.querySelector('.lg-tab-lensed'):el.querySelector('[role=radio][aria-checked=true]');
    return{brand,actual:getComputedStyle(selected).color};
  });
  assert.equal(ink.actual,ink.brand,'Resting selection and the SDK moving lens use the same brand highlight as TabBar');
};
const hold=async(page,group,from,to)=>{
  const a=await from.boundingBox(),b=await to.boundingBox();
  await page.mouse.move(a.x+a.width/2,a.y+a.height/2);await page.mouse.down();
  assert(await group.evaluate(el=>el.hasAttribute('data-lifted')),'SDK owns the held state');
  await page.mouse.move(b.x+b.width/2,b.y+b.height/2,{steps:5});
  assert(await group.locator(':scope > .lg-tab-lens').evaluate(el=>el.style.transform.includes('scale(')),'SDK animates its own lens during the gesture');
  await sdk(group);await page.mouse.up();
};

/** One desktop App flow, reusable by the batch hierarchy matrix. */
export async function checkDestinationSegments(page,origin){
  const environment={platform:'desktop',theme:'dark',material:'frost',opacity:60,background:'dark',keyboard:0,safeTop:0,safeBottom:0};
  const go=scene=>page.goto(origin+'/?scene='+scene+'&data=fixture&environment='+encodeURIComponent(JSON.stringify(environment)));
  await go('devices');
  await page.locator('[data-side-open]'+live).first().click();
  const group=page.locator('[data-machine-verbs]'+live);await group.waitFor();await sdk(group);
  const original=await group.elementHandle(),before=await group.boundingBox();
  const metrics=group.locator('[data-verb=metrics]'),sessions=group.locator('[data-verb=sessions]'),files=group.locator('[data-verb=browse-files]'),browser=group.locator('[data-verb=borrow-web]');
  assert.equal(await group.locator('button[role=radio]').count(),4,'Metrics, Sessions, Files and Browser are explicit destinations');
  assert.deepEqual(await group.locator('button[role=radio]').evaluateAll(nodes=>nodes.map(node=>node.dataset.verb)),['sessions','browse-files','borrow-web','metrics'],'Machine destinations retain the reading order');
  assert.equal(await metrics.getAttribute('aria-checked'),'true','Opening a machine defaults to Metrics');
  await metrics.click();assert.equal(await group.locator('button[aria-checked=true]').count(),1,'Metrics cannot be deselected');
  await sessions.click();assert.equal(await sessions.getAttribute('aria-checked'),'true');
  assert.equal(await page.locator('[data-verb=new-session-on]'+live).count(),1,'New Session remains an independent action');
  const after=await group.boundingBox();assert(Math.abs(before.x-after.x)<1&&before.width===after.width,'New Session does not shift the destination seats');
  await metrics.focus();await page.keyboard.press('Home');assert.equal(await sessions.getAttribute('aria-checked'),'true','Home selects Sessions');
  await hold(page,group,sessions,files);assert.equal(await files.getAttribute('aria-checked'),'true','SDK drag selects Files');
  await files.click();assert.equal(await files.getAttribute('aria-checked'),'true','Clicking the active destination retains it');
  await sessions.click();await sessions.focus();await page.keyboard.press('End');assert.equal(await metrics.getAttribute('aria-checked'),'true');
  await page.keyboard.press('ArrowLeft');assert.equal(await browser.getAttribute('aria-checked'),'true');
  assert(await original.evaluate(el=>el.isConnected),'Destination SDK controller survives body changes');
  await sdk(group);
  const machines=page.locator('[data-side-open]'+live);
  if(await machines.count()>1){await machines.nth(1).click();await page.waitForFunction(()=>document.querySelector('[data-machine-verbs] button[data-verb=metrics][aria-checked=true]'));}

  await go('workspaces');await page.locator('[data-ws-row]'+live).first().click();
  const destinations=page.locator('[data-workspace-destinations]'+live);await destinations.waitFor();await sdk(destinations);
  assert.equal(await destinations.locator('button[role=radio]').count(),3,'Git Files, History and Sessions are three choices');
  const active=key=>destinations.locator(`[data-workspace-view=${key}]`);
  await hold(page,destinations,active('files'),active('history'));assert.equal(await active('history').getAttribute('aria-checked'),'true');
  await active('sessions').click();await page.locator('[data-ws-sessions-list]'+live).waitFor();assert.equal(await active('sessions').getAttribute('aria-checked'),'true');
  const alignment=await destinations.evaluate(el=>{const head=document.querySelector('[data-ws-side-head]'),a=head.querySelector('[data-glass-capsule]').getBoundingClientRect(),b=head.querySelector('[data-search-open]').getBoundingClientRect(),r=el.getBoundingClientRect();return{left:r.left,right:r.right,wantLeft:a.left,wantRight:b.right};});
  assert(Math.abs(alignment.left-alignment.wantLeft)<1&&Math.abs(alignment.right-alignment.wantRight)<1,'Workspace destination edges still align with the head actions: '+JSON.stringify(alignment));
  await active('sessions').focus();await page.keyboard.press('Home');assert.equal(await active('files').getAttribute('aria-checked'),'true');
  const unchanged=await destinations.boundingBox();assert(Math.abs(unchanged.x-alignment.left)<1&&Math.abs(unchanged.x+unchanged.width-alignment.right)<1,'Destination seats keep their span as the page changes');
  await sdk(destinations);
  await page.getByText('package.json',{exact:true}).click();await page.locator('[data-file-more]'+live).click();
  const menu=page.locator('[data-file-more-menu]'+live);await menu.waitFor();
  const actions=await menu.evaluate(el=>{const c=el.querySelector('.lg-menu-content'),r=el.getBoundingClientRect();return{h:c.clientHeight,natural:c.scrollHeight,side:el.parentElement.dataset.menuSide,rows:[...c.querySelectorAll('.lg-menu-item')].map(row=>{const b=row.getBoundingClientRect();return b.top>=r.top&&b.bottom<=r.bottom&&row.contains(document.elementFromPoint(b.x+b.width/2,b.y+b.height/2));})};});
  assert(actions.h>=actions.natural&&actions.rows.every(Boolean),'Top file menu shows every action with a real hit target');assert.equal(actions.side,'bottom','Preferred top flips when the header has no room');
  await page.keyboard.press('Escape');
  return{machine:true,workspace:true,heldSdkLens:true,keyboard:true,metricsDefault:true,alwaysSelected:true,geometry:true,headerFileMenu:true};
}
