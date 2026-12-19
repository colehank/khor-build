// Disposable native Lab only. Real AppKit/WKWebView and Tauri commands on the
// Lab's private store; no mocked IPC, production credentials or model calls.
async function maturityProbe({profile=false}={}) {
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
  const until = async (test, label) => {
    const end = performance.now() + 5000;
    while (performance.now() < end) { if (test()) return; await frame(); }
    throw Error(label);
  };
  const visible = node => node && !node.closest('[inert],[aria-hidden="true"]') && node.getClientRects().length;
  const seat = key => [...document.querySelectorAll(`[data-landing="${key}"]`)].map(node=>node.closest('[role="tab"]')).find(visible);
  window.nativeMaturityStage='navigation-mount';
  const folded=[...document.querySelectorAll('[data-landing-current]')].find(visible);
  if (folded) folded.click();
  await until(() => ['devices','sessions','quota','workspaces'].every(seat), 'Root navigation did not mount');
  const invoke = (command, args) => window.__TAURI_INTERNALS__.invoke(command, args);
  window.nativeMaturityStage='native-backend';
  const focusBefore={hidden:document.hidden,focused:document.hasFocus()};
  if(profile){await invoke('open_settings',{pane:'about',machine:null});await wait(100);}
  const first = await invoke('devices');
  if (!Array.isArray(first) || !first.some(device => device.me)) throw Error('Real private-store backend unavailable');
  const gaps = [], switches = []; let running = true, previous = performance.now();
  const watch = now => { gaps.push(now - previous); previous = now; if (running) requestAnimationFrame(watch); };
  requestAnimationFrame(watch);
  window.nativeMaturityStage='private-fence';
  const held = await fetch('/lab/native-fence').then(response => response.json());
  if (held !== true) throw Error('Private-store contention fixture was not admitted');
  const began = performance.now();
  window.nativeMaturityStage='concurrent-native-reads';
  const results = await Promise.all(Array.from({length:8}, () => invoke('devices')));
  const fencedMs = performance.now() - began;
  if (results.some(rows => !Array.isArray(rows) || !rows.some(row => row.me))) throw Error('A contended native read failed');
  window.nativeMaturityStage='root-navigation';
  // Pressing the already selected wide tab intentionally folds its sidebar.
  // Start with the next section so every recorded activation is a switch.
  const keys=['devices','sessions','quota','workspaces'];
  const selected=keys.findIndex(key=>seat(key)?.getAttribute('aria-selected')==='true');
  for (let step=1;step<=24;step++) {
    const key=keys[(selected+step+keys.length)%keys.length];
    const tab = seat(key); if (!tab) throw Error('Navigation seat disappeared: ' + key);
    const start = performance.now(); tab.click();
    await until(() => seat(key)?.getAttribute('aria-selected') === 'true', 'Root navigation did not select ' + key);
    await frame(); await frame(); switches.push({key, ms: performance.now() - start});
    await wait(50);
  }
  const baselineGaps=gaps.slice(), profiles=[];
  if(profile){
    const transparent=document.documentElement.getAttribute('data-window-transparent');
    const resetChrome=()=>{if(transparent===null)document.documentElement.removeAttribute('data-window-transparent');else document.documentElement.setAttribute('data-window-transparent',transparent);window.dispatchEvent(new Event('khor:window-surface'))};
    const flags=new Map(), percentile=(values,q)=>{const sorted=values.slice().sort((a,b)=>a-b);return sorted[Math.floor(sorted.length*q)]??0};
    const restore=()=>{for(const [node,value]of flags){if(value===null)node.removeAttribute('data-glisse-refraction');else node.setAttribute('data-glisse-refraction',value)}};
    try{
      const modes=['baseline','nav-flat','pane-flat','root-flat'];
      if(document.documentElement.hasAttribute('data-window-native-chrome'))modes.push('native-chrome');
      for(const mode of [...modes,...modes.toReversed()]){
        restore();resetChrome();
        if(mode==='native-chrome'){document.documentElement.setAttribute('data-window-transparent','');window.dispatchEvent(new Event('khor:window-surface'))}
        const selector=mode==='nav-flat'?'[data-landing-pair]':mode==='pane-flat'?'[data-app-sidebar],[data-app-sidebar-material]':mode==='root-flat'?'html':null;
        if(selector)for(const node of document.querySelectorAll(selector)){if(!flags.has(node))flags.set(node,node.getAttribute('data-glisse-refraction'));node.setAttribute('data-glisse-refraction','off')}
        await frame();await frame();
        window.nativeMaturityStage='optics-'+mode;
        const from=gaps.length,changes=[],timerGaps=[];let last=performance.now();const heartbeat=setInterval(()=>{const now=performance.now();timerGaps.push(now-last);last=now},16);
        try{
          const at=keys.findIndex(key=>seat(key)?.getAttribute('aria-selected')==='true');
          for(let step=1;step<=8;step++){
            const key=keys[(at+step+keys.length)%keys.length],tab=seat(key);const began=performance.now();tab.click();
            await until(()=>seat(key)?.getAttribute('aria-selected')==='true','Profile navigation did not select '+key);
            await frame();await frame();changes.push(performance.now()-began);await wait(50);
          }
        }finally{clearInterval(heartbeat)}
        const frames=gaps.slice(from);profiles.push({mode,changes,navP95:percentile(changes,.95),frameP95:percentile(frames,.95),maxFrame:Math.max(...frames),timerP95:percentile(timerGaps,.95),maxTimer:Math.max(...timerGaps)});
      }
    }finally{restore();resetChrome()}
  }
  running = false;
  if (document.querySelector('[data-cannot-reach]')) throw Error('Private native navigation reported an unreachable host');
  if (gaps.length < 15) throw Error('Native rendering frames did not continue during reads and navigation');
  baselineGaps.sort((a,b) => a-b);
  return {nativeBackend:true, focusBefore,focusAfter:{hidden:document.hidden,focused:document.hasFocus()},surface:{platform:document.documentElement.dataset.windowPlatform,transparent:document.documentElement.hasAttribute('data-window-transparent'),nativeChrome:document.documentElement.hasAttribute('data-window-native-chrome')},profiles, privateFenceMs:350, concurrentReads:results.length, fencedMs,
    switches, frameGapP95:baselineGaps[Math.floor(baselineGaps.length*.95)], maxFrameGap:Math.max(...baselineGaps)};
}
