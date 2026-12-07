import assert from 'node:assert/strict';

// Observe the real held selector, including its first displayed frame.
export async function checkFanBackdrop(page){
 const layer=page.locator('[data-session-selector-backdrop],[data-lab-left-fan] > .deck-selector-dimmer');
 assert.equal(await layer.count(),1,'One background blur layer owns the held session');
 const actual=await layer.evaluate(el=>{
  const rect=el.getBoundingClientRect(),style=getComputedStyle(el),animations=[];
  for(let at=el;at&&at!==document.body;at=at.parentElement){const css=getComputedStyle(at);if(css.animationName!=='none')animations.push(css.animationName);}
  return {left:rect.left,top:rect.top,right:rect.right,bottom:rect.bottom,background:style.backgroundColor,image:style.backgroundImage,filter:style.backdropFilter||style.webkitBackdropFilter,opacity:style.opacity,animations};
 });
 assert.equal(actual.image,'none','Opening must not lay a dark gradient over the conversation');
 assert.equal(actual.background,'rgba(0, 0, 0, 0)','The normal background only blurs; it does not dim');
 assert.match(actual.filter,/blur\([1-9][\d.]*px\)/,'Native blur is applied immediately');
 assert.equal(actual.opacity,'1','The blur layer is never opacity-ramped');
 const cutout=await layer.evaluate(el=>{
  const clip=getComputedStyle(el).clipPath,raw=clip.match(/^path\(evenodd,\s*"(.*)"\)$/)?.[1];
  if(!raw)return{supported:false};
  const held=document.querySelector('[data-deck-band][data-band-steer-phase="steering"]'),pill=held.closest('[data-deck-pill]')??held;
  const box=el.getBoundingClientRect(),r=pill.getBoundingClientRect(),ctx=document.createElement('canvas').getContext('2d'),path=new Path2D(raw);
  const contains=(x,y)=>ctx.isPointInPath(path,x-box.left,y-box.top,'evenodd');
  return{supported:CSS.supports('clip-path',clip),center:contains(r.left+r.width/2,r.top+r.height/2),corner:contains(r.left+1,r.top+1),below:r.bottom+1<box.bottom?contains(r.left+r.width/2,r.bottom+1):true};
 });
 assert(cutout.supported,'The browser applies the capsule cutout');
 assert.equal(cutout.center,false,'The held pill stays clear');
 assert.equal(cutout.corner,true,'Blur reaches the background around the rounded capsule');
 assert.equal(cutout.below,true,'Background beneath the pill still blurs');
 assert.deepEqual(actual.animations,[],'The background must not inherit the candidates fade-in');
 const expected=await page.locator('[data-deck-band][data-band-steer-phase="steering"]').first().evaluate(el=>{
  const host=(el.closest('[data-session-screen]')??el.closest('[data-file-page],[data-deck-explore-host]')).getBoundingClientRect(),v=visualViewport;
  return{left:Math.max(host.left,v?.offsetLeft??0),top:Math.max(host.top,v?.offsetTop??0),right:Math.min(host.right,(v?.offsetLeft??0)+(v?.width??innerWidth)),bottom:Math.min(host.bottom,(v?.offsetTop??0)+(v?.height??innerHeight))};
 });
 for(const side of ['left','top','right','bottom'])assert(Math.abs(actual[side]-expected[side])<1,`Background ${side} covers the whole visible session, including header and composer: ${JSON.stringify({actual,expected})}`);
 return actual;
}
