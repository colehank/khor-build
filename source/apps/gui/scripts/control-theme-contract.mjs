// These functions run inside the fixture page. Paint values remain there;
// reports contain fixed booleans/numbers, never images, CSS values or hashes.
export function observeControlTheme({selector,themedSelector}){
 if(window.__rc44ControlTheme)throw Error('theme observation already active');
 const node=document.querySelector(selector);if(!node)throw Error('theme material missing');
 const read=()=>{const style=getComputedStyle(node),edge=getComputedStyle(node,'::after'),box=node.getBoundingClientRect();return{rim:node.style.getPropertyValue('--lg-rim'),edge:edge.backgroundImage,shine:Number.parseFloat(style.getPropertyValue('--lg-rim-shine')),width:box.width,height:box.height};};
 const before=read(),themed=themedSelector?document.querySelector(themedSelector):null;
 if(themedSelector&&!themed)throw Error('themed SDK witness missing');
 const readThemed=()=>themed?{rim:themed.style.getPropertyValue('--lg-rim'),shine:Number.parseFloat(getComputedStyle(themed).getPropertyValue('--lg-rim-shine'))}:null,beforeThemed=readThemed();
 if(document.documentElement.dataset.theme!=='light'||!before.rim||before.edge==='none'||!before.edge||before.shine!==0)throw Error('main edge skin must begin in its actual light contract');
 if(beforeThemed&&(!beforeThemed.rim||!(beforeThemed.shine>0)))throw Error('the SDK witness must retain its actual theme lighting');
 let writes=0;const observer=new MutationObserver(rows=>{writes+=rows.length;});observer.observe(node,{attributes:true,attributeFilter:['style','data-rim']});
 const facts=()=>{const after=read(),afterThemed=readThemed();return{connected:node.isConnected&&(!themed||themed.isConnected),themeChanged:document.documentElement.dataset.theme==='dark',edgeChanged:!!after.edge&&after.edge!=='none'&&after.edge!==before.edge,transparentRim:before.shine===0&&after.shine===0,rimChanged:before.rim!==after.rim,sdkWrites:writes,sameGeometry:after.width===before.width&&after.height===before.height,sdkThemeChanged:beforeThemed?!!afterThemed?.rim&&afterThemed.rim!==beforeThemed.rim&&afterThemed.shine!==beforeThemed.shine:null};};
 window.__rc44ControlTheme={facts,stop(){observer.disconnect();delete window.__rc44ControlTheme;}};
}
export function controlThemeSettled(){
 const facts=window.__rc44ControlTheme?.facts();return !!facts&&facts.connected&&facts.themeChanged&&facts.edgeChanged&&facts.transparentRim&&facts.sameGeometry&&facts.sdkThemeChanged!==false;
}
export function stopControlTheme(){
 const state=window.__rc44ControlTheme;if(!state)return null;const facts=state.facts();state.stop();return facts;
}
