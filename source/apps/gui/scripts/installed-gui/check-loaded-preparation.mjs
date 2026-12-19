// Source-only driver replay. Controlled layout/IO is not native frame proof.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
const source=readFileSync(new URL('./reading-paths.mjs',import.meta.url),'utf8');
const code=source.replace(/^import[^\n]*\n/gm,'').replace(/^export /gm,'');
const fixture=(shape,{shallow=false}={})=>{
 const state={shape,loaded:shape==='long',oldest:false,walks:0,pending:true,waits:0,inputs:[],delays:[],measuring:false,grow:false};
 const view={scrollTop:shallow?936:shape==='long'?19300:2000,scrollHeight:shallow?2000:shape==='long'?20364:3064,clientHeight:704,
  locator:()=>({first:()=>({waitFor:async()=>{}})}),
  getByText:text=>({first(){return this},waitFor:async()=>{},isVisible:async()=>text.includes(' prompt 0 ')?state.oldest:true}),
  hover:async()=>{},evaluate:async run=>run(view)};
 const page={locator:()=>({first:()=>view}),evaluate:async()=>{},mouse:{wheel:async(_x,delta)=>{
  state.inputs.push(delta);
  if(!state.measuring&&delta<-500){state.walks++;if(state.walks>=2){state.loaded=true;state.oldest=true;view.scrollHeight=6000;view.scrollTop=0;return;}}
  view.scrollTop=Math.max(0,Math.min(view.scrollHeight-view.clientHeight,view.scrollTop+delta));
  if(state.measuring&&delta<0&&(state.grow||!state.loaded)){view.scrollHeight+=204;if(state.grow!=='height')view.scrollTop+=204;state.grow=false;}
 }}};
 const waitRailLayout=async()=>{state.waits++;state.pending=false;return{finish:async()=>{}}};
 const api=new Function('assert','openRow','delay','waitRailLayout',code+';return {prepareViewport,exercise};')(assert,async()=>{},async ms=>{if(state.measuring)state.delays.push(ms)},waitRailLayout);
 return{state,page,view,api};
};
for(const shape of ['tools','short','long']){
 const {state,page,api}=fixture(shape);
 const data={shape,provider:'codex',legacyId:'synthetic',turns:shape==='short'?16:shape==='tools'?24:256,decodedBytes:shape==='long'?19*1024*1024:3*1024*1024};
 await api.prepareViewport(page,data,'/synthetic-output');
 assert(state.loaded,shape+': loaded measurement must first admit all small-source content or use an interior large-source range');
 assert(!state.pending,shape+': pending content/layout must settle before checkpoint');
 if(shape!=='long')assert(state.oldest,shape+': real wheel preload reached the first synthetic source turn');
 state.measuring=true;state.inputs=[];
 for(let round=0;round<30;round++)await api.exercise(page);
 assert.equal(state.inputs.length,180);assert.deepEqual(state.inputs.slice(0,6),[50,50,50,-50,-50,-50]);
 assert.equal(state.delays.length,240);assert.deepEqual(state.delays.slice(0,8),[100,100,100,250,100,100,100,250]);
 state.grow=true;
 await assert.rejects(api.exercise(page),/original offset|loaded.*(?:height|window)|content.*changed/,'growth during measurement remains a hard failure');
 state.grow='height';
 await assert.rejects(api.exercise(page),/loaded history window height changed/,'content growth without offset motion is also excluded from a loaded sample');
}
{
 const {api,page}=fixture('long',{shallow:true});
 await assert.rejects(api.prepareViewport(page,{shape:'long',turns:256},'/synthetic-output'),/loaded.*(?:boundary|range)|prefetch/,'180px of spare alone is not enough beside an unloaded edge');
}
console.log('PASS loaded prerequisites: real small-source preload, settled content, interior large-source range; original 30x6 wheel/offset and growth rejection remain');
