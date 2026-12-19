import assert from 'node:assert/strict';
import {mkdirSync,mkdtempSync,writeFileSync,symlinkSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {createServer} from 'vite';
import {chromium,webkit} from 'playwright-core';

const gui=fileURLToPath(new URL('..',import.meta.url));
const report=process.env.MENU_RELEASE_REPORT??tmpdir();mkdirSync(report,{recursive:true});
const out=mkdtempSync(path.join(report,'menu-release-'));
symlinkSync(path.join(gui,'node_modules'),path.join(out,'node_modules'),'dir');
writeFileSync(path.join(out,'index.html'),'<html data-theme="dark" data-glisse-refraction="off"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="data:,"><div id="root"></div><script type="module" src="./probe.tsx"></script></html>');
writeFileSync(path.join(out,'probe.tsx'),`
import React,{useState}from'react';import{createRoot}from'react-dom/client';
import{RowMenu}from'${gui}/src/components/RowMenu';import{AppContextMenu}from'${gui}/src/components/ui/context-menu';import{ActionMenu}from'${gui}/src/components/ui/action-menu';import{AppMenu}from'${gui}/src/components/ui/dropdown-menu';import{IconMore}from'${gui}/src/components/icons';
import'glisse/styles.css';import'${gui}/src/styles/tokens.css';import'${gui}/src/styles/app.css';import'${gui}/src/styles/glisse-theme.css';
window.calls={actions:0,background:0,parent:0,forms:0,tails:[]};
document.addEventListener('click',event=>{if(event.isTrusted&&event.detail>0&&window.calls.actions)window.calls.tails.push({target:event.target.tagName,detail:event.detail})},true);
function Probe(){const[kind]=useState(()=>new URLSearchParams(location.search).get('kind')),[reject]=useState(()=>new URLSearchParams(location.search).has('reject')),[mounted,setMounted]=useState(true);
 const run=()=>{window.calls.actions++;if(reject)return Promise.reject(new Error('fixture refusal'));setMounted(false)};
 const items=[{label:'Perform action',onSelect:run}];
 const trigger=<button data-trigger style={{padding:12}}>Open actions</button>;
 return <><button data-background style={{position:'fixed',inset:0,width:'100%',height:'100%',textAlign:'end',padding:20}} onClick={()=>window.calls.background++}>Open background row</button>
 <div onClick={()=>window.calls.parent++} style={{position:'relative',zIndex:1,margin:32,width:'max-content'}}>{mounted&&(kind==='row'?<RowMenu items={[{key:'perform',label:'Perform action',run}]}>{trigger}</RowMenu>:kind==='context'?<AppContextMenu aria-label='Context actions' items={items}>{trigger}</AppContextMenu>:kind==='menu'?<AppMenu aria-label='Menu actions' icon={<IconMore/>} items={items}/>:<ActionMenu label='Action choices' trigger={trigger} items={items} footer={<><input data-inline aria-label='Inline draft' onClick={()=>window.calls.forms++}/><button data-inline-action onClick={()=>window.calls.forms++}>Inline action</button></>}/>)}</div></>};
createRoot(document.getElementById('root')).render(<Probe/>);`);

let server,browser;const results=[];
try{
  server=await createServer({configFile:path.join(gui,'vite.config.ts'),root:gui,cacheDir:path.join(out,'vite'),optimizeDeps:{entries:[path.join(out,'index.html')]},server:{host:'127.0.0.1',port:0,hmr:false,fs:{allow:[gui,out]}},logLevel:'error'});
  await server.listen();const base='http://127.0.0.1:'+server.httpServer.address().port;
  const engines=(process.env.ENGINE??process.env.QUALITY_ENGINES??'chromium,webkit').split(',').map(value=>value.trim());
  assert(engines.length&&engines.every(engine=>['chromium','webkit'].includes(engine)));
  for(const engine of engines){
    browser=await(engine==='webkit'?webkit:chromium).launch({headless:true});
    const cases=[...['row','context','action','menu'].flatMap(kind=>['touch','mouse','keyboard'].map(input=>({kind,input}))),{kind:'row',input:'touch',reject:true},{kind:'action',input:'touch',form:true},{kind:'action',input:'mouse',form:true},{kind:'row',input:'touch',cancel:true}];
    for(const test of cases){
      const name=[engine,test.kind,test.input,test.reject?'reject':test.form?'form':test.cancel?'cancel':'close'].join('-');
      const context=await browser.newContext({viewport:{width:test.input==='touch'?390:1280,height:700},hasTouch:test.input==='touch',isMobile:test.input==='touch'});
      const page=await context.newPage(),errors=[];page.setDefaultTimeout(10000);page.on('pageerror',error=>errors.push(error.message));
      try{
        await page.goto(base+'/@fs/'+out+'/index.html?kind='+test.kind+(test.reject?'&reject=1':''));
        const source=page.locator('[data-trigger], [data-slot=app-menu]>button').first();await source.waitFor();
        if(['row','context'].includes(test.kind)){
          if(engine==='chromium'&&test.input==='touch'){
            const at=await source.boundingBox(),cdp=await context.newCDPSession(page);
            await cdp.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x:at.x+at.width/2,y:at.y+at.height/2}]});
            await page.locator('.lg-menu-card[data-phase=open]').waitFor();
            await cdp.send('Input.dispatchTouchEvent',{type:'touchEnd',touchPoints:[]});await cdp.detach();
          }else await source.click({button:'right'});
        }else await source.click();
        const menu=page.locator('.lg-menu-card[data-phase=open]:not([inert], [inert] *)');await menu.waitFor();
        await page.waitForFunction(()=>[...document.querySelectorAll('.lg-menu-card[data-phase=open]')].some(node=>getComputedStyle(node.querySelector('.lg-menu-surface')).opacity==='1'));
        await page.evaluate(()=>window.calls.parent=0);
        if(test.form){
          const field=page.getByRole('textbox',{name:'Inline draft'});if(test.input==='touch')await field.tap();else await field.click();
          assert(await field.evaluate(node=>node===document.activeElement),'Inline form keeps its native focus');
          await field.fill('preserved draft');
          const inline=page.locator('[data-inline-action]');if(test.input==='touch')await inline.tap();else await inline.click();
          assert.equal(await page.evaluate(()=>window.calls.forms),2,'Inline controls keep their native clicks');
          assert.equal(await field.inputValue(),'preserved draft');assert.equal(await page.evaluate(()=>window.calls.actions),0);
          await page.keyboard.press('Escape');await menu.waitFor({state:'hidden'});
        }else if(test.cancel){
          await page.touchscreen.tap(360,650);await menu.waitFor({state:'hidden'});
          assert.equal(await page.evaluate(()=>window.calls.background),0,'Outside cancellation only closes');
        }else{
          const item=menu.getByRole('menuitem',{name:'Perform action'});
          const invoke=()=>test.input==='touch'?item.tap():test.input==='keyboard'?item.press('Enter'):item.click();
          await invoke();await page.waitForFunction(()=>window.calls.actions===1);
          if(test.reject){await invoke();await page.waitForFunction(()=>window.calls.actions===2);assert(await menu.isVisible(),'Rejected action retains its menu');await page.keyboard.press('Escape');}
          await menu.waitFor({state:'hidden'});
          const calls=await page.evaluate(()=>window.calls);
          assert.equal(calls.background,0,'A menu selection must not open the background row');
          assert.equal(calls.parent,0,'A menu action must not activate its owning row through a portal');
          assert.deepEqual(calls.tails,[],'A menu gesture must not leak its compatibility click after selection');
        }
        assert.equal(await page.evaluate(()=>window.calls.parent),0,'Menu controls stay inside their interaction surface');
        if(test.input==='touch')await page.touchscreen.tap(360,650);else await page.mouse.click(360,650);
        assert.equal(await page.evaluate(()=>window.calls.background),1,'The next deliberate gesture is not swallowed');
        assert.deepEqual(errors,[]);results.push({name,passed:true,calls:await page.evaluate(()=>window.calls)});
      }catch(error){results.push({name,passed:false,error:String(error.stack??error),pageErrors:errors,calls:await page.evaluate(()=>window.calls).catch(()=>null)});await page.screenshot({path:path.join(out,name+'.png')}).catch(()=>{});}
      finally{await context.close();}
    }
    await browser.close();browser=null;
  }
  writeFileSync(path.join(out,'results.json'),JSON.stringify(results,null,2));
  console.log(JSON.stringify({out,results},null,2));assert(results.every(result=>result.passed),'Menu release regression failed; see '+out);
}finally{await browser?.close();await server?.close();rmSync(path.join(out,'node_modules'),{force:true});}
