// Installed-only H2 driver. Exact owned HTTP windows, untouched backend bodies,
// unique missing windows across all rounds, original reading release gates.
import assert from 'node:assert/strict';
import {createHash,randomBytes} from 'node:crypto';
import {writeFile,readFile,mkdir} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {HistoryWindowFault} from './history-window-fault.mjs';
import {installedPage,assertIsolatedHome} from './sampler.mjs';
import {checkInstalledReadingPath,selectVisibleReadingWord} from './reading-performance.mjs';
import {openRow} from './reading-matrix.mjs';
import {windowsNativeTargetVerifier} from './glisse-windows-native.mjs';

const kinds=['weak-network','single-read-failure','persistent-read-failure','cancel-held'];
const files=['missing','history-window-fault','reading-performance','reading-metrics','reading-matrix','glisse-windows-native'];
const proofs=['request','app-process','listen-port','browser-process','parent-chain','profile','display-type','window','display-rate','facts','ownership','spawn','stdin','process','protocol','complete'];
const proofKinds=['ok','operation','permission','command-unavailable','missing-value','type-unavailable','compile','argument','not-found','resource','timeout','parse','exit','invalid-reply','ownership'];
const fingerprint=body=>JSON.stringify([body.id,body.binding,body.cursor,body.newer]);
export function missingFailure(error){
 const locations=[];
 for(const match of String(error?.stack??'').matchAll(/(?:^|[/\\])([\w-]+)\.mjs:(\d+):(\d+)/g)){
  const fileCode=files.indexOf(match[1])+1;if(fileCode&&locations.length<12)locations.push({fileCode,line:Number(match[2]),column:Number(match[3])});
 }
 return{kindCode:error?.name==='TimeoutError'||/timed out/.test(String(error?.message))?2:error?.name==='AssertionError'?1:error?.name==='AbortError'?3:4,locations};
}
export class FreshHistoryWindowFault extends HistoryWindowFault{
 constructor(session,options,seen,salt){super(session,options);this.seen=seen;this.salt=salt;this.knownWindowsPassed=0;}
 async pause(event){
  const episode=this.episode,body=this.auth(event.request,'/history_page')?this.body(event.request):null;
  // Reopening after cancellation may revisit an old, never-admitted page.
  // Forward it untouched and keep reading until a genuinely NEW missing page.
  if(episode?.active&&!episode.window&&body?.id===this.id&&body.newer===false&&typeof body.binding==='string'&&typeof body.cursor==='string'&&this.seen.has(fingerprint(body))){
   this.knownWindowsPassed++;await this.send('Fetch.continueRequest',{requestId:event.requestId});return;
  }
  await super.pause(event);
  if(episode?.window&&!episode.claimed&&this.held){
   const value=fingerprint(episode.window);assert(!this.seen.has(value),'a missing window was reused');this.seen.add(value);episode.claimed=true;
   episode.windowHashBytes=[...createHash('sha256').update(this.salt).update(value).digest()];episode.windowOrdinal=this.seen.size;
  }
 }
 applied(){
  assert(this.episode?.claimed,'no unique actual missing window');
  return{...super.applied(),newWindow:true,uniqueWindowOrdinal:this.episode.windowOrdinal,windowHashBytes:this.episode.windowHashBytes,knownWindowsPassed:this.knownWindowsPassed};
 }
}
const frame=page=>page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
const pick=(value,keys)=>Object.fromEntries(keys.filter(key=>Number.isFinite(value?.[key])||typeof value?.[key]==='boolean'||value?.[key]===null).map(key=>[key,value[key]]));
function numericStats(value){return value?Object.fromEntries(['n','p50','p95','max'].filter(key=>Number.isFinite(value[key])||value[key]===null).map(key=>[key,value[key]])):null;}
export function missingReadingMetrics(value){
 const metrics=value?.metrics;if(!metrics)return null;
 return{...pick(metrics,['baselineFrameMs','gapsOver3T']),frames:numericStats(metrics.frames),durationMs:numericStats(metrics.durationMs),
  rounds:metrics.rounds.map(row=>({...pick(row,['iteration','durationMs','gapsOver3T','readingInputs','scrollEvents','resets','transportFailures','httpHistoryContentLengthBytes','mergedEncodedBytes','jsonCodeUnits']),
   stages:Object.fromEntries(['history.project','page.merge','history.viewport','longtask']
    .filter(stage=>row.stages?.[stage]).map(stage=>[stage,numericStats(row.stages[stage])])),
   frames:numericStats(row.frames),cache:pick(row.cache,['hits','misses','evictions','observed','maxBytes','maxKeys'])})),
  facts:(value.rounds??[]).map(row=>({...pick(row,['iteration']),...pick(row.facts,['anchorPresent','anchorDelta','fixedDimensions','selectionPreserved','selectionCurrentEmpty','bodyClears','manualRetries','misplacedReadControls','loadedRows'])})),
 };
}
export async function waitForMissingDemand(page,gate,step,observe){
 const view=page.locator('[data-chat-scroll]:visible').first();
 for(let inputs=0;inputs<=30;inputs++){
  assert(gate.held,'the paused window ended before foreground demand');
  const facts=await view.evaluate(node=>({busy:node.querySelector('[data-chat-column]')?.getAttribute('aria-busy')==='true',
   olderWaiting:!!node.querySelector('[data-history-edge-loading="older"]'),scrollTop:node.scrollTop,
   scrollHeight:node.scrollHeight,clientHeight:node.clientHeight,
   loadedRows:node.querySelectorAll('[data-history-row][data-history-entry]').length}));
  observe?.({...facts,neededInputs:inputs});
  if(facts.busy)return{...facts,neededInputs:inputs};
  assert(inputs<30,'the actual missing page was never demanded by the foreground reader');
  // A paused ahead-of-demand prefetch alone must not be mistaken for a
  // blocked reader. Continue REAL upward input until ordinary paging joins it.
  // A speculative window can still have many screens of loaded rows in
  // front of it. Bound each real input and remeasure after virtualization.
  const travel=Math.max(step,Math.min(16*step,Math.ceil(facts.scrollTop)));
  await page.mouse.wheel(0,-travel);await delay(100);
 }
}
async function prepareGate(page,{manifest,build,source,verify,kind,seen,salt}){
 await installedPage(page,build);await assertIsolatedHome(page,manifest.homeId);await verify(page);
 const transport=await page.evaluate(()=>window.__KHOR_WINDOW_TRANSPORT__?{...window.__KHOR_WINDOW_TRANSPORT__}:null);
 if(!transport)return{supported:false,reasonCode:1};
 assert(typeof transport.token==='string'&&transport.token.length>0);
 let session;try{session=await page.context().newCDPSession(page);}catch{return{supported:false,reasonCode:2};}
 const gate=new FreshHistoryWindowFault(session,{origin:transport.url,token:transport.token,id:source.legacyId,kind,delayMs:750},seen,salt);
 try{await gate.start();await verify(page);}catch(error){await gate.close().catch(()=>{});await session.detach().catch(()=>{});throw error;}
 return{supported:true,gate,close:async()=>{try{await gate.close();await verify(page);}finally{await session.detach();}}};
}

export async function checkInstalledMissing(page,{manifest,out,build,native}){
 const source=manifest?.sources?.find(row=>row.shape==='missing'&&row.provider==='codex'&&row.role==='legacy');
 const destination=manifest?.sources?.find(row=>row.shape==='short'&&row.provider==='codex'&&row.role==='legacy');
 await mkdir(out,{recursive:true});
 const report={schema:1,plannedCases:4,repetitions:30,completedCases:0,passedCases:0,passed:false,nativeVerified:false,uniqueWindows:0,cases:[],proofEvents:[],failure:null,
  fixturePlan:pick(manifest?.missingPlan,['scanBytes','inlineRecordBytes','eventLimit','repetitions','caseCount','targetWindows','initialAllowance','prefetchAllowance','cancelAllowance','windowAllowance','sourceBytesLowerBound','sourceWindowLowerBound'])};
 const save=()=>writeFile(join(out,'missing.json'),JSON.stringify(report));
 const seen=new Set(),salt=randomBytes(16);let verifier,firstError,globalStage=1;
 const recordProof=diagnostic=>{
  const row={ok:diagnostic.ok===true,stageCode:proofs.indexOf(diagnostic.stage)+1,kindCode:proofKinds.indexOf(diagnostic.kind)+1};
  for(const key of ['exitCode','signalCode','timedOut','stdinFailed','stdoutBytes','stderrBytes','durationMs','categoryCode','hresult','checkCode'])if(Number.isFinite(diagnostic[key])||typeof diagnostic[key]==='boolean'||diagnostic[key]===null)row[key]=diagnostic[key];
  if(report.proofEvents.length<512)report.proofEvents.push(row);
 };
 try{
  assert(manifest?.legacyPrepared&&manifest.homeId);
  assert(manifest.missingPlan?.sourceWindowLowerBound>=320&&source?.legacyId&&source.decodedBytes>=manifest.missingPlan.sourceBytesLowerBound&&destination?.legacyId&&source.legacyId!==destination.legacyId);
  globalStage=2;
  verifier=await windowsNativeTargetVerifier(page,{...native,onDiagnostic:recordProof});
  const proof=await verifier.verify(page);report.nativeVerified=true;report.targetProofBytes=[...Buffer.from(proof.targetProof,'hex')];report.refreshHz=proof.refreshHz;await save();
  globalStage=3;for(const [index,kind]of kinds.entries()){
   const caseCode=index+1,name='h2-'+(kind==='cancel-held'?'switch-cancellation':kind);
   const row={caseCode,statusCode:1,stageCode:1,iteration:0,completedRounds:0,uniqueWindows:0,knownWindowsPassed:0,conditions:[],demands:[],gate:null,metrics:null,failure:null};report.cases.push(row);await save();
   let installed,error,phaseError;
   const protect=work=>async(...args)=>{try{return await work(...args);}catch(failure){phaseError??={error:failure,stageCode:row.stageCode};throw failure;}};
   const stage=async code=>{
    row.stageCode=code;report.uniqueWindows=seen.size;
    const episode=installed?.gate.episode;
    await writeFile(join(out,'missing-progress.json'),JSON.stringify({schema:1,caseCode,stageCode:code,iteration:row.iteration,completedRounds:row.completedRounds,uniqueWindows:seen.size,
     gate:episode?{observedRequests:episode.observed,failedRequests:episode.failed,delayedRequests:episode.delayed,successfulResponses:episode.succeeded,pendingRequests:episode.pending,
      cancelCommands:episode.cancelCommands,cancelledRequests:episode.cancelled,failureCode:episode.failure,knownWindowsPassed:installed.gate.knownWindowsPassed}:null,
     failure:row.failure}));
   };
   const verifyDestination=async()=>{
    const view=page.locator('[data-chat-scroll]:visible').first();
    await view.getByText('RC44 short paragraph '+(destination.turns-1)+'.',{exact:false}).first().waitFor();
    assert.equal(await view.getByText('RC44 missing paragraph ',{exact:false}).count(),0,'old source appeared in destination');
   };
   try{
    await stage(2);installed=await prepareGate(page,{manifest,build,source,verify:verifier.verify,kind,seen,salt});
    if(!installed.supported){row.statusCode=4;row.reasonCode=installed.reasonCode;continue;}
    const {gate}=installed;
    await checkInstalledReadingPath(page,{build,out,isolatedHomeId:manifest.homeId,name,kind:kind==='cancel-held'?'switch-cancellation':kind,repetitions:30,
     requireSelection:true,automaticRecovery:true,...(kind==='cancel-held'?{anchorPolicy:'movement',bodyPolicy:'replace',selectionPolicy:'clear'}:{}),
     open:protect(async(page,{iteration})=>{
      row.iteration=iteration;await stage(3);
      if(iteration===0||kind==='cancel-held')await openRow(page,source,source.legacyId);
      await page.locator('[data-chat-scroll]:visible [data-history-row][data-history-entry]').first().waitFor();
      await page.locator('[data-chat-scroll]:visible').first().getByText('RC44 missing paragraph ',{exact:false}).first().waitFor();
     }),
     condition:{enter:protect(async()=>{await stage(4);gate.enter();}),leave:protect(async()=>{await stage(8);await gate.leave();}),applied:protect(async()=>{
      await stage(11);const condition={...gate.applied(),demandVerified:row.demands.at(-1)?.busy===true};assert(condition.demandVerified);row.conditions.push(condition);row.uniqueWindows++;row.knownWindowsPassed=gate.knownWindowsPassed;return condition;
     })},
     exercise:protect(async(page,context)=>{
      await stage(5);const view=page.locator('[data-chat-scroll]:visible').first();await view.hover();
      const step=await view.evaluate(node=>Math.max(480,node.clientHeight*2));
      for(let attempt=0;attempt<120&&!gate.held;attempt++){await page.mouse.wheel(0,-step);await delay(100);}
      await gate.waitForHeld();await stage(6);
      // Keep the last real viewport sample even on a rejected demand.
      const demand={iteration:row.iteration};
      row.demands.push(demand);
      await waitForMissingDemand(page,gate,step,facts=>Object.assign(demand,facts));
      await frame(page);await selectVisibleReadingWord(page);await context.checkpoint();
      await stage(7);await gate.releaseFault();
      if(kind==='weak-network')await gate.waitForRecovery();
      else if(kind==='single-read-failure')await gate.waitForFailures(1);
      else if(kind==='persistent-read-failure'){
       await gate.waitForFailures(3);
       await page.locator('[data-history-boundary="older"] [role="alert"]').filter({visible:true}).waitFor();
      }
      else{
       await stage(10);await openRow(page,destination,destination.legacyId);await verifyDestination();
       await gate.waitFor(()=>gate.episode.cancelCommands>0||gate.episode.cancelled>0);
       await gate.leave();await gate.waitFor(()=>gate.episode.pending===0);await frame(page);await verifyDestination();
      }
      await frame(page);
     }),
     settle:protect(async(page,{phase})=>{
      if(phase==='after-exercise'){await stage(9);if(kind!=='cancel-held')await gate.waitForRecovery();else await verifyDestination();}
      await frame(page);
     }),
     verify:protect(async()=>{if(kind==='cancel-held')await verifyDestination();row.completedRounds++;await stage(12);}),
    });
    assert.equal(row.uniqueWindows,30);row.statusCode=2;
   }catch(failure){error=phaseError?.error??failure;firstError??=error;row.statusCode=3;row.stageCode=phaseError?.stageCode??row.stageCode;row.failure=missingFailure(error);if(error!==failure)row.secondaryFailure=missingFailure(failure);row.gate=installed?.gate.snapshot()??null;await stage(row.stageCode);}
   finally{
    row.gate??=installed?.gate.snapshot()??null;
    if(installed?.supported)try{await installed.close();}catch(failure){if(!error){firstError??=failure;row.statusCode=3;row.stageCode=13;row.failure=missingFailure(failure);}}
    try{row.metrics=missingReadingMetrics(JSON.parse(await readFile(join(out,name+'-result.json'),'utf8')));}catch{/* Preserve stage evidence even before any result exists. */}
    report.uniqueWindows=seen.size;report.completedCases=report.cases.filter(row=>row.statusCode!==1).length;report.passedCases=report.cases.filter(row=>row.statusCode===2).length;await save();
   }
  }
  globalStage=4;report.passed=report.cases.length===4&&report.cases.every(row=>row.statusCode===2&&row.completedRounds===30&&row.uniqueWindows===30);
  if(!report.passed)throw firstError??Error('installed missing-window case blocked or failed');
 }catch(error){firstError??=error;report.failure={stageCode:globalStage,...missingFailure(error)};await save().catch(()=>{});throw error;}
 finally{
  try{if(verifier)await verifier.close();}catch(error){if(!firstError){report.passed=false;report.failure={stageCode:5,...missingFailure(error)};await save().catch(()=>{});throw error;}}
  await save().catch(error=>{if(!firstError)throw error;});
 }
 return report;
}
