// Shared dialog regression: overflow and menu pan ownership.
// --serve exposes the same disposable fixture for a CUA / native device walk.
import assert from 'node:assert/strict';
import {createServer} from 'vite';
import {fileURLToPath} from 'node:url';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {mkdir} from 'node:fs/promises';
const root=fileURLToPath(new URL('..',import.meta.url));
const port=Number(process.env.DIALOGS_PORT||23604);
let presets=Array.from({length:15},(_,i)=>({id:'preset-'+i,name:'工作流 '+(i+1),command:'codex --profile project-'+(i+1)}));
const catalog=Array.from({length:40},(_,i)=>({id:'agent-'+i,name:['OpenCode','Poolside','Mistral Vibe'][i%3]+' '+(i+1),about:'The open source coding agent',argv:i%3===0?null:'agent-'+i}));
const html=`<!doctype html><html data-theme="dark"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><body><div id="root"></div><script type="module">import RefreshRuntime from '/@react-refresh';RefreshRuntime.injectIntoGlobalHook(window);window.$RefreshReg$=()=>{};window.$RefreshSig$=()=>type=>type;window.__vite_plugin_react_preamble_installed__=true;</script><script type="module" src="/scripts/fixtures/dialog-bounds.tsx"></script></body></html>`;
const wrapper=`<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#111;color:#ddd;font:14px system-ui}header{height:42px;display:flex;gap:12px;align-items:center;padding:0 20px}button{padding:4px 12px}iframe{display:block;border:1px solid #555;width:1080px;height:680px;margin:auto}</style><header>正式弹窗组件验收 <button onclick="size(1080,680)">桌面</button><button onclick="size(900,440)">低窗口</button><button onclick="size(390,760)">手机</button><button onclick="size(390,400)">手机短视口</button><button onclick="let d=document.querySelector('iframe').contentDocument.documentElement;d.dataset.theme=d.dataset.theme==='dark'?'light':'dark'">浅深主题</button></header><iframe src="/dialog-frame?bridge=${port}"></iframe><script>function size(w,h){let f=document.querySelector('iframe');f.style.width=w+'px';f.style.height=h+'px'}</script>`;
const server=await createServer({root,configFile:path.join(root,'vite.config.ts'),cacheDir:path.join(tmpdir(),'khor-dialogs-vite'),server:{port,host:'127.0.0.1',strictPort:true},optimizeDeps:{entries:['scripts/fixtures/dialog-bounds.tsx']},plugins:[{name:'disposable-dialog-fixture',configureServer(s){s.middlewares.use(async(req,res,next)=>{
  if(req.url.startsWith('/dialog-frame')){res.setHeader('Content-Type','text/html');return res.end(html);}
  if(req.url==='/dialog-proof'){res.setHeader('Content-Type','text/html');return res.end(wrapper);}
  if(req.method!=='POST')return next();
  let body='';for await(const chunk of req)body+=chunk;
  const args=body?JSON.parse(body):{},cmd=req.url.slice(1);
  let result;
  if(cmd==='devices')result=[{id:'fixture',name:'fixture',shown:'验收环境',label:null,me:true,paused:false,hosts:true,sponsor:null,face:null,pinned:false,vitals:null,hop:null,heard_ms:null,rtt_ms:null,down_ms:null,last_rtt_ms:null,since_ms:null,last_hop:null,relay:null,via:null,ssh_jump:null,roads:[],watch:[],watched:null,seat:{left:50,top:50},receive_dir:null,receive_at:'/preview/files',receive_for:null,receive_why:null}];
  else if(cmd==='agents')result=[{name:'claude-acp'},{name:'codex-acp'}];
  else if(cmd==='agent_seen')result={said:'unasked',rows:[]};
  else if(cmd==='launch_presets')result=presets;
  else if(cmd==='launch_preset_save'){presets=presets.filter(p=>p.id!==args.preset.id).concat(args.preset);result=presets;}
  else if(cmd==='launch_preset_delete'){presets=presets.filter(p=>p.id!==args.id);result=presets;}
  else if(cmd==='agents_known')result=catalog;
  else if(cmd==='agents_known_taken')result=['2026-08-30',40,40];
  else if(cmd==='ls')result={path:'/home/fixture/',entries:Array.from({length:40},(_,i)=>({name:'project-'+(i+1),dir:true})),truncated:false};
  else {res.statusCode=500;return res.end(JSON.stringify('Unexpected fixture command: '+cmd));}
  res.setHeader('Content-Type','application/json');res.end(JSON.stringify(result));
});}}]});
await server.listen();
if(process.argv.includes('--serve')){
  console.log(`Dialog fixture: http://127.0.0.1:${port}/dialog-proof`);
  for(const signal of ['SIGINT','SIGTERM'])process.on(signal,async()=>{await server.close();process.exit(0)});
}else{
  let browser;
  try{
    const {chromium}=await import('playwright-core');
    browser=await chromium.launch({channel:'chrome',headless:true});
    const page=await browser.newPage({viewport:{width:1100,height:820}});
    await page.goto(`http://127.0.0.1:${port}/dialog-proof`);
    const frame=page.frameLocator('iframe');
    const settled=()=>page.waitForFunction(()=>{const el=document.querySelector('iframe').contentDocument.querySelector('[role="dialog"]');return el&&el.getAnimations().every(a=>a.playState!=='running');});
    const bounded=async()=>{
      await settled();
      const b=await frame.getByRole('dialog').evaluate(el=>{
        const box=el.getBoundingClientRect(),footer=el.querySelector('[data-slot="dialog-footer"]')?.getBoundingClientRect();
        return {top:box.top,bottom:box.bottom,right:box.right,height:innerHeight,width:innerWidth,footer:footer?.bottom};
      });
      assert(b.top>=-1&&b.bottom<=b.height+1&&b.right<=b.width+1,'dialog escaped viewport: '+JSON.stringify(b));
      if(b.footer!==undefined)assert(b.footer<=b.bottom+1,'actions escaped dialog');
    };
    for(const size of ['桌面','低窗口','手机','手机短视口']){
      console.log('dialog bounds',size);
      await page.getByRole('button',{name:size,exact:true}).click();
      await frame.getByRole('combobox',{name:'启动方式',exact:true}).click();
      await frame.getByRole('option',{name:'管理启动方式',exact:true}).click();
      await bounded();
      await frame.getByRole('button',{name:'接入智能体',exact:true}).click();
      await frame.getByRole('textbox',{name:'搜索智能体'}).fill('');
      await frame.getByText('OpenCode 40',{exact:true}).click();
      await bounded();
      await frame.getByRole('textbox',{name:'搜索智能体'}).fill('Poolside 38');
      assert.equal(await frame.locator('[data-launch-catalog-rows] > div').count(),1);
      await frame.getByRole('button',{name:'返回',exact:true}).click();
      await frame.getByRole('button',{name:'关闭',exact:true}).click();
    }
    // Deliver the user's focus/selection before the deferred open default.
    // Selection tasks must not pull an already active field back to the body.
    await frame.getByRole('combobox',{name:'启动方式',exact:true}).click();
    await frame.getByRole('option',{name:'管理启动方式',exact:true}).click();
    await bounded();
    await frame.locator('html').evaluate(()=>{
      window.__catalogFocusProbe=false;
      const focusBeforeDefault=event=>{
        if(!event.target.matches?.('[data-launch-catalog]'))return;
        const input=event.target.querySelector('input');input.focus();input.select();
        window.__catalogFocusProbe=true;
        document.removeEventListener('dialog-open-auto-focus',focusBeforeDefault,true);
      };
      document.addEventListener('dialog-open-auto-focus',focusBeforeDefault,true);
    });
    await frame.getByRole('button',{name:'接入智能体',exact:true}).click();
    await page.waitForFunction(()=>document.querySelector('iframe').contentWindow.__catalogFocusProbe);
    const focused=await frame.getByRole('textbox',{name:'搜索智能体'}).evaluate(input=>({
      focused:document.activeElement===input,start:input.selectionStart,end:input.selectionEnd,length:input.value.length,
    }));
    assert(focused.focused&&focused.start===0&&focused.end===focused.length,
      'Deferred task autofocus replaced the reader selection: '+JSON.stringify(focused));
    await frame.getByRole('button',{name:'返回',exact:true}).click();
    await frame.getByRole('button',{name:'关闭',exact:true}).click();
    await frame.getByRole('combobox',{name:'启动方式',exact:true}).click();
    await frame.getByRole('option',{name:'管理启动方式',exact:true}).click();
    await frame.getByRole('button',{name:'新建启动方式',exact:true}).click();
    await settled();
    assert.equal(await frame.locator('#launch-preset-name').evaluate(el=>el===document.activeElement),true,'outgoing task stole edit focus');
    await frame.getByRole('button',{name:'返回',exact:true}).click();
    await frame.getByRole('dialog').filter({has:frame.locator('[data-launch-manage]')}).getByRole('button',{name:'关闭',exact:true}).click();
    await page.getByRole('button',{name:'手机短视口',exact:true}).click();
    await frame.getByRole('button',{name:'目录选择',exact:true}).click();
    const directory=frame.getByRole('dialog').getByRole('combobox',{name:'目录',exact:true});
    await directory.fill('~/project-4');
    await frame.locator('[data-path-suggestions] [role=option]').waitFor();
    await directory.fill('~/');
    await frame.locator('[data-path-suggestions] [role=option]').last().waitFor();
    const menu=await frame.getByRole('dialog').evaluate(el=>{
      const menu=el.querySelector('[data-path-suggestions] [role=listbox]').getBoundingClientRect();
      return {top:menu.top,bottom:menu.bottom,limit:innerHeight,height:menu.height};
    });
    assert(menu.top>=0&&menu.bottom<=menu.limit+1&&menu.height>100,'menu clipped or failed to regrow');
    await directory.press('Escape');
    await frame.locator('[data-path-suggestions]').waitFor({state:'hidden'});
    await frame.getByRole('dialog').getByRole('button',{name:'取消',exact:true}).click();
    await page.getByRole('button',{name:'手机',exact:true}).click();
    await frame.getByRole('button',{name:'手势检查',exact:true}).click();
    await frame.getByRole('button',{name:'上滑候选菜单',exact:true}).click();
    assert.deepEqual(JSON.parse(await frame.locator('[data-pan-result]').textContent()),{prevented:false,dragged:false,closed:false});
    await frame.getByRole('button',{name:'上滑主内容',exact:true}).click();
    assert.equal(JSON.parse(await frame.locator('[data-pan-result]').textContent()).dragged,true);
    await frame.getByRole('button',{name:'路径表单',exact:true}).click();
    await frame.locator('[data-pan-form]').getByRole('combobox').fill('~/');
    await frame.locator('[data-path-suggestions]').waitFor();
    await frame.getByRole('button',{name:'下滑推荐菜单',exact:true}).click();
    const held=JSON.parse(await frame.locator('[data-form-pan-result]').textContent());
    assert.equal(held.prevented,false);assert.equal(held.dragged,false);
    await frame.locator('[data-pan-form]').getByRole('combobox').press('Escape');
    await frame.locator('[data-path-suggestions]').waitFor({state:'hidden'});
    await frame.getByRole('dialog').getByRole('button',{name:'取消',exact:true}).click();
    await frame.locator('[data-pan-form]').waitFor({state:'hidden'});
    await frame.getByRole('button',{name:'任务手势',exact:true}).click();
    await frame.getByRole('button',{name:'上滑菜单',exact:true}).click();
    assert.equal(JSON.parse(await frame.locator('[data-task-pan-result]').textContent()).dragged,false);
    const handle=frame.locator('dialog.lg-sheet[open] button.lg-sheet-handle');
    const drag=async(delta)=>{await handle.click({trial:true});const b=await handle.boundingBox();await page.mouse.move(b.x+b.width/2,b.y+b.height/2);await page.mouse.down();await page.mouse.move(b.x+b.width/2,b.y+b.height/2+delta,{steps:18});await page.waitForTimeout(160);await page.mouse.up();};
    await drag(-240);
    await page.waitForFunction(()=>document.querySelector('iframe').contentDocument.querySelector('[data-task-pan]')?.getAttribute('data-detent')==='full');
    await drag(220);
    await page.waitForFunction(()=>document.querySelector('iframe').contentDocument.querySelector('[data-task-pan]')?.getAttribute('data-detent')==='half');
    await frame.getByRole('dialog').getByRole('button',{name:'取消',exact:true}).click();
    // Same production frame: position, one scroller, responsive identity,
    // dirty implicit exits, explicit cancellation, in-flight failure.
    const report=process.env.FILE_HANDOFF_OUT;
    if(report)await mkdir(report,{recursive:true});
    for(const size of ['桌面','低窗口','手机','手机短视口']) {
      await page.getByRole('button',{name:size,exact:true}).click();
      await frame.getByRole('button',{name:'草稿任务',exact:true}).click();
      const task=frame.getByRole('dialog').filter({has:frame.locator('[data-task-proof]')}),input=task.locator('#task-proof-name');
      await input.fill('保留这段草稿');
      await bounded();
      const boxes=await task.evaluate(root=>{
        const rect=selector=>{const b=root.querySelector(selector).getBoundingClientRect();return {top:b.top,bottom:b.bottom,left:b.left,right:b.right};};
        return {body:rect('[data-slot="dialog-body"]'),title:rect('.lg-sheet-title'),leading:rect('[data-task-action="leading"]'),primary:rect('[data-task-action="primary"]'),narrow:document.documentElement.hasAttribute('data-narrow'),legacy:root.querySelectorAll('[data-slot="dialog-footer"]').length};
      });
      assert.equal(boxes.legacy,0,'Task actions do not remain in a page footer');
      assert.ok(boxes.leading.bottom<=boxes.body.top+1&&boxes.primary.bottom<=boxes.body.top+1,'SDK task actions stay above the scrolling draft: '+JSON.stringify(boxes));
      if(boxes.narrow){
        assert.ok(boxes.title.right<=boxes.leading.left+1&&boxes.leading.right<=boxes.primary.left+1,'Long title and action group do not overlap');
        await task.locator('[data-task-action="primary"] button:not([aria-hidden=true])').click({trial:true});
        const submit=await task.locator('[data-task-action="primary"] button:not([aria-hidden=true])').evaluate(button=>{const b=button.getBoundingClientRect(),face=getComputedStyle(button,'::before'),root=getComputedStyle(document.documentElement);return {coarse:matchMedia('(pointer:coarse)').matches,height:b.height,width:b.width,face:parseFloat(face.height),touch:parseFloat(root.getPropertyValue('--touch')),compact:parseFloat(root.getPropertyValue('--ctl-lg'))};});
        if(submit.coarse)assert.ok(submit.height>=submit.touch&&submit.width>=submit.touch,'Task submit keeps its full touch target: '+JSON.stringify(submit));
        else assert.ok(submit.height>0&&submit.width>0,'Narrow mouse controls retain a visible target');
      }
      if(report)await task.screenshot({path:path.join(report,`task-frame-${size}.png`),animations:'disabled'});
      await input.press('Escape');
      await frame.locator('[data-task-discard]').waitFor();
      await frame.locator('[data-task-discard] [data-slot="dialog-footer"] button:not([aria-hidden=true])').first().click();
      await frame.locator('[data-task-discard]').waitFor({state:'detached'});
      assert.equal(await input.inputValue(),'保留这段草稿');
      await task.locator('[data-task-proof-save]:not([aria-hidden=true])').click();
      await page.keyboard.press('Escape');
      assert.equal(await frame.locator('[data-task-discard]').count(),0,'A non-cancellable write does not offer to discard');
      assert.equal(await task.locator('[data-task-proof-cancel]:not([aria-hidden=true])').isDisabled(),true);
      assert.equal(await input.evaluate(el=>!!el.closest('[inert]')),true,'A write freezes its draft until it succeeds or fails');
      await task.evaluate(()=>window.failTask());
      await task.locator('[data-task-proof-error]').waitFor();
      assert.equal(await input.inputValue(),'保留这段草稿','Failed submit keeps edits');
      await input.evaluate(el=>el.dataset.identity='original');
      await page.getByRole('button',{name:size.startsWith('手机')?'桌面':'手机',exact:true}).click();
      assert.equal(await input.count(),1,'Responsive SDK presentation has one current draft field');
      assert.equal(await input.inputValue(),'保留这段草稿');
      await input.click({trial:true});
      await input.press('Escape');
      await frame.locator('[data-task-discard]').waitFor();
      await frame.locator('[data-task-discard] [data-slot="dialog-footer"] button:not([aria-hidden=true])').last().click();
      await task.waitFor({state:'detached'});
      await frame.getByRole('button',{name:'草稿任务',exact:true}).click();
      await frame.locator('#task-proof-name').fill('显式取消');
      await frame.locator('[data-task-proof-cancel]:not([aria-hidden=true])').click();
      await frame.locator('[data-task-proof]').waitFor({state:'detached'});
      assert.equal(await frame.locator('[data-task-discard]').count(),0);
    }
    await frame.getByRole('button',{name:'草稿任务',exact:true}).click();
    await frame.locator('[data-task-proof-break]').click();
    await frame.locator('[data-task-proof] [data-fault="task"]').waitFor();
    await frame.getByRole('dialog').filter({has:frame.locator('[data-task-proof]')}).getByRole('button',{name:'关闭',exact:true}).click();
    await frame.locator('[data-task-proof]').waitFor({state:'detached'});
    console.log('PASS: task action positions, draft exits, responsive identity, async failure, viewport bounds, compact import and pan isolation');
  }finally{await browser?.close();await server.close();}
}
