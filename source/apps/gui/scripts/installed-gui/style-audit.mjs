// Observation only: no patched CSS/DOM methods, clocks, callbacks or RAF loop.
// The owning runner retains native target/process proof and frame thresholds.
export function installStyleAudit(){
 if(window.__rc44StyleAudit)throw Error('style audit already active');
 const origin=performance.timeOrigin;
 const attrs=['style','class','transform','x','y','width','height','stdDeviation','data-on','data-selected','aria-selected','data-away','data-under','data-lensing','data-refracting','data-rim','data-drawn','data-theme','data-scroll-before'];
 const properties=['opacity','transform','scale','translate','boxShadow','filter','backdropFilter','backgroundColor','backgroundImage','color','width','height','clipPath','visibility'];
 const names=['breath','pill-signal-breathe','pill-signal-arrive','pill-signal-settle','pill-upload-arrow','tab-load','lg-spinner','lg-progress','lg-progress-pulse'];
 const cssProperties=['opacity','transform','scale','translate','box-shadow','filter','backdrop-filter','background-color','background-image','color','width','height','clip-path','visibility','--lg-lift','--lg-lift-y','--lg-rest','--lg-under','--lg-edge-top','--lg-edge-bottom','--window-ground-clip','--band-h','--lg-rim','--lg-rim-bright','--lg-filter','--lg-x','--lg-y','--lg-scroll-gutter','transform-origin','mask-image','-webkit-mask-image'];
 const parts=['lg-tab-lens','lg-segmented-thumb','lg-tab-tint','lg-tab-row','lg-tab-lensed','lg-tab-labels','lg-tab-bar-glass','lg-drawn','lg-button','lg-scroll-edge','lg-scroll-area','lg-scroller','lg-tab-bar','lg-segmented'];
 const owners=['[data-deck-strip-material]','[data-session-glass-decoration]','[data-app-sidebar-material]','[data-navigation-glass-decoration]','[data-app-glass-layer]','[data-landing-strip],[data-float-nav]','[data-import-header]','[data-new-session-header]','[data-conversation-composer],[data-chat-box]','[data-session-header]','[data-chat-scroll]','[data-app-sidebar]','[data-session-bar]','[data-history-scrollbar]'];
 const descriptions=new WeakMap();
 const describe=el=>{
  if(!descriptions.has(el)){
   const copy=el.closest('[inert][aria-hidden=true]');
   const inertCopy=!!copy&&['lg-tab-bar','lg-segmented','lg-button','lg-switch','lg-slider','lg-input','lg-dialog'].some(name=>copy.classList?.contains(name)&&copy.parentElement?.classList.contains(name));
   descriptions.set(el,{partCode:parts.findIndex(name=>el.classList?.contains(name))+1,ownerCode:owners.findIndex(selector=>el.matches?.(selector)||el.closest(selector))+1,
    tagCode:['DIV','SPAN','BUTTON','SVG','G','FILTER','FEIMAGE','FEDISPLACEMENTMAP','FECOLORMATRIX','FECOMPOSITE','CANVAS','INPUT'].indexOf(el.tagName?.toUpperCase())+1,inertCopy});
  }
  return descriptions.get(el);
 };
 const category=el=>{
  if(el===document.documentElement||el.id==='root')return 1;
  const has=key=>el.classList?.contains(key);
  if(has('lg-tab-lens')||has('lg-segmented-thumb')||has('lg-tab-tint')||has('lg-tab-row'))return 2;
  if(has('lg-scroll-edge')||has('lg-scroll-area')||has('lg-scroller'))return 3;
  if(el.hasAttribute('data-pill-signal'))return 7;
  if(has('animate-tab-load'))return 8;
  if(has('lg-spinner')||el.closest('.lg-spinner'))return 9;
  if(has('lg-progress')||el.closest('.lg-progress'))return 10;
  if(el.hasAttribute('data-composer-text')||el.hasAttribute('data-chat-composer'))return 11;
  if(el.hasAttribute('data-history-scrollbar')||el.hasAttribute('data-history-thumb'))return 12;
  if(el.hasAttribute('data-chat-column'))return 13;
  if(el.hasAttribute('data-index'))return 5;
  if(el.closest('defs,filter'))return 6;
  if(has('lg-glass'))return 4;
  return 0;
 };
 const ids=new WeakMap();let serial=0;
 const id=el=>{if(!ids.has(el))ids.set(el,serial<512?++serial:0);return ids.get(el)};
 let observerDurationMs=0,animationReadMs=0;
 const animations=()=>{
  const started=performance.now();
  const rows=new Map();let inspected=0,omitted=0;
  for(const animation of document.getAnimations?.()??[]){
   if(inspected++>=512){omitted++;continue;}
   const el=animation.effect?.target;if(!(el instanceof Element))continue;
   const frames=animation.effect.getKeyframes?.()??[],keys=new Set();
   for(const frame of frames.slice(0,128))for(const key of Object.keys(frame))if(!['offset','computedOffset','easing','composite'].includes(key))keys.add(properties.indexOf(key)+1);
   const row={targetCode:category(el),targetOrdinal:id(el),...describe(el),animationCode:names.indexOf(animation.animationName)+1,
    playStateCode:['running','paused','finished','idle'].indexOf(animation.playState)+1,
    propertyCodes:[...keys].sort((a,b)=>a-b),connected:el.isConnected,parked:!!el.closest('[data-screen-under],[hidden],[inert]'),keyframesTruncated:frames.length>128};
   const key=JSON.stringify(row),prior=rows.get(key);if(prior)prior.count++;else rows.set(key,{...row,count:1});
  }
  animationReadMs+=performance.now()-started;
  return{supported:typeof document.getAnimations==='function',rows:[...rows.values()],omitted};
 };
 let began=performance.now(),records=0,startedAnimations=animations();const groups=new Map(),inline=new Map();
 const inspect=mutations=>{
  const started=performance.now(),styled=new Set();
  for(const mutation of mutations){
   const el=mutation.target;if(!(el instanceof Element))continue;
   records++;const attributeCode=attrs.indexOf(mutation.attributeName)+1,targetCode=category(el),targetOrdinal=id(el),key=[targetCode,targetOrdinal,attributeCode].join(':');
   let row=groups.get(key);if(!row)groups.set(key,row={targetCode,targetOrdinal,...describe(el),attributeCode,records:0,equalFinal:0,differentFinal:0});row.records++;
   if(mutation.oldValue===el.getAttribute(mutation.attributeName))row.equalFinal++;else row.differentFinal++;
   // Presence, not an invented per-property write count. No values exported.
   if(attributeCode===1&&!styled.has(el)){styled.add(el);for(let code=0;code<cssProperties.length;code++)if(el.style?.getPropertyValue(cssProperties[code])){const key=[targetCode,targetOrdinal,code+1].join(':');inline.set(key,{targetCode,targetOrdinal,propertyCode:code+1});}}
  }
  observerDurationMs+=performance.now()-started;
 };
 const observer=new MutationObserver(inspect);observer.observe(document.documentElement,{attributes:true,attributeOldValue:true,attributeFilter:attrs,subtree:true});
 const snapshot=({stop=false,reset=false}={})=>{
  inspect(observer.takeRecords());if(stop)observer.disconnect();
  const ended=performance.now(),endAnimations=animations(),result={schema:1,timeOrigin:origin,durationMs:ended-began,observerDurationMs,animationReadMs,records,targets:serial,mutations:[...groups.values()],inlineProperties:[...inline.values()],animationsStart:startedAnimations,animationsEnd:endAnimations,
   scope:'attribute records compare old values with batch-final attributes; inline property presence and real animation keyframe names only; no frame or S5 pass'};
  if(reset){began=performance.now();records=0;observerDurationMs=0;animationReadMs=0;groups.clear();inline.clear();startedAnimations=endAnimations;}
  if(stop)delete window.__rc44StyleAudit;
  return result;
 };
 window.__rc44StyleAudit={snapshot};return{schema:1,timeOrigin:origin,animations:startedAnimations};
}
export const startStyleAudit=page=>page.evaluate(installStyleAudit);
export const styleAuditSnapshot=(page,{stop=false,reset=false}={})=>page.evaluate(options=>{
 if(!window.__rc44StyleAudit)throw Error('style audit is not active');return window.__rc44StyleAudit.snapshot(options);
},{stop,reset});
