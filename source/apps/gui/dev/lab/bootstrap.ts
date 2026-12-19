import {handOff} from '../../src/lib/composer-handoff';
import {composerFiles} from '../../src/lib/composer-files';
import {createLabFixture} from './fixture';
import {scenes, sessionIds, independentKhorSession, type Scene} from './scenes';
import {configureLabBackend} from './backend-context';
import {FixtureRefusal} from './navigation';
import {officeFixtures,visualFixtures} from './preview-fixtures';
import {readPreview} from './preview-state';
import {isLocalRead,localReadBlocked,localReadOnlyMessage} from './local-read-policy.mjs';
import type {DeviceRow} from '../../src/gen/bindings/DeviceRow';

type Runtime = {mode: 'frontend'|'full'; scene: Scene; tree: string; revision: string;realData?:boolean};
const version = document.querySelector<HTMLMetaElement>('meta[name="khor-lab-version"]')?.content;
const settings: Runtime = await fetch('/lab/runtime' + (version ? '?version=' + encodeURIComponent(version) : '')).then(r => {
  if (!r.ok) throw new Error('Start this entry with khor-dev lab start');
  return r.json();
});
const query = new URLSearchParams(location.search);
const requested = settings.mode === 'frontend' ? query.get('scene') : null;
if (requested && !(requested in scenes)) throw new Error('Unknown Lab scene');
const runtime = requested ? {...settings, scene: requested as Scene} : settings;
const realData=runtime.mode==='frontend'&&runtime.realData===true&&query.get('data')!=='fixture';
document.documentElement.dataset.labSource=realData?'local-read':'fixture';
if (!(runtime.scene in scenes)) throw new Error('Unknown Lab scene');
const native = '__TAURI_INTERNALS__' in window;
if (runtime.mode === 'full' && !native) throw new Error('Full Lab requires its isolated native host; use the frontend link for browser review');
configureLabBackend(runtime.mode);
// Native pointer diagnostics stay inside the isolated Lab. Record event state,
// never terminal bytes, destinations or credentials; production has no listener.
if (runtime.mode === 'full') {
  const {faceNote} = await import('../../src/api');
  let remaining = 32;
  for (const type of ['mousedown', 'mouseup']) document.addEventListener(type, event => {
    const mouse = event as MouseEvent;
    const host = (event.target as Element | null)?.closest<HTMLElement>('[data-terminal]');
    const term = (host as HTMLElement & {__xterm?: {hasSelection:()=>boolean;modes:{mouseTrackingMode:string};_core?:{linkifier?:{currentLink?:unknown}}}} | null)?.__xterm;
    if (!term || remaining-- <= 0) return;
    const state = {type,button:mouse.button,selected:term.hasSelection(),tracking:term.modes.mouseTrackingMode,linked:!!term._core?.linkifier?.currentLink,target:(event.target as Element).tagName};
    void faceNote('Lab terminal pointer '+JSON.stringify(state)).catch(()=>{});
  }, true);
}
if (query.has('bridge')) throw new Error('Lab does not connect to external API bridges');
if(query.has('environment')&&runtime.mode!=='frontend')throw new Error('Browser environments require frontend Lab');
const preview=query.has('environment')?readPreview(JSON.parse(query.get('environment')!)):null;
const scene = scenes[runtime.scene];
const khorSession = runtime.scene==='khor'||query.get('khor')==='independent' ? independentKhorSession : undefined;
const items = Number(query.get('items') ?? 5), machines = Number(query.get('machines') ?? 3);
if (![2,3,5].includes(items) || ![0,1,3,6,60].includes(machines)) throw new Error('Lab data supports items=2/3/5 and machines=0/1/3/6/60');
const pageSize=query.has('short-pages')?4:128;
let noticeDriver:{ready:()=>boolean;trigger:(burst:boolean)=>string[]}|undefined;
const identity = `${query.get('history')??'default'}/${pageSize}/${query.has('handoff')}/${query.has('attachments')}/${runtime.tree}/${runtime.scene}/${runtime.revision}/${items}/${machines}/${query.get('file')??''}/${khorSession??''}/${realData?'local-read':'fixture'}`;
if (runtime.mode === 'frontend') {
  if (localStorage.getItem('khor.lab.identity') !== identity) {
    for (const key of Object.keys(localStorage)) if (key.startsWith('khor.')) localStorage.removeItem(key);
    localStorage.setItem('khor.lab.identity', identity);
    localStorage.setItem('khor.lang', 'zh');
    const active = scene.session ?? sessionIds[0];
    const available = sessionIds.map(id=>id==='wide/all'&&khorSession?khorSession:runtime.scene==='dsh'&&id==='gui/codex-review'?'gui/dsh-review':id);
    const tabs = [active,...available.filter(id => id !== active)].slice(0,items);
    localStorage.setItem('khor.sessions.tabs', JSON.stringify({tabs,active}));
    const landing = ['workspace','workspaces'].includes(runtime.scene) ? 'workspaces' : ['devices', 'pairing'].includes(runtime.scene) ? 'devices' : runtime.scene === 'browser' ? 'browser' : runtime.scene === 'quota' ? 'quota' : 'sessions';
    localStorage.setItem('khor.place', JSON.stringify({landing, screen: 'list'}));
  }
  const deviceRows=realData?await fetch('/__real_data/devices',{method:'POST',body:'{}'}).then(async response=>{if(!response.ok)throw new Error('Local reads unavailable');return await response.json() as DeviceRow[];}).catch(()=>[]):undefined;
  const fixture = createLabFixture(true, {deviceRows,settings:true,origin: location.origin, content: ['content', 'page'].includes(runtime.scene), items, machines,pageSize, longHistory:query.get('history')==='long', notices:query.get('notices')==='1',noticeBurst:query.get('notices')==='burst', page:runtime.scene==='page',khorSession,dsh:runtime.scene==='dsh',claudeCode:runtime.scene==='claude',codexAcp:runtime.scene==='codex',relayPaths:query.get('relay-paths')==='1'});
  // Seed the data boundary before App's first settings read. A later
  // theme write can otherwise lose to the previous page's saved answer.
  if(preview)fixture.request('set_config',{name:'theme',value:preview.theme});
  if(query.get('notices')==='1'||query.get('notices')==='burst')noticeDriver={
    ready:()=>fixture.request('__ai_preview/notification-ready')===true,
    trigger:burst=>fixture.request('__ai_preview/notification',{burst}) as string[],
  };
  const uploadedText = new Map<string, {text: string; total: number; at_ms: number; digest: string; cut: boolean; binary: boolean}>();
  const original = window.fetch.bind(window);
  window.fetch = async (input, init) => {
    const request = new Request(input, init);
    const url = new URL(request.url);
    if (url.origin !== location.origin || !url.pathname.startsWith('/api/')) return original(input, init);
    if (request.signal.aborted) throw new DOMException('Aborted', 'AbortError');
    try {
      const command = url.pathname.slice('/api/'.length);
      let body:Record<string,unknown>;
      if(['chat_put','upload','term_drop_stage','term_drop_stage_into'].includes(command)){
        body=Object.fromEntries(url.searchParams);
        const bytes=await request.arrayBuffer();
        const mode=fixture.request('__ai_preview/upload-state');
        if(mode==='fail')return Response.json('上传失败，请移除附件后重新添加',{status:503});
        if(mode==='delay')await new Promise(resolve=>setTimeout(resolve,1200));
        body.bytes=bytes.byteLength;
        if(String(body.name??body.path??'').match(/\.(txt|md|json)$/i))body.content=new TextDecoder().decode(bytes);
        const path=fixture.request(command,body);
        if(typeof path==='string' && /\.(txt|md|json)$/i.test(path)){
          uploadedText.set(path,{text:new TextDecoder().decode(bytes),total:bytes.byteLength,at_ms:Date.now(),digest:crypto.randomUUID(),cut:false,binary:false});
        }
        return Response.json(path);
      }else body=await request.json();
      if(realData&&isLocalRead(command,body))return original('/__real_data/'+command,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body),signal:request.signal});
      if(realData&&(localReadBlocked.includes(command)||(command==='khor_agent'&&body.action!=='read')))return Response.json(localReadOnlyMessage,{status:409});
      if(['chat_poll','chat_wait'].includes(command)&&fixture.request('__ai_preview/poll-state')==='fail')return Response.json('读取暂时中断',{status:503});
      if(command==='app_update_check')await new Promise(resolve=>setTimeout(resolve,900));
      if(command==='history_page'){
        const delay=Math.min(4000,Math.max(0,Number(query.get('history-delay'))||0));
        if(delay)await new Promise(resolve=>setTimeout(resolve,delay));
        if(query.get('history-error')==='once'&&body.cursor!==null){query.delete('history-error');return Response.json('Lab simulated history failure',{status:503});}
      }
      const text = (command === 'read_text' || command === 'stat_text') && uploadedText.get(String(body.path));
      const answer = text || await fixture.request(command,body);
      // Delivery moves a staged upload to its conversation home. Preserve the
      // original bytes there too, so a sent attachment can actually be opened.
      const delivered=command==='chat_put_paths'?{from:body.paths,to:answer}
        :command==='khor_agent'&&body.action==='put_paths'?{from:(body.payload as {paths?:unknown})?.paths,to:(answer as {data?:unknown})?.data}:command==='file_transfer'&&(body.request as {operation?:string})?.operation==='run'?{from:(body.request as {items?:{path:string}[]}).items?.map(item=>item.path),to:answer}:null;
      if(delivered&&Array.isArray(delivered.from)&&Array.isArray(delivered.to)){
        const targets=delivered.to;
        delivered.from.forEach((source,index)=>{
          const target=targets[index];if(typeof target!=='string')return;
          for(const [path,file] of [...uploadedText])if(path===source||path.startsWith(String(source)+'/'))uploadedText.set(target+path.slice(String(source).length),file);
        });
      }
      // Polling fixtures must yield so production loops cannot starve rendering.
      if (['chat_wait', 'term_wait', 'term_stream', 'dirs_wait'].includes(command)) await new Promise(r => setTimeout(r, 120));
      return Response.json(answer);
    } catch (error) {
      if (!(error instanceof FixtureRefusal)) console.error('[Lab fixture]', url.pathname, error);
      return Response.json(String(error), {status: 400});
    }
  };
  window.addEventListener('pagehide', () => fixture.dispose(), {once: true});
  if(query.get('history-metrics')==='1')void import('./history-metrics').then(module=>module.historyMetrics());
}
const theme = query.get('theme');
if (theme && ['light', 'dark', 'auto'].includes(theme)) localStorage.setItem('khor.theme', theme);
// Enter through the actual list action; no alternative React tree, layout or gesture host.
if (runtime.mode === 'frontend' && scene.row) {
  const enter = () => {
    if (document.querySelector('[data-session-screen]')) {observer.disconnect();return;}
    const row = [...document.querySelectorAll<HTMLElement>('[data-list] [data-row-open]')].find(el => el.closest('[data-row]')?.getAttribute('data-row')===scene.session);
    if (row) {row.click();observer.disconnect();}
  };
  const observer = new MutationObserver(enter);
  observer.observe(document.body, {childList: true, subtree: true});
  setTimeout(() => observer.disconnect(), 15000);
}
if (runtime.mode === 'frontend' && runtime.scene === 'pairing') {
  let stage = 0;
  const controls = [
    '[data-pane-new]',
    '[data-new-item="khor"]',
    '[data-add-machine="ticket"]:has([data-ticket-window]) [data-segment="join"]',
  ];
  const observer = new MutationObserver(() => {
    const target = [...document.querySelectorAll<HTMLElement>(controls[stage])]
      .find(element => element.getClientRects().length && getComputedStyle(element).visibility === 'visible');
    if (!target) return;
    if (++stage === controls.length) {
      observer.disconnect();
      requestAnimationFrame(() => target.click());
      return;
    }
    if (target.getAttribute('aria-haspopup') === 'menu') {
      target.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    } else target.click();
  });
  observer.observe(document.body, { childList: true, subtree: true });
  setTimeout(() => observer.disconnect(), 15_000);
}
if (runtime.mode === 'frontend' && runtime.scene === 'content') {
  const openFile = () => {
    const link = document.querySelector<HTMLElement>('[data-link="/preview/project/README.md"]');
    if (link) {observer.disconnect();link.click();}
  };
  const observer = new MutationObserver(openFile);
  observer.observe(document.body, {childList: true, subtree: true});
  setTimeout(() => observer.disconnect(), 15000);
}
if (runtime.mode === 'frontend' && runtime.scene === 'page') {
  const openPage = () => {
    const link = document.querySelector<HTMLElement>('[data-md-link="' + location.origin + '/lab/example"]');
    if (link) {observer.disconnect();link.click();}
  };
  const observer = new MutationObserver(openPage);
  observer.observe(document.body, {childList: true, subtree: true});
  setTimeout(() => observer.disconnect(), 15000);
}
if (runtime.mode === 'frontend' && runtime.scene === 'workspace') {
  let opened = false,folderOpened=false;
  const enter = () => {
    const requested=query.get('file');
    const name=requested&&['media/preview.html','media/clip.mp4','media/audio.wav',...officeFixtures,...visualFixtures].includes(requested)?requested:'README.md';
    const file = document.querySelector<HTMLElement>('[data-file-path="/preview/project/'+name+'"]');
    const folder=name.includes('/')?document.querySelector<HTMLElement>('[data-file-path="/preview/project/'+name.split('/')[0]+'"]'):null;
    if(!file&&folder&&!folderOpened){folderOpened=true;folder.click();return;}
    if (file) {observer.disconnect();file.click();return;}
    const row = [...document.querySelectorAll<HTMLElement>('[data-list] [data-ws-row]')].find(el => el.textContent?.includes('project'));
    if (row && !opened) {opened=true;row.click();}
  };
  const observer = new MutationObserver(enter);
  observer.observe(document.body, {childList:true,subtree:true});
  setTimeout(() => observer.disconnect(),15000);
}
if(runtime.mode==='frontend'&&query.has('handoff'))handOff('terminal.txt','$ example\nSynthetic terminal output');
if (runtime.mode === 'frontend' && query.has('attachments') && scene.session?.startsWith('gui/')) {
  const {deviceAttachments} = await import('../../src/lib/term-attachments');
  const draft = composerFiles(scene.session);
  const files = [
    new File(['# 输入框\n\n附件先进入草稿，发送时再传输。\n'], 'design.md', {type: 'text/markdown'}),
    new File(['{"name":"attachment-preview","private":true}\n'], 'package.json', {type: 'application/json'}),
  ];
  draft.add(deviceAttachments(files, false, '这台设备').map(source => ({
    key: draft.key(), name: source.name, size: source.size, source,
    thumb: null, inline: null, path: null, error: null,
  })));
}
Object.defineProperty(window, '__KHOR_LAB__', {value: Object.freeze(runtime)});
await import('../../src/main');
if(runtime.mode==='frontend'&&query.has('glass-compare')){
  const {mountGlassTools}=await import('./glass-tools');mountGlassTools();
}
if(preview) {
  const {installPreviewEnvironment}=await import('./preview-environment');
  installPreviewEnvironment(preview,runtime);
}

if(noticeDriver){const {mountNoticeTools}=await import('./notice-tools');mountNoticeTools(noticeDriver);}
