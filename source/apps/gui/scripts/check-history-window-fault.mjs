// Controlled CDP protocol regression. Not installed/weak-network evidence.
import assert from 'node:assert/strict';
import {EventEmitter} from 'node:events';
import {HistoryWindowFault} from './installed-gui/history-window-fault.mjs';
const origin='http://127.0.0.1:12345',token='unit-only',id='owned-fixture';
class Session extends EventEmitter{
 calls=[];pending=new Map();
 async send(method,args={}){
  this.calls.push({method,args});
  if(method==='Fetch.failRequest')this.emit('Network.loadingFailed',{requestId:this.pending.get(args.requestId),canceled:false});
  if(method==='Fetch.continueRequest'&&this.pending.has(args.requestId)){
   const requestId=this.pending.get(args.requestId);this.emit('Network.responseReceived',{requestId,response:{status:200}});this.emit('Network.loadingFinished',{requestId});
  }
  return{};
 }
}
const event=(serial,overrides={})=>({requestId:'fetch'+serial,networkId:'network'+serial,request:{url:origin+'/history_page',method:'POST',headers:{'X-Khor-Window-Token':token},
 postData:JSON.stringify({id,binding:'private-binding',cursor:'private-cursor',newer:false,requestKey:'private-lease'+serial,...overrides})}});
async function run(kind){
 const session=new Session(),gate=new HistoryWindowFault(session,{origin,token,id,kind,delayMs:5});await gate.start();gate.enter();
 for(const wrong of [{id:'other-fixture'},{cursor:null},{newer:true}])await gate.pause(event('ignored',wrong));
 const unauthenticated=event('wrong-token');unauthenticated.request.headers={};await gate.pause(unauthenticated);
 assert.equal(gate.episode.observed,0);
 const pause=async serial=>{const request=event(serial);session.pending.set(request.requestId,request.networkId);await gate.pause(request);};
 await pause(1);assert(gate.held);assert.equal(session.calls.filter(row=>row.method==='Fetch.failRequest').length,0);
 assert.equal(gate.snapshot().pendingRequests,1);assert(!JSON.stringify(gate.snapshot()).includes('private'));
 if(kind==='cancel-held'){
  gate.cancelCommand({...event(1).request,url:origin+'/history_cancel'});
  await gate.leave();assert.equal(gate.applied().cancelCommands,1);
 }else{
  await gate.releaseFault();
  if(kind==='weak-network'){await gate.waitForRecovery();assert(gate.applied().minDelayMs>=5);}
  else{
   assert.equal(gate.episode.failed,1);
   await gate.pause(event('foreign-binding',{binding:'different-binding'}));assert.equal(gate.episode.observed,1);
   if(kind==='persistent-read-failure'){await pause(2);await pause(3);assert.equal(gate.episode.failed,3);}
   await gate.leave();await pause(4);
   const facts=gate.applied();assert.equal(facts.failedRequests,kind==='single-read-failure'?1:3);assert.equal(facts.successfulResponses,1);
  }
 }
 assert.equal(gate.episode.pending,0);assert(gate.applied().latched);
 await gate.close();assert.equal(session.eventNames().length,0);assert.equal(gate.paused.size,0);
 assert.deepEqual(session.calls.find(row=>row.method==='Fetch.enable').args.patterns,[{urlPattern:origin+'/history_page',requestStage:'Request'}]);
 assert(!session.calls.some(row=>/fulfill|setCacheDisabled|emulateNetwork|evaluate/i.test(row.method)));
 assert(!JSON.stringify(gate.applied()).includes('private'));
}
for(const kind of ['single-read-failure','persistent-read-failure','weak-network','cancel-held'])await run(kind);
// An unrelated origin is immediately continued, and teardown releases a held
// genuine request even when the caller fails before injecting its fault.
const session=new Session(),gate=new HistoryWindowFault(session,{origin,token,id,kind:'single-read-failure'});await gate.start();gate.enter();
const request=event(1);session.pending.set(request.requestId,request.networkId);await gate.pause(request);assert(gate.held);
await gate.close();assert.equal(gate.paused.size,0);assert(!session.calls.some(row=>row.method==='Fetch.failRequest'));
assert.throws(()=>new HistoryWindowFault(new Session(),{origin:'https://external.invalid/',token,id,kind:'single-read-failure'}));
assert.throws(()=>new HistoryWindowFault(new Session(),{origin,token,id,kind:'single-read-failure',newer:true}));
console.log('PASS scoped real-failure protocol: exact fixture/window, observed failure, real delay, lease cancellation, no fulfillment and cleanup');
