// Source/protocol regression only: no fake installed or performance pass.
import assert from 'node:assert/strict';
import {EventEmitter} from 'node:events';
import {installedReadingPlans,installedMissingPlan,installedReadingTurn} from './installed-gui/reading-matrix.mjs';
import {FreshHistoryWindowFault,missingFailure,missingReadingMetrics,waitForMissingDemand} from './installed-gui/missing.mjs';
const baseline=installedReadingPlans({performance:true});
assert.deepEqual(baseline.map(row=>[row.shape,row.turns,row.turnBytes]),[['short',16,384],['long',256,73728],['tools',24,768]]);
assert.equal(installedReadingPlans().length,12);
const plan=installedMissingPlan(),special=installedReadingPlans({performance:true,missing:true});
assert.deepEqual(special.map(row=>row.shape),['short','missing']);assert.deepEqual(installedReadingPlans({performance:true}),baseline);
assert.equal(plan.scanBytes,256*1024);assert.equal(plan.inlineRecordBytes,64*1024);assert.equal(plan.eventLimit,128);
assert.equal(plan.targetWindows,plan.repetitions*plan.caseCount);
assert.equal(plan.windowAllowance,plan.targetWindows+plan.initialAllowance+plan.prefetchAllowance+plan.cancelAllowance);
assert(plan.sourceWindowLowerBound>=plan.windowAllowance+32);
assert(special[1].turns*special[1].turnBytes>=plan.sourceBytesLowerBound);
const records=installedReadingTurn({provider:'codex',shape:'missing'},'/owned',0,special[1].turnBytes);
assert(records.every(row=>Buffer.byteLength(JSON.stringify(row)+'\n')<plan.inlineRecordBytes));
assert(Buffer.byteLength(records[1].payload.message)>=4096);
const origin='http://127.0.0.1:23456',token='owned-unit',id='fixture',seen=new Set(),salt=Buffer.alloc(16,1);
class Session extends EventEmitter{
 calls=[];
 async send(method,args={}){this.calls.push({method,args});if(method==='Fetch.continueRequest')this.emit('Network.loadingFinished',{requestId:args.requestId.replace('fetch','network')});return{};}
}
const event=(n,cursor)=>({requestId:'fetch'+n,networkId:'network'+n,request:{url:origin+'/history_page',method:'POST',headers:{'X-Khor-Window-Token':token},
 postData:JSON.stringify({id,binding:'secret-binding',cursor,newer:false,requestKey:'secret-lease'})}});
const session=new Session(),gate=new FreshHistoryWindowFault(session,{origin,token,id,kind:'cancel-held'},seen,salt);await gate.start();
gate.enter();await gate.pause(event(1,'first-private-window'));assert(gate.held);assert.equal(seen.size,1);
const firstHash=gate.episode.windowHashBytes;assert.equal(firstHash.length,32);
gate.episode.cancelCommands=1;await gate.leave();gate.applied();
gate.enter();await gate.pause(event(2,'first-private-window'));
assert(!gate.held,'old cursor must be forwarded instead of counted as another missing round');assert.equal(gate.episode.observed,0);assert.equal(gate.knownWindowsPassed,1);
await gate.pause(event(3,'second-private-window'));assert(gate.held);assert.equal(seen.size,2);assert.notDeepEqual(gate.episode.windowHashBytes,firstHash);
gate.episode.cancelCommands=1;await gate.leave();const facts=gate.applied();assert.equal(facts.uniqueWindowOrdinal,2);assert.equal(facts.newWindow,true);
assert(!JSON.stringify(facts).includes('private'));assert(!JSON.stringify(facts).includes('secret'));await gate.close();
const error=Error('private-body');error.name='AssertionError';error.stack='private-body\n at /private/user/apps/gui/scripts/installed-gui/missing.mjs:42:7\n at C:\\private\\reading-metrics.mjs:11:3';
assert.deepEqual(missingFailure(error),{kindCode:1,locations:[{fileCode:1,line:42,column:7},{fileCode:4,line:11,column:3}]});
assert(!JSON.stringify(missingFailure(error)).includes('private'));
const sanitized=missingReadingMetrics({metrics:{baselineFrameMs:16,gapsOver3T:0,frames:{n:2,p95:16,secret:'private'},rounds:[{iteration:0,readingInputs:'private',cache:{hits:1,secret:'private'},frames:{n:2,max:16}}]},rounds:[{iteration:0,facts:{anchorPresent:true,loadedRows:2,secret:'private'}}]});
assert.equal(sanitized.baselineFrameMs,16);assert(!('readingInputs'in sanitized.rounds[0]));assert(!JSON.stringify(sanitized).includes('private'));
const stages={'history.project':{n:3,p50:1,p95:5,max:8,secret:'private'},'page.merge':{n:1,max:'private'},
 'history.viewport':{n:2,max:0.1},longtask:{n:1,max:75},private:{n:3}};
const projected=missingReadingMetrics({metrics:{rounds:[{stages}]}}).rounds[0].stages;
assert.deepEqual(projected,{'history.project':{n:3,p50:1,p95:5,max:8},'page.merge':{n:1},
 'history.viewport':{n:2,max:0.1},longtask:{n:1,max:75}});
assert.deepEqual(sanitized.rounds[0].stages,{});
// A real window may first be speculative. Holding it is insufficient: the
// driver must continue its input until production declares foreground busy.
let wheels=0,lastSample;const deltas=[];
const demand=await waitForMissingDemand({locator:()=>({first:()=>({evaluate:async()=>({busy:wheels>=2,olderWaiting:wheels>=2,scrollTop:wheels===0?52000:100,loadedRows:12})})}),
 mouse:{wheel:async(_x,y)=>{assert(y<0);deltas.push(y);wheels++;}}},{held:true},480,facts=>{lastSample=facts;});
assert.deepEqual(lastSample,demand);
assert.deepEqual(deltas,[-7680,-480]);
assert.equal(wheels,2);assert.equal(demand.busy,true);assert.equal(demand.neededInputs,2);
await assert.rejects(waitForMissingDemand({locator:()=>({first:()=>({})})},{held:false},480),/ended before/);
console.log('PASS missing plan isolation/budget/inline shape, new actual cursor per round, fixed failure locations and numeric metrics');
