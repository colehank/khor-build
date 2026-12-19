import assert from 'node:assert/strict';
import path from 'node:path';

/** Distinct target inventories and late replies must never borrow the viewer's
 * executable. All commands, including creation, remain inside explicit fixtures. */
export async function checkAgentInventory(browser,{port,report,engine,width,theme}){
  const name=`agent-inventory-${engine}-${width}-${theme}`;
  const context=await browser.newContext({viewport:{width,height:900},isMobile:width<500,hasTouch:width<500});
  const page=await context.newPage(),errors=[];
  page.setDefaultTimeout(15000);page.on('pageerror',error=>errors.push(String(error)));
  try{
    const environment=JSON.stringify({platform:width<500?'ios':'desktop',theme,material:'frost',opacity:20,keyboard:0,safeTop:0,safeBottom:0,background:theme});
    await page.goto(`http://127.0.0.1:${port}/app/?scene=gui&machines=3&data=fixture&environment=${encodeURIComponent(environment)}`);
    assert.equal(await page.locator('html').getAttribute('data-lab-source'),'fixture');
    const remote=await page.evaluate(async()=>{
      const devices=await(await fetch('/api/devices',{method:'POST',body:'{}'})).json();
      const remote=devices.find(machine=>!machine.me&&machine.hosts);
      const here=devices.find(machine=>machine.me);
      if(!here||!remote)throw new Error('Missing fixture hosts');
      const original=window.fetch.bind(window);window.__inventoryCalls=[];
      window.fetch=async(input,init)=>{
        const request=new Request(input,init),url=new URL(request.url);
        if(url.pathname==='/api/session_import'){
          const body=await request.clone().json();
          if(body.action.kind==='inventory'){
            window.__inventoryCalls.push(body);
            const local=body.home===here.id;
            await new Promise(resolve=>setTimeout(resolve,local?1000:100));
            const ids=local?['local-only']:['remote-gui-a','remote-gui-b','remote-term'];
            return Response.json({kind:'inventory',home:body.home,value:{runner:'npx',agents:ids.map(id=>({id,name:id,program:'/opt/Agent Programs/'+id,config:null,road:id.includes('gui')?'native-acp':'terminal',said:id,capabilities:[],registry:null}))}});
          }
        }
        if(url.pathname==='/api/open_shell'){
          window.__fixtureShell=await request.json();return Response.json('gui/ai-elements-review');
        }
        return original(input,init);
      };
      const directory=await(await original('/api/ls',{method:'POST',body:JSON.stringify({machine:remote.name,path:''})})).json();
      return {...remote,root:directory.path};
    });
    if(width<500)await page.locator('[data-session-new]:visible').click();
    else await page.locator('[data-session-tabs] [data-tab-new]:visible').first().click();
    const form=page.locator('[data-new-session-page]:visible');await form.waitFor();
    await page.waitForFunction(()=>window.__inventoryCalls.length>0);
    await form.locator('[data-new-session-machines] input').click();
    await page.locator('[data-choice-option]').filter({hasText:remote.shown}).click();
    await page.waitForFunction(()=>document.querySelector('[data-new-session-launch]')?.getAttribute('data-selected')==='agent:remote-gui-a');
    // Let the first host's delayed response arrive after the new target.
    await page.waitForTimeout(1100);
    assert.equal(await form.locator('[data-new-session-machines]').getAttribute('data-machine'),remote.name);
    assert.equal(await form.locator('[data-new-session-launch]').getAttribute('data-selected'),'agent:remote-gui-a');
    await form.locator('[data-new-session-launch] textarea').click();
    for(const id of ['agent:remote-gui-a','agent:remote-gui-b','term:remote-term'])await page.locator(`[data-choice-option="${id}"]`).waitFor();
    assert.equal(await page.locator('[data-choice-option="term:local-only"]').count(),0);
    await page.locator('[data-choice-option="term:remote-term"]').click();
    assert.equal(await form.locator('[data-acp-setup]').count(),0,'TUI does not initialize an ACP session');
    await form.locator('[data-new-session-dir]').fill(remote.root);
    await page.screenshot({path:path.join(report,name+'.png')});
    await form.locator('[data-new-session-create]').click();
    await page.waitForFunction(()=>!!window.__fixtureShell);
    const shell=await page.evaluate(()=>window.__fixtureShell);
    assert.equal(shell.machine,remote.name);assert.equal(shell.cwd,remote.root);
    assert.deepEqual(shell.argv,['/opt/Agent Programs/remote-term']);
    assert.equal(shell.command,'','The executable is argv, not a guessed shell command');
  }catch(error){errors.push(String(error));await page.screenshot({path:path.join(report,name+'-failure.png')}).catch(()=>{});}
  finally{await context.close();}
  return {name,errors};
}
