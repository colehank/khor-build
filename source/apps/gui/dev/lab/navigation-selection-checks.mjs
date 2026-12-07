import assert from 'node:assert/strict';

/** Read the SDK's painted selection copy, not its intentionally transparent
 * accessible label. Both navigation shapes must retain Khor's brand ink. */
export async function checkNavigationSelection(page,{desktop}) {
  const selector=(desktop?'[data-landing-strip]':'[data-float-nav]')+':not([aria-hidden="true"])';
  const bar=page.locator(selector);
  await bar.waitFor();
  await page.waitForFunction(selector=>{
    const bar=document.querySelector(selector);
    return !bar.classList.contains('lg-tab-bar')||bar.hasAttribute('data-ready');
  },selector);
  const paint=await bar.evaluate((bar,desktop)=>{
    const pen=document.createElement('canvas').getContext('2d');
    const rgba=value=>{pen.clearRect(0,0,1,1);pen.fillStyle=value;pen.fillRect(0,0,1,1);return [...pen.getImageData(0,0,1,1).data]};
    const tabs=[...bar.querySelectorAll('[role=tab]')],selected=tabs.findIndex(el=>el.getAttribute('aria-selected')==='true');
    const copies=[...bar.querySelectorAll('.lg-tab-tint .lg-tab-copy')];
    const glyph=(copies[selected]??tabs[selected])?.querySelector('svg');
    const original=tabs[selected]?.querySelector('svg');
    const token=getComputedStyle(bar).getPropertyValue('--rail-on-ink');
    const box=el=>{const r=el.getBoundingClientRect();return {y:r.y,height:r.height,radius:Math.min(parseFloat(getComputedStyle(el).borderRadius),r.height/2)}};
    const capsule=document.querySelector('[data-tab-capsule]');
    const material=bar.querySelector(':scope > .lg-tab-bar-glass')??bar;
    const tabSelection=capsule?.querySelector('.glass-sel');
    const selection=bar.querySelector('.lg-tab-tint')??tabs[selected];
    const tabBox=tabs[selected]?.getBoundingClientRect(),iconBox=original?.getBoundingClientRect();
    return {selected,brand:rgba(token),ink:glyph?rgba(getComputedStyle(glyph).color):null,
      icon:iconBox&&{size:iconBox.width,expected:parseFloat(getComputedStyle(bar).getPropertyValue(desktop?'--ctl-glyph':'--nav-glyph')),
        x:iconBox.x+iconBox.width/2-tabBox.x-tabBox.width/2,y:iconBox.y+iconBox.height/2-tabBox.y-tabBox.height/2},
      bar:box(bar),capsule:capsule?box(capsule):null,
      material:material?rgba(getComputedStyle(material).backgroundColor):null,
      capsuleMaterial:capsule?rgba(getComputedStyle(capsule).backgroundColor):null,
      selection:selection?rgba(getComputedStyle(selection).backgroundColor):null,
      tabSelection:tabSelection?rgba(getComputedStyle(tabSelection).backgroundColor):null};
  },desktop);
  assert(paint.selected>=0,'A current primary destination remains selected');
  assert.deepEqual(paint.ink,paint.brand,'The visible selected navigation icon uses brand ink: '+JSON.stringify(paint));
  assert(Math.abs(paint.icon.size-paint.icon.expected)<1,'Navigation retains its existing icon scale');
  if(desktop)assert(Math.abs(paint.icon.x)<1&&Math.abs(paint.icon.y)<1,'The icon-only desktop item remains centered');
  if(desktop&&paint.capsule){
    assert(Math.abs(paint.bar.y-paint.capsule.y)<1&&Math.abs(paint.bar.height-paint.capsule.height)<1,'Primary and content navigation share their top edge and height');
    assert.equal(paint.bar.radius,paint.capsule.radius,'Peer navigation capsules share their corner geometry');
    assert.deepEqual(paint.material,paint.capsuleMaterial,'Peer navigation capsules use the same balanced glass');
    if(paint.tabSelection)assert.deepEqual(paint.selection,paint.tabSelection,'Navigation uses the same neutral selection material as content tabs');
  }
  return paint;
}
