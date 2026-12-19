export const LAUNCH_STAGES=['spawn_requested','spawn_returned','debug_endpoint_ready','bundled_target_seen','cdp_connected','dom_ready','navigation_ready','first_sessions_request','first_sessions_response','first_sessions_finished','first_fixture_visible','first_fixture_raf'];
export const STARTUP_COMMANDS=['lock_state','config','sessions','devices','face_here','window_event_listen','window_event_unlisten','window_is_focused','window_appearance_support','window_close_guard_ready','agents','agent_inventory','session_drafts','session_draft_edit','sync_now','backend_probe'];
export const NATIVE_STARTUP_STAGES=['process_entered','window_build_started','window_created','navigation_started','navigation_finished','cwd_pinned','language_ready','host_entry_ready','app_presence_ready','resident_dispatched','web_listener_finished','vitals_started','context_ready','tauri_setup_entered','window_transport_ready','window_preferences_ready','host_entry_started','web_listener_started','context_started'];
export function createLaunchTimeline(clock=()=>performance.now()){
 const began=clock(),events=[],seen=new Set(),pollErrors=new Map(),requests=[],transport=[],native=[],network=[];let polls=0,dropped=0;
 return{
  mark(stage,facts={}){const code=LAUNCH_STAGES.indexOf(stage);if(code<0)throw new Error('unknown launch stage');if(seen.has(code))return;seen.add(code);events.push({stage_code:code,at_ms:Math.max(0,clock()-began),...Object.fromEntries(['status','bytes'].filter(key=>Number.isFinite(facts[key])).map(key=>[key,facts[key]]))});},
  poll(error){polls++;if(error){const names=['TimeoutError','AbortError','TypeError','Error'];const code=names.indexOf(error.name);pollErrors.set(code,(pollErrors.get(code)??0)+1);}},
  begin(command,method='POST'){if(requests.length>=256){dropped++;return null;}const row={request:requests.length+1,command_code:STARTUP_COMMANDS.indexOf(command),method_code:['POST','OPTIONS'].indexOf(method),at_ms:Math.max(0,clock()-began),completed:false};requests.push(row);return row;},
  finish(row,facts={}){if(!row)return;row.completed=true;row.duration_ms=Math.max(0,clock()-began-row.at_ms);for(const key of ['status','failed','error_code'])if(Number.isFinite(facts[key])||typeof facts[key]==='boolean')row[key]=facts[key];},
  transport(command){if(transport.length<256)transport.push({command_code:STARTUP_COMMANDS.indexOf(command),at_ms:Math.max(0,clock()-began)});else dropped++;},
  native(line){const checkpoint=/^khor app: startup checkpoint (\d+)$/.exec(line),extra=checkpoint?Number(checkpoint[1]):-1;const stage=extra>=0&&extra<=13?5+extra:line.startsWith('khor app ui: ')?0:line==='khor app: building the Windows main window'?1:line==='khor app: Windows main window created'?2:line==='khor app: main WebView2 navigation Started'?3:line==='khor app: main WebView2 navigation Finished'?4:-1;if(stage>=0&&native.length<64)native.push({stage_code:stage,at_ms:Math.max(0,clock()-began)});},
  network(command,method,facts={}){if(network.length>=512){dropped++;return;}const row={command_code:STARTUP_COMMANDS.indexOf(command),method_code:['POST','OPTIONS'].indexOf(method),at_ms:Math.max(0,clock()-began)};for(const key of ['request','event_code','cdp_ms','status','error_code','cors_error_code','connection_reused','dns_start_ms','dns_end_ms','connect_start_ms','connect_end_ms','ssl_start_ms','ssl_end_ms','send_start_ms','send_end_ms','headers_start_ms','headers_end_ms'])if(Number.isFinite(facts[key])||typeof facts[key]==='boolean')row[key]=facts[key];network.push(row);},
  snapshot(){return{schema:1,events:[...events],polls,poll_errors:[...pollErrors].map(([error_type_code,count])=>({error_type_code,count})),missing_stage_codes:LAUNCH_STAGES.map((_,code)=>code).filter(code=>!seen.has(code)),requests:requests.map(row=>({...row})),transport:transport.map(row=>({...row})),native:native.map(row=>({...row})),network:network.map(row=>({...row})),dropped};}
 };
}

export function summarizeInstalledControl(trace){
 const percentile=(values,q)=>values.length?[...values].sort((a,b)=>a-b)[Math.max(0,Math.ceil(values.length*q)-1)]:null;
 const stats=values=>({n:values.length,p50:percentile(values,.5),p95:percentile(values,.95),max:values.length?Math.max(...values):null});
 const events=trace.samples,inputs=events.filter(e=>e.stage==='input.down'||e.stage==='input.key'),frames=events.filter(e=>e.stage==='frame');
 const T=percentile(frames.filter(e=>!inputs.length||e.at<inputs[0].at).map(e=>e.duration),.5);
 const feedback=inputs.map((input,index)=>{
  const end=Math.min(input.at+1200,inputs[index+1]?.at??Infinity),range=events.filter(e=>e.at>=input.at&&e.at<end);
  const first=range.find(e=>e.stage==='lens.position'||(e.stage==='selection.commit'||e.stage==='selection.dom'));
  const drawn=first&&range.find(e=>e.stage==='frame'&&e.at>=first.at);
  return drawn?drawn.at-input.at:null;
 }).filter(value=>value!==null);
 const active=frames.filter(frame=>inputs.some(input=>frame.at>=input.at&&frame.at<input.at+1200)).map(e=>e.duration);
 return{baselineFrameMs:T,frames:stats(active),firstFeedbackMs:stats(feedback),gapsOver3T:T?active.filter(value=>value-3*T>1e-6).length:null};
}

export function installedControlActions(trace){
 const percentile=(values,q)=>values.length?[...values].sort((a,b)=>a-b)[Math.max(0,Math.ceil(values.length*q)-1)]:null;
 const stats=values=>({n:values.length,p50:percentile(values,.5),p95:percentile(values,.95),max:values.length?Math.max(...values):null});
 const events=trace.samples,inputs=events.filter(event=>event.stage==='input.down'||event.stage==='input.key');
 return inputs.map((input,index)=>{
  const end=Math.min(inputs[index+1]?.at??Infinity,input.at+1200),range=events.filter(event=>event.at>=input.at&&event.at<end),up=range.find(event=>event.stage==='input.up');
  const reference=input.stage==='input.key'?input.at:up?.at,commit=range.find(event=>(event.stage==='selection.commit'||event.stage==='selection.dom')&&(reference===undefined||event.at>=reference));
  const drawn=commit&&range.find(event=>event.stage==='frame'&&event.at>=commit.at),lens=range.filter(event=>event.stage==='lens.position').map(event=>({x:event.x,at:event.at}));
  const released=up&&[...lens].reverse().find(event=>event.at<=up.at),last=lens.at(-1),after=up?lens.filter(event=>event.at>=up.at).map(event=>event.x):[];
  const backtrack=released&&last&&after.length?last.x>=released.x?Math.max(0,released.x-Math.min(...after)):Math.max(0,Math.max(...after)-released.x):null;
  return{input:input.request,inputType:input.stage,phase:index===0?'first-interaction':'repeat',confirmationMs:reference!==undefined&&commit?commit.at-reference:null,confirmedFrameMs:reference!==undefined&&drawn?drawn.at-reference:null,backtrackPx:backtrack,frames:stats(range.filter(event=>event.stage==='frame').map(event=>event.duration)),resizes:range.filter(event=>event.stage==='control.resize').length,mounts:range.filter(event=>event.stage==='control.mount').length,unmounts:range.filter(event=>event.stage==='control.unmount').length};
 });
}
