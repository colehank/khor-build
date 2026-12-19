// Numeric progress and real wall-clock deadlines. Never exports exception text.
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {controlFailure} from './control-result.mjs';
export async function glisseStages(out){
 const started=performance.now(),abort=new AbortController(),failures=new WeakMap();let current=null,firstFailure=null,lastFailure=null,lastWrite=-Infinity,pending=Promise.resolve(),failedWrite,heartbeat;
 const snapshot=()=>({schema:1,current,firstFailure,lastFailure,elapsedMs:performance.now()-started});
 const flush=()=>{const value=JSON.stringify(snapshot());pending=pending.then(()=>writeFile(join(out,'glisse-progress.json'),value)).catch(error=>{failedWrite??=error});return pending};
 const mark=(stageCode,caseCode,groupCode,iteration)=>{
  current={stageCode,caseCode,groupCode,iteration,stateCode:1,beganMs:performance.now()-started};
  if(performance.now()-lastWrite>=1000){lastWrite=performance.now();void flush();}
  else if(!heartbeat){heartbeat=setTimeout(()=>{heartbeat=undefined;lastWrite=performance.now();void flush();},1000-(performance.now()-lastWrite));heartbeat.unref();}
 };
 await flush();
 return{get aborted(){return abort.signal.aborted},async run(stageCode,work,{caseCode=0,groupCode=0,iteration=-1,timeoutMs=30_000,cleanup=false}={}){
  if(!cleanup)abort.signal.throwIfAborted();mark(stageCode,caseCode,groupCode,iteration);const phase=current;let timer;
  try{
   const value=await Promise.race([Promise.resolve().then(()=>work(abort.signal)),new Promise((_,reject)=>{timer=setTimeout(()=>{
    const error=Object.assign(Error('Glisse stage deadline exceeded'),{name:'TimeoutError',code:'ERR_GLISSE_STAGE_TIMEOUT'});abort.abort(error);reject(error);
   },timeoutMs)})]);phase.stateCode=2;phase.durationMs=performance.now()-started-phase.beganMs;return value;
  }catch(error){phase.stateCode=3;phase.durationMs=performance.now()-started-phase.beganMs;const facts={...phase,...controlFailure(error,stageCode,iteration)};if(error&&typeof error==='object'&&!failures.has(error))failures.set(error,facts);firstFailure??=facts;lastFailure=facts;await flush();throw error;}
  finally{clearTimeout(timer);}
 },failure:error=>failures.get(error)??controlFailure(error,0),async flush(){clearTimeout(heartbeat);heartbeat=undefined;await flush();if(failedWrite)throw failedWrite;},snapshot};
}
