// Fixed diagnostic vocabulary; never export Playwright messages or DOM text.
const sources=new Set(['performance.mjs','glisse-exercise.mjs','navigation.mjs','glisse-driver.mjs','glisse-comparison.mjs','sampler.mjs','metrics.mjs']);
export function controlFailure(error,stageCode,iteration=-1){
 const locations=[];
 for(const line of String(error?.stack??'').split('\n')){
  const match=line.match(/installed-gui[/\\]([a-z-]+\.mjs):(\d+):(\d+)/);
  if(match&&sources.has(match[1]))locations.push({source:match[1],line:Number(match[2]),column:Number(match[3])});
  if(locations.length===6)break;
 }
 const kindCode=error?.name==='TimeoutError'?1:error?.code==='ERR_ASSERTION'?2:error?.code==='ERR_INSTALLED_CONTROL_NUMERIC'?3:error?.name==='BackendUnavailable'?4:
  /strict mode violation/.test(error?.message)?5:/execution context was destroyed/i.test(error?.message)?6:
  /target .*closed/i.test(error?.message)?7:/not attached to the DOM/i.test(error?.message)?8:0;
 return{stageCode,kindCode,iteration,locations};
}
export function controlNumericVerdict(metrics,repetitions=30,T=metrics?.baselineFrameMs){
 // One nanosecond in ms tolerates only cancellation in floating arithmetic;
 // it does not excuse a measurable callback/frame delay.
 const within=(value,limit)=>Number.isFinite(value)&&value-limit<=1e-6;
 const baseline=Number.isFinite(T)&&T>0;
 const gates={baseline,frames:(metrics?.frames?.n??0)>0,
  frameP95:baseline&&within(metrics?.frames?.p95,T*1.5),
  frameMax:baseline&&within(metrics?.frames?.max,T*3),
  feedbackCount:(metrics?.firstFeedbackMs?.n??0)>=repetitions,
  feedbackP95:baseline&&within(metrics?.firstFeedbackMs?.p95,T*2)};
 return{passed:Object.values(gates).every(Boolean),gates,failedCodes:Object.values(gates).flatMap((pass,index)=>pass?[]:[index+1])};
}
export function controlNumericError(){const error=new Error('installed control numeric gates failed');error.code='ERR_INSTALLED_CONTROL_NUMERIC';return error;}
