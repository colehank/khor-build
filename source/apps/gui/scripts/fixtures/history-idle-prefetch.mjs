// Production prefetch owner; only page IO and the virtualizer's transient
// post-commit coordinates are controlled. No native gesture acceptance.
import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';
import {join,basename} from 'node:path';

export async function historyIdlePrefetch(page,{gui,base,evidence}) {
  const fixture=mkdtempSync(join(gui,'.history-idle-prefetch-check-'));
  writeFileSync(join(fixture,'index.html'),'<div id="root"></div><script type="module" src="./probe.tsx"></script>');
  writeFileSync(join(fixture,'probe.tsx'),`
import {useRef,useState,useLayoutEffect,useEffect} from 'react';import {createRoot} from 'react-dom/client';
import {useHistoryPrefetch} from '/src/hooks/use-history-prefetch';
const windowAt=older=>({pages:[{entries:[],encoded_bytes:100}],older,newer:'page:2048',latest:false});
function Probe(){const root=useRef(null),latest=useRef(false),requests=useRef([]),warmed=useRef([]);
const position=useRef({top:142,bottom:4000,firstRow:'1536:0',lastRow:'2047:0',settling:false});
const [state,setState]=useState({loaded:true,busy:false,error:null,window:windowAt('page:1536')});
useHistoryPrefetch(root,state,(_preserve,wanted)=>{requests.current.push({cursor:state.window.older,wanted});setState(value=>({...value,busy:true}));return true;},()=>false,latest,()=>position.current,direction=>warmed.current.push(direction+':'+state.window.older));
useEffect(()=>{window.__idlePrefetchReady=true;},[]);
useLayoutEffect(()=>{window.__idlePrefetch={
input:(deltaY=-800)=>root.current.dispatchEvent(new WheelEvent('wheel',{deltaY,bubbles:true})),
finish:()=>root.current.dispatchEvent(new Event('scrollend')),
receive:(readable=true)=>{const request=requests.current.at(-1);if(!request.wanted())throw Error('The original page still belongs to this reader');position.current=readable?{...position.current,top:754,firstRow:'1472:0'}:position.current;setState(value=>({...value,busy:false,window:windowAt('page:1472')}));},
state:()=>({busy:state.busy,requests:requests.current.map(({cursor})=>cursor),warmed:[...warmed.current],position:{...position.current}})};});
return <div ref={root} style={{height:800,overflow:'auto'}}><div data-virtual-list style={{height:6000}}/></div>;}
const app=createRoot(document.getElementById('root'));
app.render(<Probe/>);
window.__disposePrefetch=()=>app.unmount();
`);
  const frames=()=>page.evaluate(async()=>{for(let i=0;i<6;i++)await new Promise(requestAnimationFrame);});
  const open=async()=>{
    await page.goto(`${base}/${basename(fixture)}/index.html`);
    await page.waitForFunction(()=>!!window.__idlePrefetchReady);
    // Ending before the first animation frame must still admit this gesture.
    await page.evaluate(()=>{window.__idlePrefetch.input();window.__idlePrefetch.finish();});
    await page.waitForFunction(()=>window.__idlePrefetch.state().requests.length===1&&window.__idlePrefetch.state().busy);
    // More input can arrive while the page is held, then finish before its
    // response. That queued demand must end with the gesture too.
    await page.evaluate(()=>{window.__idlePrefetch.input();window.__idlePrefetch.finish();});
  };
  try {
    // Scroll and the virtualizer can both enqueue work for the next frame.
    // Check after the last writer in that frame, before admitting a read.
    const burst=async action=>{
      await page.goto(`${base}/${basename(fixture)}/index.html`);
      await page.waitForFunction(()=>!!window.__idlePrefetchReady&&window.__idlePrefetch.state().warmed.length>0);
      return page.evaluate(action=>new Promise(resolve=>{
        const reader=window.__idlePrefetch;
        reader.input();reader.input();reader.finish();
        requestAnimationFrame(()=>{
          const count=reader.state().requests.length;
          if(action==='dispose')window.__disposePrefetch();
          if(action==='reverse'){reader.input(800);reader.finish();}
          resolve(count);
        });
      }),action);
    };
    assert.equal(await burst('load'),0,'History demand must not read layout during the virtualizer write frame');
    await frames();
    assert.equal(await page.evaluate(()=>window.__idlePrefetch.state().requests.length),1,'Coalesced input must still load one page');
    assert.equal(await burst('reverse'),0);
    await frames();
    const reversed=await page.evaluate(()=>window.__idlePrefetch.state());
    assert.equal(reversed.requests.length,0,'Reversing before the read must retire the older demand');
    assert(reversed.warmed.includes('newer:page:1536'),'The prefetch must use the latest direction');
    assert.equal(await burst('dispose'),0);
    await frames();
    assert.equal(await page.evaluate(()=>window.__idlePrefetch.state().requests.length),0,'An unmounted reader must release queued work');
    await open();
    await page.evaluate(()=>window.__idlePrefetch.receive());await frames();
    evidence.readable=await page.evaluate(()=>window.__idlePrefetch.state());
    assert.deepEqual(evidence.readable.requests,['page:1536'],'An idle reader cannot admit another page from a transient position inside the prefill distance');
    assert(evidence.readable.warmed.includes('older:page:1472'),'The adjacent page may still warm outside the visible window');
    await page.evaluate(()=>window.__idlePrefetch.input());
    await page.waitForFunction(()=>window.__idlePrefetch.state().requests.length===2);
    evidence.renewed=await page.evaluate(()=>window.__idlePrefetch.state());
    assert.deepEqual(evidence.renewed.requests,['page:1536','page:1472'],'A new reader gesture admits the prepared page');
    await open();
    await page.evaluate(()=>window.__idlePrefetch.receive(false));
    await page.waitForFunction(()=>window.__idlePrefetch.state().requests.length===2);
    evidence.invisible=await page.evaluate(()=>window.__idlePrefetch.state());
    assert.deepEqual(evidence.invisible.requests,['page:1536','page:1472'],'The same readable-history request still crosses an invisible page after input ends');
  }finally {rmSync(fixture,{recursive:true,force:true});}
}
