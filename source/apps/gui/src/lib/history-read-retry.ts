/** Only idempotent reads use this policy. Cancellation and source/auth failures
 * are terminal; a short transport/storage interruption gets one fresh lease. */
export function retryableHistoryRead(error:unknown):boolean {
  const value=error as {name?:string;message?:string;cause?:{name?:string};status?:number}|null;
  if(value?.name==='AbortError'||value?.status===401||value?.status===403)return false;
  if(value?.status===429||value?.status===503||value?.cause?.name==='TimeoutError'||value?.cause?.name==='TypeError')return true;
  if(value?.name==='TimeoutError'||value?.name==='BackendUnavailable')return true;
  return /document transfer state busy|temporar(?:y|ily)|timed? out|timeout|network error|failed to fetch|connection reset/i.test(value?.message??'');
}
export async function readHistoryWithRetry<T>(read:()=>Promise<T>,signal:AbortSignal,wait=(ms:number)=>new Promise<void>(resolve=>{
  const finish=()=>{clearTimeout(timer);signal.removeEventListener('abort',finish);resolve();};
  const timer=setTimeout(finish,ms);signal.addEventListener('abort',finish,{once:true});
})):Promise<T|null>{
  for(let attempt=0;;attempt++){
    if(signal.aborted)return null;
    try{return await read();}
    catch(error){
      if(signal.aborted)return null;
      if(attempt||!retryableHistoryRead(error))throw error;
      await wait(120);
    }
  }
}

/** Authority changes retire the entire reader, unlike a transient missing page. */
export function historyReadAuthorityChanged(error:unknown):boolean{
 const value=error as {name?:string;message?:string;status?:number}|null;
 return value?.name==='BackendReadChanged'||value?.status===401||value?.status===403||!!value?.message?.startsWith('read-generation-changed: ');
}
