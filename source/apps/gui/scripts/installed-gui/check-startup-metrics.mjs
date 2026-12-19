// Pure synthetic timing and gate regressions. No browser or product process.
import assert from 'node:assert/strict';
import {EventEmitter} from 'node:events';
import {createLaunchTimeline} from './metrics.mjs';
import {assessReadStability} from './stability-metrics.mjs';
import {observeLaunchRequests,observeStartupNetwork} from './read-stability.mjs';
let now=100;const timeline=createLaunchTimeline(()=>now);
timeline.mark('spawn_requested');now=105;timeline.mark('spawn_returned');timeline.mark('spawn_returned');
timeline.poll({name:'TypeError',message:'private URL token'});
const page=new EventEmitter(),dispose=observeLaunchRequests(page,timeline);
const req={method:()=> 'POST',url:()=> 'http://127.0.0.1:123/api/sessions?private-token=secret'};
page.emit('request',req);now=110;page.emit('response',{request:()=>req,status:()=>200});page.emit('requestfinished',req);dispose();
const report=timeline.snapshot();
assert.equal(report.events.length,5);assert.equal(report.events[1].at_ms,5);
assert(report.missing_stage_codes.includes(10));assert(!JSON.stringify(report).includes('private'));
assert.equal(page.listenerCount('request'),0);
const privateRequest=timeline.begin('private-command-token');timeline.finish(privateRequest,{status:503,failed:true});
timeline.transport('lock_state');
assert.equal(timeline.snapshot().requests.at(-1).command_code,-1);
assert.equal(timeline.snapshot().transport.at(-1).command_code,0);
const immutable=timeline.snapshot();timeline.finish(privateRequest,{status:200});
assert.equal(immutable.requests.at(-1).status,503);
assert(!JSON.stringify(timeline.snapshot()).includes('private'));
const readings=[],renderSamples=[];
for(const phase of ['single_30m','double_sync_same_phase','double_sync_offset_1s'])for(const window of phase==='single_30m'?['native']:['native','web'])for(let i=0;i<100;i++){
 readings.push({phase,window,ok:true,duration:50,at:i});renderSamples.push({phase,window,duration:70});
}
const events=['navigation_depart','navigation_return','lock_held','lock_released'].map(operation=>({operation,at:0}));
const assess=launchMs=>assessReadStability({readings,renderSamples,events,launchMs,seconds:1800,faults:[]});
assert.equal(assess(2000).passed,true);assert.equal(assess(2000.01).passed,false);
assert.equal(assess(2000.01).reasonCounts[1].count,1);
const short=assessReadStability({readings:[],renderSamples:[],events:[],launchMs:11684,seconds:60,faults:[{kind:'page'},{kind:'page'}]});
assert.equal(short.reasonCounts[0].count,1);assert.equal(short.reasonCounts[12].count,2);
assert.equal(short.failureReasons.filter(row=>row.code===3).length,5);
console.log('Startup timelines, 2s gate and numeric failure reasons passed; no app launched');

// Native lines are matched to a closed enum; raw revision/path text is discarded.
timeline.native('khor app ui: private-revision');
timeline.native('khor app: building the Windows main window');
timeline.native('khor app: Windows main window created');
timeline.native('khor app: main WebView2 navigation Started');
timeline.native('khor app: main WebView2 navigation Finished');
timeline.native('private path is ignored');
assert.deepEqual(timeline.snapshot().native.map(row=>row.stage_code),[0,1,2,3,4]);
const session=new EventEmitter();let detached=false;
session.send=async method=>assert.equal(method,'Network.enable');session.detach=async()=>{detached=true;};
const stopNetwork=await observeStartupNetwork({context:()=>({newCDPSession:async()=>session})},timeline);
session.emit('Network.requestWillBeSent',{requestId:'private-cdp-id',timestamp:10,request:{url:'http://127.0.0.1:999/api/lock_state?private=token',method:'OPTIONS'}});
session.emit('Network.responseReceived',{requestId:'private-cdp-id',timestamp:10.05,response:{status:204,connectionReused:false,timing:{dnsStart:-1,sendStart:1,sendEnd:2,receiveHeadersStart:40,receiveHeadersEnd:41,private:'secret'}}});
session.emit('Network.loadingFinished',{requestId:'private-cdp-id',timestamp:10.06});
session.emit('Network.requestWillBeSent',{requestId:'other-private-id',timestamp:11,request:{url:'http://127.0.0.1:999/api/lock_state',method:'POST'}});
session.emit('Network.loadingFailed',{requestId:'other-private-id',timestamp:16,errorText:'net::ERR_ABORTED private-secret',corsErrorStatus:{corsError:'private'}});
session.emit('Network.requestWillBeSent',{requestId:'private-external',timestamp:17,request:{url:'https://private.example/api/sessions',method:'POST'}});
await stopNetwork();
const network=timeline.snapshot().network;
assert.deepEqual(network.map(row=>row.event_code),[4,0,1,2,0,3,5]);
assert.equal(network[1].method_code,1);assert.equal(network[2].status,204);
assert.equal(network[2].headers_start_ms,40);assert.equal(network[4].method_code,0);
assert.equal(network[5].error_code,1);assert.equal(network[5].cors_error_code,1);
assert.equal(network[5].cdp_ms,6000);assert(detached);
assert(!JSON.stringify(timeline.snapshot()).includes('private'));
console.log('Native/OPTIONS/CDP timing privacy and detach regressions passed; no app launched');

for(let stage=0;stage<=13;stage++)timeline.native('khor app: startup checkpoint '+stage);
timeline.native('khor app: startup checkpoint 99');
timeline.native('khor app: startup checkpoint 1 private-content');
assert.deepEqual(timeline.snapshot().native.slice(5).map(row=>row.stage_code),Array.from({length:14},(_,i)=>i+5));
assert(!JSON.stringify(timeline.snapshot()).includes('private'));
console.log('Closed startup checkpoint enums passed; no app launched');
