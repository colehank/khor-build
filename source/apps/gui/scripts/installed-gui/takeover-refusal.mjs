// Evaluate inside the owned installed page. No rejection text, stack, response
// body, session id or token crosses the browser boundary; only fixed numbers.
// HTTP window transport returns a JSON string with status 400 for business Err.
export async function inspectTakeoverRefusal({home,agent,native_id,token,timeout=60_000}){
 const result={transportCode:0,status:0,outcomeCode:7,reasonCode:0,errorKindCode:0,diagnosticCode:0,wrapperCode:0};
 const reason=value=>{
  if(typeof value!=='string')return 0;
  const text=value.trim();
  if(text==='The source cannot confirm a writable import')return 1;
  const reasons=['stale','directory_unknown','directory_unavailable','running_elsewhere','restore_unsupported','owner_unknown','auth_required','identity_conflict','already_managed','action_changed'];
  const prefix='Session import is unavailable: ';
  if(!text.startsWith(prefix))return 0;
  const index=reasons.indexOf(text.slice(prefix.length));return index<0?0:index+2;
 };
 const errorKind=value=>value?.name==='AbortError'?1:value?.name==='TimeoutError'?2:value?.name==='TypeError'?3:value instanceof Error?4:typeof value==='string'?5:6;
 // Attribution only. None of these operational/input failures is admitted as
 // the expected policy refusal. The public literals come from c8eb48571f's
 // admission/discovery/routing code, never from arbitrary adapter stderr.
 const diagnose=value=>{
  if(typeof value!=='string')return;
  const literals=['Invalid session import action','This import action is already in progress','Import token was used for another action',
   'Previous import result is uncertain. Refresh the session list before retrying.','Refresh this source before importing a session',
   'Refresh the source after restoring its working directory','This session is archived, already managed, or no longer listed',
   'The recorded session directory is unavailable','The previous read-only session disappeared','This source is already refreshing its catalog',
   'The agent configuration changed during discovery','ACP import snapshot exceeds its byte budget','Import request exceeds its metadata budget',
   'Unexpected session import response','Import reply names another source home','The agent launcher is unavailable on the execution machine',
   'The agent did not finish listing within 28 seconds','Sign in to the agent on the execution machine and refresh',
   'The agent requires a different ACP protocol version','The agent refused or disconnected during the history request',
   'This session connection is already changing','The installed Khor adapter does not match this release'];
  let text=value.trim();
  for(let depth=0;depth<3;depth++){
   const index=literals.indexOf(text);if(index>=0){result.diagnosticCode=index+1;return;}
   const known=reason(text);if(known){result.diagnosticCode=100+known;return;}
   if(text.startsWith('read-generation-changed: ')){result.diagnosticCode=90;return;}
   if(text.startsWith('read-authority-denied: ')){result.diagnosticCode=91;return;}
   if(text.startsWith('Error: ')){result.wrapperCode|=2;text=text.slice(7).trim();continue;}
   try{const decoded=JSON.parse(text);if(typeof decoded==='string'&&decoded!==text){result.wrapperCode|=1;text=decoded.trim();continue;}}catch{/* A non-JSON operational message remains unknown. */}
   return;
  }
 };
 if(![home,agent,native_id,token].every(value=>typeof value==='string'&&value.length>0)||!Number.isFinite(timeout)||timeout<1)throw Error('invalid isolated refusal probe arguments');
 const args={home,action:{kind:'apply',agent,native_id,intent:'import',token}};
 const bridge=window.__KHOR_WINDOW_TRANSPORT__;
 if(bridge){
  result.transportCode=1;
  try{const url=new URL(bridge.url);if(url.protocol!=='http:'||url.hostname!=='127.0.0.1')return result;}catch{return result;}
  let reply;
  try{reply=await fetch(bridge.url+'/session_import',{method:'POST',headers:{'content-type':'application/json','X-Khor-Window-Token':bridge.token},body:JSON.stringify(args),signal:AbortSignal.timeout(timeout)});}
  catch(error){result.outcomeCode=3;result.errorKindCode=errorKind(error);return result;}
  result.status=reply.status;
  if(reply.ok){result.outcomeCode=2;return result;}
  if(reply.status!==400){result.outcomeCode=6;return result;}
  let value;try{value=await reply.json();}catch(error){result.outcomeCode=5;result.errorKindCode=errorKind(error);return result;}
  if(typeof value!=='string'){result.outcomeCode=5;return result;}
  result.reasonCode=reason(value);result.outcomeCode=result.reasonCode?1:4;if(!result.reasonCode)diagnose(value);return result;
 }
 if(window.__TAURI_INTERNALS__?.invoke){
  result.transportCode=2;
  try{await window.__TAURI_INTERNALS__.invoke('session_import',args);result.outcomeCode=2;}
  catch(error){
   result.errorKindCode=errorKind(error);
   if(result.errorKindCode<=3){result.outcomeCode=3;return result;}
   const value=error instanceof Error?error.message:error;result.reasonCode=reason(value);result.outcomeCode=result.reasonCode?1:4;if(!result.reasonCode)diagnose(value);
  }
 }
 return result;
}
