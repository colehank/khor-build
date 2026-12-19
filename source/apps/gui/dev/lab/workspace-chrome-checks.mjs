import assert from 'node:assert/strict';
import path from 'node:path';

/** The session browser and workspace landing retain one ground and owned scroll depths. */
export async function checkWorkspaceChrome(browser,{port,report,engine}){
 const context=await browser.newContext({viewport:{width:1400,height:900}}),page=await context.newPage(),errors=[],evidence={};
 page.setDefaultTimeout(12000);page.on('pageerror',error=>errors.push(String(error.stack??error)));
 const environment={platform:'desktop',theme:'dark',material:'frost',opacity:60,background:'dark',keyboard:0,safeTop:0,safeBottom:0};
 const go=scene=>page.goto(`http://127.0.0.1:${port}/app/?scene=${scene}&data=fixture&environment=${encodeURIComponent(JSON.stringify(environment))}`);
 const surface=locator=>locator.evaluate(row=>{
  const layer=getComputedStyle(row,row.hasAttribute('data-list-row-inset')?'::before':null);
  return {fill:layer.backgroundColor,radius:layer.borderRadius,line:getComputedStyle(row).getPropertyValue('--list-row-line').trim()};
 });
 const frame=host=>{
  const rim=getComputedStyle(host,'::after'),body=host.querySelector(':scope > [data-side-list-seat]'),header=host.querySelector('[data-app-sidebar-header]');
  return {content:rim.content,z:Number(rim.zIndex),headerZ:Number(getComputedStyle(header).zIndex),pointer:rim.pointerEvents,radius:getComputedStyle(body).borderRadius,hostRadius:getComputedStyle(host).borderRadius,overflow:getComputedStyle(body).overflow};
 };
 const measure=async()=>page.locator('[data-side-workspace]:visible').evaluate(root=>{
  const host=root.closest('[data-desktop-picker]'),rect=selector=>host.querySelector(selector).getBoundingClientRect();
  const nav=rect('[data-workspace-navigation]'),row=rect('[data-tree-entry]'),branch=rect('[data-workspace-branch-picker]'),scope=rect('[data-content-toolbar-source]'),dest=rect('[data-workspace-destinations]'),actions=rect('[data-content-toolbar-actions]');
  return {gap:row.top-nav.bottom,left:branch.left-scope.left,right:dest.right-actions.right,padding:parseFloat(getComputedStyle(root.querySelector('[data-files-list]')).paddingTop)};
 });
 try{
  await go('gui');await page.locator('[data-chat-input]:visible').waitFor();
  await page.mouse.move(1390,890);
  const reference=page.locator('[data-side-row][data-selected="true"]:visible');
  evidence.selected=await surface(reference);
  const hoverReference=page.locator('[data-side-row]:not([data-selected="true"]):visible').first();
  await hoverReference.hover();evidence.hover=await surface(hoverReference);await page.mouse.move(1390,890);
  const row=await page.evaluate(async()=>(await(await fetch('/api/sessions',{method:'POST',body:JSON.stringify({by:''})})).json()).find(row=>row.id==='gui/ai-elements-review'));
  await page.evaluate(row=>window.dispatchEvent(new CustomEvent('khor:open-path',{detail:{session:row.id,machine:row.home,path:row.place,dir:true,line:null}})),row);
  const side=page.locator('[data-side-workspace]:visible');await side.locator('[data-tree-entry]').first().waitFor();await page.waitForTimeout(250);
  assert.equal(await page.locator('[data-content-toolbar]:visible [data-content-close]').count(),0,'Content closing belongs to the tab strip, not the location toolbar');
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
   const shell=root.closest('[data-app-sidebar]'),head=shell.querySelector('[data-ws-sidebar-heading]'),header=shell.querySelector('[data-app-sidebar-header]'),list=root.querySelector('[data-files-list]'),row=root.querySelector('[data-tree-entry]');
   return {head:getComputedStyle(head).backgroundColor,list:getComputedStyle(list).backgroundColor,gap:row.getBoundingClientRect().top-head.getBoundingClientRect().bottom,padding:parseFloat(getComputedStyle(list).paddingTop),depth:head.getBoundingClientRect().bottom-header.getBoundingClientRect().top,reach:list.getBoundingClientRect().top-header.getBoundingClientRect().top};
  });
  assert.equal(evidence.main.head,'rgba(0, 0, 0, 0)');assert.equal(evidence.main.list,evidence.main.head,'Title and tree reveal the same continuous sidebar material');
  assert(Math.abs(evidence.main.gap)<=1&&Math.abs(evidence.main.padding-evidence.main.depth)<=1&&Math.abs(evidence.main.reach)<=1,'One ScrollArea reaches behind the complete sidebar header without moving the first row');
  evidence.materials=await page.locator('[data-app-sidebar] :is([data-workspace-branch-picker], [data-workspace-destinations]>.lg-tab-bar-glass)').evaluateAll(nodes=>nodes.filter(node=>!node.closest('[inert]')).map(node=>{const s=getComputedStyle(node);return{glass:s.getPropertyValue('--lg-glass').trim(),balanced:s.getPropertyValue('--glass-control-medium-fill').trim(),blur:s.backdropFilter,depth:s.getPropertyValue('--glass-control-medium-blur').trim()};}));
  assert.equal(evidence.materials.length,2);
  evidence.materialHost=await page.locator('[data-app-sidebar]:visible').evaluate(host=>({blur:getComputedStyle(host).backdropFilter,backing:!!host.querySelector(':scope > [data-app-sidebar-material]')}));
  assert(evidence.materialHost.blur==='none'&&evidence.materialHost.backing,'Sidebar material is a backing layer, not a backdrop root enclosing the controls');
  evidence.frame=await page.locator('[data-app-sidebar]:visible').evaluate(frame);
  assert(evidence.frame.content!=='none'&&evidence.frame.z>evidence.frame.headerZ&&evidence.frame.pointer==='none','A stable foreground rim stays above scrolling content and header');
  assert(evidence.frame.radius===evidence.frame.hostRadius&&evidence.frame.overflow==='hidden','Sidebar content clips to the same rounded frame');
  assert(evidence.materials.every(material=>material.glass===material.balanced&&material.blur.includes(`blur(${material.depth})`)),'Standalone workspace capsules retain balanced glass inside Sidebar');

  const selected=tree.locator('[data-tree-entry][data-file="plan.md"]'),above=tree.locator('[data-tree-entry][data-file="package.json"]');
  assert(await tree.locator('[data-tree-entry]').evaluateAll(rows=>rows.every(row=>getComputedStyle(row).backgroundImage==='none'&&parseFloat(getComputedStyle(row).borderBottomWidth)===0)),'Hierarchical rows have no horizontal separators, including unselected files');
  const weight=()=>selected.locator('button').evaluate(button=>getComputedStyle(button).fontWeight);
  const ordinaryWeight=await weight();await selected.locator('[data-file-path]').click();
  assert.deepEqual(await surface(selected),evidence.selected,'File selection uses the session list surface and hides its separator');
  assert.equal(await weight(),ordinaryWeight,'Selecting a file does not change its type weight');
  assert.equal((await surface(above)).line,'transparent','The measured row above a selection loses its touching separator');
  await above.hover();assert.equal((await surface(above)).fill,evidence.hover.fill);assert.equal((await surface(above)).radius,evidence.hover.radius);
  const directory=tree.locator('[data-tree-entry][data-tree-directory]').first();await directory.hover();
  assert.equal((await surface(directory)).fill,evidence.hover.fill);assert.equal((await surface(directory)).radius,evidence.hover.radius);
  await page.mouse.move(1390,890);
  await page.screenshot({path:path.join(report,'workspace-chrome-main.png')});
  await page.setViewportSize({width:1400,height:420});
  const sidebar=page.locator('[data-app-sidebar]:visible');evidence.readers=[];
  for(const view of ['history','sessions','files']){
   await sidebar.locator(`[data-workspace-view="${view}"]`).click();
   const reading=tree.locator(view==='sessions'?'[data-ws-sessions-list]':'[data-files-list]');await reading.waitFor();
   await reading.evaluate(async element=>{await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));element.scrollTop=Math.min(80,element.scrollHeight-element.clientHeight);});
   const state=await reading.evaluate(element=>{
    const root=element.closest('[data-app-sidebar]'),head=root.querySelector('[data-app-sidebar-header]'),area=element.parentElement;
    return {padding:parseFloat(getComputedStyle(element).paddingTop),depth:head.offsetHeight,reach:element.getBoundingClientRect().top-head.getBoundingClientRect().top,scroll:element.scrollTop,legacy:element.hasAttribute('data-sticky-surface'),sdk:head.hasAttribute('data-band-sdk'),height:element.clientHeight};
   });
   assert.equal(state.padding,state.depth,view+' shares the complete measured header');assert(Math.abs(state.reach)<=1&&!state.legacy&&state.sdk,view+' has one SDK scroll edge');
   assert.deepEqual(await sidebar.evaluate(frame),evidence.frame,view+' retains the foreground perimeter and rounded reading clip after scrolling');
   evidence.readers.push({view,...state});
   if(view==='history')await page.screenshot({path:path.join(report,'workspace-chrome-history-scrolled.png')});
  }

 }catch(error){errors.push(String(error.stack??error));await page.screenshot({path:path.join(report,'workspace-chrome-failure.png')}).catch(()=>{});}
 finally{await context.close();}
 return {name:`workspace-chrome-${engine}`,evidence,errors,passed:errors.length===0};
}
