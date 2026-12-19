// Actual attachment/viewport owners, with only the system keyboard animation
// controlled. No xterm, transport or native iOS acceptance is claimed here.
import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';
import {join,basename} from 'node:path';

export async function attachmentHandoff(page,{gui,base,evidence}) {
  const fixture=mkdtempSync(join(gui,'.attachment-handoff-check-'));
  writeFileSync(join(fixture,'index.html'),'<meta name="viewport" content="width=device-width,initial-scale=1"><style>body{margin:0}#root{height:var(--app-h,100dvh)}main{height:100%}</style><div id="root"></div><script type="module" src="./probe.tsx"></script>');
  writeFileSync(join(fixture,'probe.tsx'),`
import {useRef,useLayoutEffect} from 'react';import {createRoot} from 'react-dom/client';import {flushSync} from 'react-dom';
import {useAttachmentPanel} from '/src/hooks/use-attachment-panel';
import {followVisualViewport,footHeld,keyboardShown} from '/src/lib/viewport';followVisualViewport();
function Probe(){const field=useRef(null),viewport=useRef(null);const panel=useAttachmentPanel({field:()=>field.current,viewport,scope:'handoff',terminal:true});
useLayoutEffect(()=>{window.__panel={show:()=>flushSync(()=>panel.show()),close:(resume=true)=>flushSync(()=>panel.close(resume)),
state:()=>({open:panel.open,held:footHeld(),shown:keyboardShown(),height:viewport.current.getBoundingClientRect().height,mode:field.current.getAttribute('inputmode')})};});
return <main ref={viewport}><textarea ref={field} inputMode="text"/><button onClick={()=>panel.show()}>Open</button><button onClick={()=>panel.close()}>Close</button></main>;}
createRoot(document.getElementById('root')).render(<Probe/>);
`);
  try {
    await page.addInitScript(()=>{
      let cover=300,timer;
      const viewport=new EventTarget();Object.assign(viewport,{scale:1,offsetTop:0,offsetLeft:0});
      Object.defineProperties(viewport,{height:{get:()=>innerHeight-cover},width:{get:()=>innerWidth}});
      Object.defineProperty(window,'visualViewport',{configurable:true,value:viewport});
      const change=value=>{cover=value;viewport.dispatchEvent(new Event('resize'));};
      document.addEventListener('focusin',event=>{
        if(!event.target?.matches('textarea'))return;
        clearTimeout(timer);
        if(event.target.getAttribute('inputmode')==='text'){
          change(160);timer=setTimeout(()=>change(300),45);
        }else change(0);
      });
    });
    await page.goto(`${base}/${basename(fixture)}/index.html`);
    await page.locator('textarea').focus();await page.waitForTimeout(250);
    evidence.before=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.before.shown,true,'The initial system keyboard has settled');
    await page.evaluate(()=>window.__panel.show());await page.waitForTimeout(20);
    evidence.open=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.open.held,300);
    // The old settled "shown" flag is deliberately still true while the
    // keyboard is lowered. Returning it starts at 160px, then reaches 300px.
    evidence.firstFrame=await page.evaluate(()=>{window.__panel.close();return window.__panel.state();});
    assert.equal(evidence.firstFrame.height,evidence.before.height,'An explicit close retains the viewport through the first returning-keyboard frame');
    assert.equal(evidence.firstFrame.held,300);
    evidence.repeatedClose=await page.evaluate(()=>{window.__panel.close(false);return window.__panel.state();});
    assert.equal(evidence.repeatedClose.mode,'text','A late completion cannot lower the returning keyboard again');
    assert.equal(evidence.repeatedClose.height,evidence.before.height);
    await page.waitForTimeout(250);
    evidence.settled=await page.evaluate(()=>window.__panel.state());
    assert.equal(evidence.settled.height,evidence.before.height);
    assert.equal(evidence.settled.held,null,'The settled system keyboard releases the temporary reservation');
  }finally {rmSync(fixture,{recursive:true,force:true});}
}
