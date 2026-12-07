import assert from 'node:assert/strict';
import path from 'node:path';

/** The session browser and workspace landing retain one ground and owned scroll depths. */
export async function checkWorkspaceChrome(browser,{port,report,engine}){
 const context=await browser.newContext({viewport:{width:1400,height:900}}),page=await context.newPage(),errors=[],evidence={};
 page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
 const environment={platform:'desktop',theme:'dark',material:'frost',opacity:60,background:'dark',keyboard:0,safeTop:0,safeBottom:0};
 const go=scene=>page.goto(`http://127.0.0.1:${port}/?scene=${scene}&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
 const measure=async()=>page.locator('[data-side-workspace]:visible').evaluate(root=>{
  const host=root.closest('[data-desktop-picker]'),rect=selector=>host.querySelector(selector).getBoundingClientRect();
  const nav=rect('[data-workspace-navigation]'),row=rect('[data-tree-entry]'),branch=rect('[data-workspace-branch-picker]'),scope=rect('[data-content-toolbar-source]'),dest=rect('[data-workspace-destinations]'),close=rect('[data-content-close]');
  return {gap:row.top-nav.bottom,left:branch.left-scope.left,right:dest.right-close.right,padding:parseFloat(getComputedStyle(root.querySelector('[data-files-list]')).paddingTop)};
 });
 try{
  await go('gui');await page.locator('[data-chat-input]:visible').waitFor();
  const row=await page.evaluate(async()=>(await(await fetch('/api/sessions',{method:'POST',body:JSON.stringify({by:''})})).json()).find(row=>row.id==='gui/ai-elements-review'));
  await page.evaluate(row=>window.dispatchEvent(new CustomEvent('khor:open-path',{detail:{session:row.id,machine:row.home,path:row.place,dir:true,line:null}})),row);
  const side=page.locator('[data-side-workspace]:visible');await side.locator('[data-tree-entry]').first().waitFor();await page.waitForTimeout(250);
  evidence.session=await measure();assert(evidence.session.gap>=-1&&evidence.session.gap<=1,'The tree begins directly under its branch row');
  assert(Math.abs(evidence.session.left)<=1&&Math.abs(evidence.session.right)<=1,'Both navigation edges align with the location toolbar');
  assert.equal(evidence.session.padding,0,'An in-flow tree cannot inherit the outer toolbar depth');
  await side.locator('[data-workspace-view="history"]').click();await side.locator('[data-workspace-log-commit]').first().waitFor();
  await side.locator('[data-workspace-view="files"]').click();await side.locator('[data-tree-entry]').first().waitFor();assert.deepEqual(await measure(),evidence.session);
  await page.setViewportSize({width:1400,height:420});await page.waitForTimeout(250);
  const list=side.locator('[data-files-list]');await list.evaluate(node=>{node.scrollTop=node.scrollHeight;});
  assert(await list.evaluate(node=>node.scrollTop>0),'The actual tree viewport still scrolls in a short window');
  await list.evaluate(node=>{node.scrollTop=0;});await side.locator('[data-tree-entry]').first().waitFor();
  assert.equal((await measure()).gap,0,'Returning to the start preserves the header boundary');
  await page.setViewportSize({width:1400,height:900});await page.waitForTimeout(200);await page.screenshot({path:path.join(report,'workspace-chrome-session.png')});
  await go('workspaces');await page.locator('[data-ws-row]:visible').first().click();
  const tree=page.locator('[data-ws-tree]');await tree.locator('[data-tree-entry]').first().waitFor();
  evidence.main=await tree.evaluate(root=>{
   const head=root.querySelector('[data-ws-sidebar-heading]'),list=root.querySelector('[data-files-list]'),row=root.querySelector('[data-tree-entry]');
   return {head:getComputedStyle(head).backgroundColor,list:getComputedStyle(list).backgroundColor,gap:row.getBoundingClientRect().top-head.getBoundingClientRect().bottom,padding:parseFloat(getComputedStyle(list).paddingTop),depth:head.offsetHeight};
  });
  assert.equal(evidence.main.head,'rgba(0, 0, 0, 0)');assert.equal(evidence.main.list,evidence.main.head,'Title and tree reveal the same continuous sidebar material');
  assert(Math.abs(evidence.main.gap)<=1&&Math.abs(evidence.main.padding-evidence.main.depth)<=1,'The main tree receives exactly its own measured branch depth');
  await page.screenshot({path:path.join(report,'workspace-chrome-main.png')});
 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,'workspace-chrome-failure.png')}).catch(()=>{});}
 finally{await context.close();}
 return {name:`workspace-chrome-${engine}`,evidence,errors,passed:errors.length===0};
}
