import assert from 'node:assert/strict';

// Fixed UI facts and controlled external IO. No Node execution qualification,
// idempotency/reservation algorithm, canonical parser or replacement IDB owner.
export const recoveryActionCases = ['offer-and-same-sid-rebind', 'idb-retries-and-shared-pages', 'directory-required-shell', 'terminal-owner-transfer', 'automatic-entry-and-later-exit', 'initial-terminal-connect-recovers', 'initial-terminal-connect-cancelled', 'initial-terminal-refused', 'foreground-metadata-failure', 'retained-remote-ended-shell', 'released-ended-shell', 'remote-ended-metadata-failure'];
export const usesRecoveryClock = scenario => scenario !== 'directory-required-shell';

export async function advanceRecoveryClock(page, milliseconds) {
  const scenario = new URL(page.url()).searchParams.get('recovery_case');
  if (usesRecoveryClock(scenario)) await page.clock.runFor(milliseconds);
}

export const recoveryProbe = `
import React,{useState} from 'react';
import {createRoot} from 'react-dom/client';
import {DetailPane} from '/src/views/DetailPane';
import {TooltipProvider} from '/src/components/ui/tooltip';
import {tabAct} from '/src/lib/tab-acts';
import {gui} from '/src/gen/catalog';
import {TabStrip} from '/src/browse/TabStrip';
import {noticesOf,useNotices} from '/src/lib/pill-notices';
import '/src/styles/tokens.css'; import '/src/styles/app.css';import '/src/styles/glisse-theme.css';
document.documentElement.dataset.theme='light';
function Probe(){
 const [shown,setShown]=useState(true),[id,setId]=useState(new URL(location.href).searchParams.get('id')||'alpha');
 const [rows,setRows]=useState(window.__recoveryWire.rows);
 useNotices();
 window.__recoveryWords=gui;
 const patch=(change,target=id)=>setRows(old=>({...old,[target]:{...old[target],...change}}));
 window.__chatReact={close:()=>setShown(false),open:()=>setShown(true),switch:()=>setId('beta'),reload:()=>tabAct(id)?.run()};
 window.__recoveryProbe={patch,select:setId,current:()=>id,row:()=>rows[id]};
 return <TooltipProvider><div style={{height:'100vh',display:'flex',flexDirection:'column',minHeight:0}}>
 <header><TabStrip faces={Object.values(rows).map(row=>({id:row.id,label:row.title,face:null,path:row.place||'/fixture',interaction:{notices:noticesOf(row.id)}}))} active={id} onFocus={setId} onClose={()=>{}}/><span data-lab-session-settings-slot/></header>
 {shown&&<DetailPane row={rows[id]} narrow={false} onBack={()=>{}} active onSession={setId} sessions={Object.values(rows)} openIds={Object.keys(rows)}/>}</div></TooltipProvider>;
}
createRoot(document.getElementById('root')).render(<Probe/>);
`;

export function installRecoveryActionsTransport() {
  const scenario = new URL(location.href).searchParams.get("recovery_case");
  const base = window.__TAURI_INTERNALS__.invoke, chat = window.__chatWire;
  const A = 'a'.repeat(64), B = 'b'.repeat(64);
  const row = (id, patch = {}) => ({id, kind:'gui', title:`Recovery ${id}`, word:'idle',
    observation_owner:null, content_locator:`fixed-content-${id}`, can_control:true,
    at_ms:1, unread:0, source:null, pinned:false, imported:false, stale:false, quiet:false,
    category:'claude', group:'', face:null, hosted:true, attachable:false, last:null,
    doing:null, via:null, via_face:null, home:'fixture-A', place:'/fixture/old', mux:false,
    ended:null, dead:false, execution_home:A, ...patch});
  const offer = (id, home = A, patch = {}) => ({id, home, current_run:`fixture-run-${id}`,
    next_attempt_epoch:'1', execution:'live', action:'join',
    native:{agent:'claude',native_id:`fixed-native-${id}`,support:'resume'}, previous:null, reason:null,...patch});
  const offers = new Map();
  for (const id of ['alpha','beta','fresh-shell']) for (const home of [A,B]) offers.set(JSON.stringify([home,id]), offer(id,home));
  const wire = window.__recoveryWire = {
    rows:{alpha:row('alpha'),beta:row('beta'), 'fresh-shell':row('fresh-shell',{kind:'shell',category:'shell',attachable:true})},
    calls:[], offers:[], actions:[], terminals:[], waits:[], drops:[], peers:[], holdOffer:new URL(location.href).searchParams.get('recovery_case')==='offer-and-same-sid-rebind',
    holdAction:new URL(location.href).searchParams.has('hold_action'), replies:[], holdDrop:false, termHome:A, holdOfferTargets:[],
    offer(home,id,change) { offers.set(JSON.stringify([home,id]),offer(id,home,change)); },
    releaseOffer(index, reply) { const held=wire.offers[index];if(!held||held.done)throw new Error('offer not held');held.done=true;held.resolve(reply); },
    releaseAction(index, reply, error=false) { const held=wire.actions[index];if(!held||held.done)throw new Error('action not held');held.done=true;error?held.reject(new Error(reply)):held.resolve(reply); },
    releaseDrop(index) { const held=wire.drops[index];if(!held||held.done)throw new Error('drop not held');held.done=true;held.resolve({landed:['/fixture/landed'],miss:null}); },
  };
  if(new URL(location.href).searchParams.get('recovery_case')==='automatic-entry-and-later-exit') {
    wire.rows.alpha={...wire.rows.alpha,word:'failed',dead:true,ended:{exit:1}};
    wire.offer(A,'alpha',{execution:'ended',action:'native'});
    wire.holdAction=true;
  }
  window.__TAURI_INTERNALS__.invoke = async (cmd,args={}) => {
    wire.calls.push({cmd,args:structuredClone(args)});
    if(cmd==='session_recovery') {
      if(wire.failOffer)throw new Error('Diagnostic query unavailable fixture');
      const answer=offers.get(JSON.stringify([args.home_id,args.id]));if(!answer)throw new Error('unknown fixed offer target');
      if(wire.holdOffer||wire.holdOfferTargets.includes(JSON.stringify([args.home_id,args.id])))return new Promise(resolve=>wire.offers.push({args,answer,resolve,done:false}));
      return structuredClone(answer);
    }
    if(cmd==='recover_session'||cmd==='new_shell_run') {
      if(wire.holdAction)return new Promise((resolve,reject)=>wire.actions.push({cmd,args:structuredClone(args),resolve,reject,done:false}));
      const answer=wire.replies.shift();if(!answer)throw new Error('unconfigured recovery action reply');
      if(answer.error)throw new Error(answer.error);return structuredClone(answer);
    }
    if(cmd==='session_content') return {kind:'available',binding:'canonical-1',following:false,capture:null};
    if(cmd==='devices') {
      const device=(id,name,shown,me)=>({id,name,shown,me,label:null,paused:false,face:null,pinned:false,vitals:null,
        hop:null,heard_ms:null,rtt_ms:null,down_ms:null,last_rtt_ms:null,since_ms:null,last_hop:null,
        relay:null,via:null,sponsor:null,ssh_jump:null,watch:[],watched:null,receive_dir:null,receive_at:null,
        receive_for:null,receive_why:null,seat:{left:0,top:0},hosts:true,roads:[]});
      return [device(A,'fixture-A','Fixture A',true),device(B,'fixture-B','Fixture B',false)];
    }
    if(cmd==='ls')return {path:'/fixture/',entries:[],truncated:false};
    // The selected attachment card reads metadata before explicit Send. Keep
    // that external read scoped to this scenario's controlled dropped file.
    if(cmd==='stat_text'&&scenario==='terminal-owner-transfer'&&args.machine===''&&args.path==='/fixture/controlled-file')return {total:8,at_ms:1,digest:'controlled-file'};
    if(cmd==='term_ended'){if(wire.failEnded)throw new Error('Remote terminal history offline fixture');return {ended:{exit:0},recent:[],screen:null,startup_error:null};}
    if(cmd==='term_drop_forget')return null;
    if(cmd.startsWith('term_')) {
      const admission=window.__attachmentLeases(cmd,args);if(admission.handled)return admission.value;
      if(cmd==='term_open'){if(scenario==='initial-terminal-refused')throw new Error('Authentication refused fixture');if(scenario?.startsWith('initial-terminal-connect-') && wire.calls.filter(call=>call.cmd==='term_open').length===1)return {kind:'host-lost',machine:'Fixture A',raw:'Connection refused fixture'};wire.terminals.push({id:args.id,lease:args.lease,home:wire.termHome,number:wire.terminals.length+1});return null;}
      const current=wire.terminals.find(value=>value.lease===args.lease);
      if(cmd==='term_attach')return {bytes:btoa(`TERMINAL ${current.home} ${args.id} OPEN ${current.number}\r\n`),seq:current.number};
      if(cmd==='term_wait'||cmd==='term_stream')return new Promise(resolve=>wire.waits.push({lease:args.lease,seq:current.number,resolve,done:false}));
      if(cmd==='term_drop_items'||cmd==='term_drop') {
        if(wire.holdDrop)return new Promise(resolve=>wire.drops.push({lease:args.lease,resolve,done:false}));
        return {landed:['/fixture/landed'],miss:null};
      }
      if(cmd==='term_drop_progress')return 0.25;
      if(['term_key','term_resize','term_ready','term_drop_cancel','term_forget','term_prompt','term_scroll','term_pane_history'].includes(cmd))return null;
      throw new Error(`unconfigured terminal fixture command ${cmd}`);
    }
    if(['face_note','bell_haptic','term_drop_forget'].includes(cmd))return null;
    const answer=await base(cmd,args);
    // The existing attachment validator owns close; the controlled wait ends
    // only on that real leave, never by clearing an arbitrary fixture table.
    return answer;
  };
  // Preserve the existing lease validation and claim timing on leave too.
  const invoke=window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke=async(cmd,args={})=>{
    if(cmd==='term_leave') {
      if(wire.drops.some(drop=>drop.lease===args.lease&&!drop.done))throw new Error('terminal left before its accepted drop settled');
      for(const wait of wire.waits)if(wait.lease===args.lease&&!wait.done){wait.done=true;wait.resolve({bytes:'',seq:wait.seq,gone:true,reset:false,stall:null});}
    }
    return invoke(cmd,args);
  };
}

async function advanceUntil(page,check,description){return until(async()=>{await page.clock.runFor(32);return check();},description);}
const sleep = ms => new Promise(resolve=>setTimeout(resolve,ms));
async function until(check,description){const end=Date.now()+8000;while(!await check()){assert(Date.now()<end,description);await sleep(10);}}
const calls = (page,cmd) => page.evaluate(cmd=>window.__recoveryWire.calls.filter(call=>call.cmd===cmd),cmd);
async function words(page){return page.evaluate(()=>({title:window.__recoveryWords.recovery_title,resume:window.__recoveryWords.recovery_resume,join:window.__recoveryWords.recovery_join,retry:window.__recoveryWords.recovery_retry_intent,choose:window.__recoveryWords.recovery_choose_directory,newShell:window.__recoveryWords.recovery_new_shell,newTerminal:window.__recoveryWords.dial_new_terminal,act:window.__recoveryWords.region_retry}));}
const composerActions=page=>page.locator('[data-conversation-access], [data-conversation-state]');
async function menu(page){
  if(await composerActions(page).getByRole('button').count()||await page.locator('[data-conversation-access][aria-busy=true], [data-conversation-state]:has([aria-busy=true])').count())return;
  if(await page.locator('[data-notice-panel=open]').count())return;
  const id=await page.evaluate(()=>window.__recoveryProbe.current());
  await advanceUntil(page,async()=>await composerActions(page).getByRole('button').count()>0||await page.locator('[data-conversation-access][aria-busy=true], [data-conversation-state]:has([aria-busy=true])').count()>0||await page.locator('[data-tab="'+id+'"][data-pill-signal]').count()>0,'relationship is visible in its composer or original terminal tab');
  if(await composerActions(page).getByRole('button').count()||await page.locator('[data-conversation-access][aria-busy=true], [data-conversation-state]:has([aria-busy=true])').count())return;
  await page.locator('[data-tab="'+id+'"]').click();await advanceRecoveryClock(page,500);
  await page.locator('[data-notice-panel=open]').waitFor();
}
async function action(page,label){
  const w=await words(page);
  if(label===w.join)await page.evaluate(async()=>{
    // A healthy session has no recovery button. Seed a previously authorized
    // caller intent through the real IDB owner to exercise reconciliation.
    const id=window.__recoveryProbe.current(),home=window.__recoveryProbe.row().execution_home;
    const store=await import('/src/lib/session-recovery-intent.ts');
    if(await store.readRecoveryIntent(home,id))return;
    const api=await import('/src/api.ts'),offer=await api.sessionRecovery(home,id);
    const nonce=Array.from(crypto.getRandomValues(new Uint8Array(16)),n=>n.toString(16).padStart(2,'0')).join('');
    await store.rememberRecoveryIntent({home,id,operation:'native',expected_run:offer.current_run,token:{epoch:offer.next_attempt_epoch,nonce},cwd:null});
  });
  await menu(page);
  const name=label===w.choose?w.choose:label===w.newShell||label===w.newTerminal?w.newTerminal:w.act;
  const composer=composerActions(page).getByRole('button',{name,exact:true});
  if(await composer.count())await composer.click();else await page.locator('[data-notice-panel=open] [data-notice-act]').filter({hasText:name}).click();
}
async function closeMenu(page){await page.keyboard.press('Escape');}
async function pendingCount(page){return page.evaluate(()=>new Promise((resolve,reject)=>{const q=indexedDB.open('khor-session-recovery',1);q.onsuccess=()=>{const db=q.result,t=db.transaction('caller'),r=t.objectStore('caller').count();r.onsuccess=()=>resolve(r.result);r.onerror=()=>reject(r.error);t.oncomplete=()=>db.close();};q.onerror=()=>reject(q.error);}));}
async function newTerminal(page) {
  await page.evaluate(()=>window.__recoveryProbe.patch({kind:'shell',category:'shell',can_control:true,attachable:true,word:'idle',dead:false,ended:null}));
  await page.clock.runFor(500);
  await advanceUntil(page,()=>page.evaluate(()=>window.__recoveryWire.calls.some(call=>call.cmd==='term_ready')),'actual terminal attached and ready');
  await page.waitForFunction(()=>document.querySelector('[data-terminal]')?.__xterm?.buffer.active.getLine(0)?.translateToString().includes('TERMINAL'));
}
async function holdPathDrop(page) {
  const index=await page.evaluate(()=>window.__recoveryWire.drops.length);
  await page.evaluate(index=>{window.__recoveryWire.holdDrop=true;const dt=new DataTransfer();dt.setData('application/x-khor-path',JSON.stringify({machine:null,path:'/fixture/controlled-file',token:'recovery-owned-drop-'+index}));document.querySelector('[data-terminal]').dispatchEvent(new DragEvent('drop',{dataTransfer:dt,bubbles:true,cancelable:true}));},index);
  await page.clock.runFor(300);
  assert.equal(await page.evaluate(()=>window.__recoveryWire.drops.length),index,'Path drop chooses files without starting IO');
  await page.locator('[data-attachment-picker] [data-files-send]').click();
  await until(()=>page.evaluate(index=>window.__recoveryWire.drops.length===index+1,index),'Explicit Send enters the real sender IO');
  return index;
}

// Relationship and action groups keep their actual view/IDB assertions separate
// from the original history capture/read cases.
export async function exerciseRecoveryActions(scenario,page,helpers) {
  const A='a'.repeat(64),B='b'.repeat(64);
  const publicCalls=cmd=>calls(page,cmd);
  const heldAction=async(label)=>{const index=await page.evaluate(()=>window.__recoveryWire.actions.length);await page.evaluate(()=>{window.__recoveryWire.holdAction=true;});const w=await words(page);await action(page,label??w.join);await until(()=>page.evaluate(index=>window.__recoveryWire.actions.length===index+1,index),'explicit action reached controlled IO');return index;};
  if(scenario==='released-ended-shell') {
    await newTerminal(page);
    // The host can lose its control pipe a poll before the final exit arrives.
    await page.evaluate(()=>window.__recoveryProbe.patch({can_control:false,attachable:false,hosted:false}));
    await advanceUntil(page,async()=>(await publicCalls('term_leave')).length===1,'the lost terminal released its lease');
    await page.evaluate(()=>window.__recoveryProbe.patch({dead:true,word:'failed',ended:{exit:1}}));
    await advanceUntil(page,async()=>await page.locator('[data-term-ended-why]').isVisible(),'an unmounted terminal reads the ended page');
    assert.equal((await publicCalls('term_open')).length,1,'a stale tab cannot reopen a dead terminal');
    assert.equal((await publicCalls('term_ended')).length,1);
    assert.equal(await page.locator('[data-kept-terminal=alpha]').count(),0);
    return;
  }
  if(scenario==='retained-remote-ended-shell') {
    await page.evaluate(B=>{
      window.__recoveryWire.termHome=B;
      window.__recoveryProbe.patch({source:'Remote machine',home:'fixture-B',execution_home:B,hosted:false,dead:false});
    },B);
    await newTerminal(page);
    await advanceUntil(page,()=>page.evaluate(()=>window.__recoveryWire.waits.some(wait=>!wait.done)),'remote terminal started its real output wait');
    await page.evaluate(()=>{
      const box=document.querySelector('[data-terminal]');
      window.__retainedRemoteTerminal={box,term:box.__xterm};
      const wire=window.__recoveryWire;
      wire.failEnded=true;
      window.__recoveryProbe.patch({dead:true,word:'failed',attachable:false,hosted:false,mux:false,ended:null,at_ms:2});
      const lastLine='FINAL REMOTE OUTPUT'.padEnd(box.__xterm.cols,'=');
      for(const wait of wire.waits)if(!wait.done){wait.done=true;wait.resolve({bytes:btoa(lastLine+'\r\n'),seq:wait.seq+1,gone:true,reset:false,stall:null});}
    });
    await advanceUntil(page,()=>page.evaluate(()=>{
      const box=document.querySelector('[data-terminal]');
      if(!box?.__xterm)return false;
      const buffer=box.__xterm.buffer.active;
      return Array.from({length:buffer.length},(_,i)=>buffer.getLine(i)?.translateToString(true)).join('\n').includes('FINAL REMOTE OUTPUT');
    }),'ended remote terminal painted its actual last output');
    const retained=await page.evaluate(()=>{
      const saved=window.__retainedRemoteTerminal,box=document.querySelector('[data-terminal]');
      return {sameNode:box===saved.box,sameTerminal:box?.__xterm===saved.term,active:box?.closest('[data-kept-terminal]')?.hasAttribute('data-active')};
    });
    assert.deepEqual(retained,{sameNode:true,sameTerminal:true,active:true},'remote death with no local ended metadata retains the same displayed terminal');
    assert.equal(await page.locator('[data-kept-terminal=alpha][data-active] [data-terminal]').isVisible(),true);
    const terminal=page.locator('[data-kept-terminal=alpha][data-active]');
    const status=await terminal.locator('[data-term-over]').boundingBox();
    const screen=await terminal.locator('.xterm-screen').boundingBox();
    assert.ok(status && screen && status.height>0 && screen.height>0 && status.y+status.height<=screen.y,
      'the ended status must leave the entire first line readable');
    assert.equal((await publicCalls('term_ended')).length,0,'an offline history fetch cannot displace an already retained terminal');
    assert.equal((await publicCalls('term_open')).length,1,'retention does not attach again after the host ended');
    // A cold dead mux row has no retained terminal. It must use the ended
    // reader and show its offline error, rather than attaching merely for mux.
    await page.evaluate(B=>{
      window.__recoveryProbe.patch({kind:'shell',category:'shell',can_control:true,source:'Remote machine',home:'fixture-B',execution_home:B,dead:true,word:'failed',attachable:false,hosted:false,mux:true,ended:null},'beta');
      window.__recoveryProbe.select('beta');
    },B);
    await page.clock.runFor(500);
    await page.locator('[data-region-state=error]').filter({hasText:'Remote terminal history offline fixture'}).waitFor();
    assert.equal((await publicCalls('term_open')).filter(call=>call.args.id==='beta').length,0,'a dead remote mux cannot bypass terminal admission');
    return;
  }
  if(scenario==='remote-ended-metadata-failure') {
    await page.evaluate(B=>window.__recoveryProbe.patch({kind:'shell',category:'shell',source:'Remote machine',home:'fixture-B',execution_home:B,can_control:false,attachable:false,hosted:false,dead:false,word:'idle',ended:null}),B);
    await advanceUntil(page,()=>page.evaluate(B=>window.__recoveryWire.calls.some(call=>call.cmd==='session_recovery'&&call.args.home_id===B),B),'remote live row reads its recovery metadata');
    const before=(await publicCalls('session_recovery')).length;
    await page.evaluate(()=>{
      window.__recoveryWire.failOffer=true;
      // A seen clean ending can keep the same idle word and has no local
      // ending detail. The explicit dead flag must still refresh the offer.
      window.__recoveryProbe.patch({dead:true,ended:null});
    });
    await advanceUntil(page,async()=>(await publicCalls('session_recovery')).length>before,'remote death refreshes metadata even when word and local ending detail do not change');
    await until(()=>page.locator('[data-tab=alpha][data-pill-signal=unconfirmed]').count().then(n=>n===1),'a dead remote row keeps an actionable diagnostic failure on its pill');
    await menu(page);
    assert.equal(await page.locator('[data-notice-panel=open] [data-notice-act]').count(),1,'unavailable metadata offers the existing safe refresh');
    const refreshed=(await publicCalls('session_recovery')).length;
    await page.locator('[data-notice-panel=open] [data-notice-act]').click();
    await advanceUntil(page,async()=>(await publicCalls('session_recovery')).length>refreshed,'the visible refresh retries only the metadata read');
    assert.equal((await publicCalls('recover_session')).length,0);
    assert.equal((await publicCalls('new_shell_run')).length,0);
    return;
  }
  if(scenario==='foreground-metadata-failure') {
    await newTerminal(page);
    const before=(await publicCalls('session_recovery')).length;
    await page.evaluate(()=>{
      window.__recoveryWire.failOffer=true;
      Object.defineProperty(document,'hidden',{configurable:true,value:true});
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await page.clock.runFor(100);
    await page.evaluate(()=>{
      Object.defineProperty(document,'hidden',{configurable:true,value:false});
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await advanceUntil(page,async()=>(await publicCalls('session_recovery')).length>before,'foreground refreshes the metadata');
    await page.clock.runFor(500);
    assert.equal(await page.locator('[data-tab=alpha][data-pill-signal]').count(),0,'a passive query failure does not override the connected terminal');
    assert.equal((await publicCalls('term_open')).length,1,'foreground does not replace a working attachment');
    assert.equal((await publicCalls('recover_session')).length,0);
    assert.equal((await publicCalls('new_shell_run')).length,0);
    return;
  }
  if(scenario.startsWith('initial-terminal-')) {
    await page.evaluate(()=>window.__recoveryProbe.patch({kind:'shell',category:'shell',can_control:true,attachable:true,word:'idle',dead:false,ended:null}));
    await page.clock.runFor(500);
    await advanceUntil(page,async()=>(await publicCalls('term_open')).length===1,'first terminal connection attempted');
    if(scenario==='initial-terminal-refused') {
      await page.getByText('Authentication refused fixture',{exact:true}).waitFor();
      await page.clock.runFor(10000);
      assert.equal((await publicCalls('term_open')).length,1,'a definitive refusal is not retried');
      assert.equal((await publicCalls('term_attach')).length,0);
      return;
    }
    await until(()=>page.locator('[data-tab=alpha][data-pill-signal=rejoin]').count().then(n=>n===1),'temporary connection failure uses the existing reconnect pill');
    if(scenario==='initial-terminal-connect-cancelled') {
      await page.evaluate(()=>window.__chatReact.close());
      await page.clock.runFor(10000);
      assert.equal((await publicCalls('term_open')).length,1,'closing the view cancels its pending retry');
      assert.equal((await publicCalls('term_attach')).length,0);
      return;
    }
    assert.equal((await publicCalls('term_attach')).length,0,'failed open does not publish an attachment');
    await menu(page);
    assert.equal(await page.locator('[data-notice-act]').count(),0,'automatic reconnect has no duplicate action');
    await closeMenu(page);
    await advanceUntil(page,async()=>(await publicCalls('term_ready')).length===1,'initial connection automatically recovers');
    assert.equal((await publicCalls('term_open')).length,2,'only one retry is needed');
    assert.equal((await publicCalls('term_attach')).length,1);
    assert.equal((await publicCalls('recover_session')).length,0,'attachment does not restart execution');
    assert.equal((await publicCalls('new_shell_run')).length,0,'attachment never creates a replacement shell');
    await until(()=>page.locator('[data-tab=alpha][data-pill-signal=rejoin]').count().then(n=>n===0),'successful initial attachment clears reconnect activity');
    return;
  }
  if(scenario==='automatic-entry-and-later-exit') {
    await until(()=>page.evaluate(()=>window.__recoveryWire.actions.length===1),'owned supported dialogue automatically continues on entry');
    assert.equal((await publicCalls('recover_session')).length,1);
    assert.equal(await page.getByRole('button',{name:(await words(page)).title,exact:true}).count(),0,'there is no independent recovery label');
    await menu(page);
    assert.equal(await page.locator('[data-conversation-access][aria-busy=true], [data-conversation-state]:has([aria-busy=true])').count(),1,'GUI recovery remains visible in its existing composer');
    assert.equal(await page.locator('[data-notice-act]').count(),0,'work in progress has no duplicate retry');
    await closeMenu(page);
    await page.evaluate(({A})=>{
      window.__recoveryWire.offer(A,'alpha',{current_run:'continued-run',next_attempt_epoch:'2'});
      window.__recoveryProbe.patch({word:'idle',dead:false,ended:null});
    },{A});
    // Live row metadata can arrive before the recovery reply. It opens a
    // control pipe that the confirmed continuation subsequently replaces.
    await until(async()=>(await helpers.calls('chat_wait')).length>0,'live metadata opens the provisional attachment');
    const provisional=(await helpers.calls('chat_wait')).at(-1).args.lease;
    await page.evaluate(()=>window.__recoveryWire.releaseAction(0,{kind:'opened',id:'alpha',run_id:'continued-run'}));
    await until(()=>page.locator('[data-tab=alpha][data-pill-signal=rejoin]').count().then(n=>n===0),'successful continuation clears activity');
    await until(async()=>(await helpers.calls('chat_wait')).some(call=>call.args.lease!==provisional),'continued owner polls on its replacement attachment');
    await helpers.capture();
    await helpers.check(['Complete known history.']);
    await page.evaluate(({A})=>{
      window.__recoveryWire.offer(A,'alpha',{execution:'ended',action:'native',current_run:'continued-run',next_attempt_epoch:'2'});
      window.__recoveryProbe.patch({word:'failed',dead:true,ended:{exit:1}});
    },{A});
    await page.clock.runFor(2000);
    assert.equal((await publicCalls('recover_session')).length,1,'a later explicit exit while viewing is never automatically restarted');
    await until(()=>composerActions(page).getByRole('button',{name:'重试',exact:true}).count().then(n=>n>0),'later exit remains visible in the composer after an earlier successful result');
  } else if(scenario==='offer-and-same-sid-rebind') {
    // The initial read-only offer was held before DetailPane mounted. No
    // response to it is needed to paint the canonical history below.
    await until(()=>page.evaluate(()=>window.__recoveryWire.offers.length>0),'read-only offer held');
    assert((await page.locator('[data-chat-column]').innerText()).includes('Complete known history.'));
    assert.equal((await publicCalls('recover_session')).length,0);assert.equal((await publicCalls('new_shell_run')).length,0);
    await page.evaluate(()=>{const w=window.__recoveryWire;w.holdOffer=false;w.releaseOffer(0,w.offers[0].answer);});
    await page.clock.runFor(200);assert.equal(await page.locator('[data-tab=alpha][data-pill-signal]').count(),0,'healthy connected GUI has no relationship warning');assert.equal(await page.getByRole('button',{name:(await words(page)).title,exact:true}).count(),0);
    await page.evaluate(({A})=>{window.__recoveryWire.offer(A,'alpha',{execution:'ended',action:'native'});window.__recoveryProbe.patch({word:'done',dead:true,ended:{exit:0}});},{A});
    await page.waitForFunction(()=>window.__recoveryProbe.row().word==='done'&&window.__recoveryProbe.row().ended?.exit===0);
    const before=(await helpers.calls('chat_open')).length;
    const firstAction=await heldAction((await words(page)).resume);await closeMenu(page);
    await page.evaluate(({A})=>{window.__chatWire.source(['Recovered after own row transition.']);window.__recoveryWire.offer(A,'alpha',{current_run:'published-new-run',next_attempt_epoch:'2'});window.__recoveryProbe.patch({word:'idle',dead:false,ended:null,can_control:true});},{A});
    await page.waitForFunction(()=>window.__recoveryProbe.row().word==='idle'&&window.__recoveryProbe.row().ended===null);
    assert.equal((await helpers.calls('chat_open')).length,before,'row polling alone does not fake the required sameSID rebind');
    await page.evaluate(index=>window.__recoveryWire.releaseAction(index,{kind:'opened',id:'alpha',run_id:'published-new-run'}),firstAction);
    await until(async()=>(await helpers.calls('chat_open')).length===before+1,'sameSID success really reopens view after its own row status changed');
    await helpers.capture();await helpers.check(['Recovered after own row transition.']);

    const lateAction=await heldAction();await closeMenu(page);await page.evaluate(()=>{window.__chatWire.source(['Current beta remains.']);window.__recoveryProbe.select('beta');});
    await until(async()=>(await helpers.calls('chat_open')).at(-1)?.args.id==='beta','new target has its own actual view');
    await helpers.capture();const betaOpens=(await helpers.calls('chat_open')).length;
    await page.evaluate(index=>window.__recoveryWire.releaseAction(index,{kind:'opened',id:'alpha',run_id:'late-retired-run'}),lateAction);
    await page.clock.runFor(200);assert.equal(await page.evaluate(()=>window.__recoveryProbe.current()),'beta');assert.equal((await helpers.calls('chat_open')).length,betaOpens,'old target does not rebind or navigate current view');await helpers.check(['Current beta remains.'],['Late abandoned owner.']);
  } else if(scenario==='idb-retries-and-shared-pages') {
    const w=await words(page);await page.evaluate(()=>{window.__recoveryWire.replies.push({error:'controlled transport ambiguity'});});
    await action(page,w.join);await until(async()=>(await publicCalls('recover_session')).length===1,'first actual recovery payload sent');
    await closeMenu(page);await page.evaluate(()=>window.__recoveryWire.replies.push({kind:'pending',id:'alpha',attempt_epoch:'1'}));
    await until(()=>composerActions(page).getByRole('button',{name:'重试',exact:true}).count().then(n=>n>0),'failed relationship exposes retry in the composer');
    await action(page,w.retry);await until(async()=>(await publicCalls('recover_session')).length===2,'transport retry sent');
    await closeMenu(page);await page.evaluate(()=>window.__recoveryWire.replies.push({kind:'unknown',id:'alpha',attempt_epoch:'1',reason:'controlled unknown'}));
    // Dispatch precedes the real IDB transaction and React effect that arm the retry.
    // Let both event loops progress instead of freezing time after one early tick.
    await advanceUntil(page,async()=>(await publicCalls('recover_session')).length===3,'pending request automatically reconciled');
    const sent=await publicCalls('recover_session');assert.deepEqual(sent[1].args,sent[0].args);assert.deepEqual(sent[2].args,sent[0].args);assert.equal(await pendingCount(page),1);
    await closeMenu(page);
    const capturesBefore=(await helpers.calls('chat_capture')).length,leavesBefore=(await helpers.calls('chat_leave')).length;
    await page.evaluate(()=>window.__chatReact.close());await until(async()=>(await helpers.calls('chat_leave')).length>leavesBefore,'actual view unmounted with unresolved caller intent');
    await page.evaluate(()=>{window.__recoveryWire.replies.push({kind:'pending',id:'alpha',attempt_epoch:'1'});window.__chatReact.open();});await until(async()=>(await helpers.calls('chat_capture')).length>capturesBefore,'new mounted view captures independently');await helpers.capture();
    await until(async()=>(await publicCalls('recover_session')).length===4,'remounted UI retries persisted payload');assert.deepEqual((await publicCalls('recover_session'))[3].args,sent[0].args);
    await closeMenu(page);await page.evaluate(()=>window.__recoveryWire.replies.push({kind:'refused',reason:'controlled final reply'}));await advanceUntil(page,async()=>await pendingCount(page)===0,'final typed reply retires only this payload');await closeMenu(page);
    // Both pages share one real browser context and origin/IndexedDB.
    await page.evaluate(({A})=>window.__recoveryWire.offer(A,'alpha',{next_attempt_epoch:'2'}),{A});const sharedAction=await heldAction();await closeMenu(page);const first=(await publicCalls('recover_session')).at(-1).args;
    const peer=await page.context().newPage();assert.equal(peer.context(),page.context(),'both UI pages use the same browser context');try {
      await helpers.preparePeer(peer);await peer.goto(page.url()+'&hold_action=1');assert.equal(await peer.evaluate(()=>location.origin),await page.evaluate(()=>location.origin),'both pages share the actual IDB origin');await until(()=>peer.locator('[data-chat-column]').count().then(n=>n>0),'peer production view mounted');
      const w=await words(peer); // Entry reconciles the existing caller token automatically.
      await until(()=>calls(peer,'recover_session').then(a=>a.length===1),'same-target second page sends existing payload');assert.deepEqual((await calls(peer,'recover_session'))[0].args,first);
      await closeMenu(peer);await peer.evaluate(()=>window.__recoveryProbe.select('beta'));await until(()=>peer.evaluate(()=>window.__recoveryProbe.current()==='beta'),'different target selected');await until(()=>calls(peer,'chat_open').then(rows=>rows.at(-1)?.args.id==='beta'),'different target has its own view');
      await action(peer,w.join);await until(()=>calls(peer,'recover_session').then(a=>a.length===2),'different target does not wait for alpha request');const other=(await calls(peer,'recover_session'))[1].args;assert.equal(other.id,'beta');assert.notEqual(other.token.nonce,first.token.nonce);assert.equal(await pendingCount(page),2);
      await page.evaluate(index=>window.__recoveryWire.releaseAction(index,{kind:'refused',reason:'controlled final alpha'}),sharedAction);await peer.evaluate(()=>{window.__recoveryWire.releaseAction(0,{kind:'refused',reason:'controlled same-alpha final'});window.__recoveryWire.releaseAction(1,{kind:'refused',reason:'controlled beta final'});});await until(async()=>await pendingCount(page)===0,'independent final replies release both target slots');
      const peerFacts=await peer.evaluate(()=>({origin:location.origin,calls:window.__recoveryWire.calls.slice(-48)}));await page.evaluate(facts=>window.__recoveryWire.peers.push(facts),peerFacts);
    }catch(error){const diagnostics=await peer.evaluate(()=>({id:window.__recoveryProbe.current(),calls:window.__recoveryWire.calls.slice(-24),tabs:[...document.querySelectorAll('[data-tab]')].map(t=>({id:t.getAttribute('data-tab'),signal:t.getAttribute('data-pill-signal')})),text:document.body.innerText.slice(0,1500)}));console.log('RECOVERY_PEER_FAILURE',JSON.stringify(diagnostics));throw error;}finally{await peer.close();}
  } else if(scenario==='directory-required-shell') {
    // Independent new Shell UI coverage; original13 do not claim this behavior.
    await page.evaluate(({A})=>{window.__recoveryWire.offer(A,'alpha',{action:'new_shell',execution:'ended',current_run:'alpha',next_attempt_epoch:'4',native:null});window.__recoveryWire.replies.push({kind:'directory_required',id:'alpha'});window.__recoveryProbe.patch({kind:'shell',category:'shell',word:'failed',can_control:false,attachable:false,dead:true,ended:{exit:0}});},{A});
    const newLabel=await page.evaluate(()=>window.__recoveryWords.recovery_new_shell);await action(page,newLabel);
    await until(async()=>(await publicCalls('new_shell_run')).length===1,'old cwd request completed');const first=(await publicCalls('new_shell_run'))[0].args;
    await page.evaluate(({A})=>{window.__recoveryWire.holdOfferTargets.push(JSON.stringify([A,'fresh-shell']));window.__recoveryWire.offer(A,'alpha',{action:'new_shell',execution:'ended',current_run:'alpha',next_attempt_epoch:'5',native:null});window.__recoveryWire.replies.push({kind:'opened',id:'fresh-shell',previous:'alpha'});},{A});
    const w=await words(page);
    // Dispatch is observed before the final reply's IDB retirement and UI
    // publication. Do not click the old ended notice during that transition.
    const directoryLabel=await page.evaluate(()=>window.__recoveryWords.recovery_pill_directory);
    await until(async()=>await composerActions(page).getByRole('button',{name:w.choose,exact:true}).count()>0
      || await page.locator('[data-tab="alpha"] [data-notice-short]').filter({hasText:directoryLabel}).count()>0,'The directory-required action is actually presented');
    await menu(page);
    await page.getByRole('button',{name:w.choose,exact:true}).click();const field=page.locator('[data-dir-picker-path] input, input[data-dir-picker-path]');await field.fill('/fixture/chosen');
    const take=await page.evaluate(()=>window.__recoveryWords.dir_picker_take);await page.getByRole('button',{name:take,exact:true}).click();
    await until(async()=>(await publicCalls('new_shell_run')).length===2,'confirmed new cwd sends a new intent');const second=(await publicCalls('new_shell_run'))[1].args;
    assert.equal(first.cwd,null);assert.equal(second.cwd,'/fixture/chosen');assert.equal(second.expected_run,'alpha');assert.equal(second.home_id,A);assert.equal(second.token.epoch,'5');assert.notEqual(second.token.nonce,first.token.nonce);
    await until(()=>page.evaluate(()=>window.__recoveryProbe.current()==='fresh-shell'),'newShell alone opens fresh logical SID');
    await until(()=>page.evaluate(()=>window.__recoveryWire.calls.some(c=>c.cmd==='term_ready'&&c.args.id==='fresh-shell')),'newShell really mounts a Ready terminal');
    assert.equal(await page.getByRole('button',{name:(await words(page)).title,exact:true}).count(),0,'new terminal has no independent recovery label');assert.equal(second.expected_run,'alpha','new run still names the previous run in its authoritative request');
  } else if(scenario==='terminal-owner-transfer') {
    await page.evaluate(({A})=>window.__recoveryWire.offer(A,'alpha',{native:null}),{A});await newTerminal(page);
    assert.equal(await page.locator('[data-tab=alpha][data-pill-signal]').count(),0,'healthy shell is a normal pill');
    await page.evaluate(()=>{window.__firstRecoveryTerminal=document.querySelector('[data-terminal]').__xterm;window.__recoveryProbe.patch({kind:'shell',category:'shell',can_control:true,attachable:true},'beta');window.__recoveryProbe.select('beta');});await page.clock.runFor(500);await advanceUntil(page,()=>page.evaluate(()=>window.__recoveryWire.calls.some(c=>c.cmd==='term_ready'&&c.args.id==='beta')),'second actual kept terminal opened');
    await page.evaluate(()=>{window.__otherRecoveryTerminal=document.querySelector('[data-kept-terminal="beta"] [data-terminal]').__xterm;window.__recoveryProbe.select('alpha');});await page.clock.runFor(32);
    for (const bounce of [false,true]) {
      const index=await holdPathDrop(page);
      const opened=await page.evaluate(()=>window.__recoveryWire.terminals.length);
      const readyBefore=(await publicCalls('term_ready')).filter(c=>c.args.id==='alpha').length;
      const leaves=(await publicCalls('term_leave')).length, cancels=(await publicCalls('term_drop_cancel')).length;
      if(!bounce) {
        await page.evaluate(()=>window.__recoveryWire.replies.push({kind:'join',id:'alpha',current_run:'fixture-run-alpha'}));const w=await words(page);await action(page,w.join);await closeMenu(page);
      } else {
        await page.evaluate(({B})=>{window.__recoveryWire.termHome=B;window.__recoveryProbe.patch({execution_home:B,home:'fixture-B'});},{B});
        await page.clock.runFor(32);
        await until(()=>page.locator('[data-kept-terminal="alpha"][data-active]').count().then(n=>n===0),'home B retires actual interactive A');
        await page.evaluate(({A})=>{window.__recoveryWire.termHome=A;window.__recoveryProbe.patch({execution_home:A,home:'fixture-A'});},{A});
      }
      await page.clock.runFor(400);
      assert.equal(await page.evaluate(()=>window.__recoveryWire.terminals.length),opened,'no reconnect can destroy accepted held transfer');
      assert.equal((await publicCalls('term_drop_cancel')).length,cancels);assert.equal((await publicCalls('term_leave')).length,leaves);
      assert(await page.evaluate(()=>document.querySelector('[data-terminal]').__xterm===window.__firstRecoveryTerminal),'same owned terminal remains until IO finishes');
      if(bounce)assert.equal(await page.locator('[data-kept-terminal="alpha"][data-active]').count(),0,'returning A does not unretire its old seat');
      await page.evaluate(index=>window.__recoveryWire.releaseDrop(index),index);await page.clock.runFor(500);
      await advanceUntil(page,async()=>await page.evaluate(opened=>window.__recoveryWire.terminals.length===opened+1,opened)&&(await publicCalls('term_ready')).filter(c=>c.args.id==='alpha').length===readyBefore+1,'actual original IO completion permits a fully Ready new connection');
      if(!bounce)assert(await page.evaluate(()=>document.querySelector('[data-terminal]').__xterm===window.__firstRecoveryTerminal),'same-home rejoin preserves mounted terminal and staged state');
      else assert(await page.evaluate(()=>document.querySelector('[data-terminal]').__xterm!==window.__firstRecoveryTerminal),'retired A gets a fresh generation after IO');
    }
    assert.equal((await publicCalls('term_open')).filter(call=>call.args.id==='beta').length,1,'other kept terminal never remounts');
    assert.equal((await publicCalls('term_leave')).filter(call=>call.args.id==='beta').length,0,'other kept resource never leaves');
    assert(await page.evaluate(()=>document.querySelector('[data-kept-terminal="beta"] [data-terminal]').__xterm===window.__otherRecoveryTerminal));
  } else throw new Error('Unknown S3 recovery group: '+scenario);
}
