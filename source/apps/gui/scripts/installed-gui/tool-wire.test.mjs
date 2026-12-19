// Controlled protocol checks only; no app, credentials, backend or network.
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {installedToolFixtureRows,installedToolDirectory,assertInstalledToolRowsMatch,assertNumericToolReport,toolHttpApi,startInstalledToolSource} from './tool-wire.mjs';

function fixture(appended=false,mode='ok'){
 const updates=[...installedToolFixtureRows(),...(appended?installedToolFixtureRows(260,true):[])],calls=new Map();
 for(const row of updates){if(row.sessionUpdate==='tool_call')calls.set(row.toolCallId,{...row});else if(row.sessionUpdate==='tool_call_update')Object.assign(calls.get(row.toolCallId),row)}
 const rows=[...calls.values()],count=rows.length,latest=rows.at(-1),group={count,position:{start:0,end:1,item:0},latest:{id:latest.toolCallId,status:latest.status}};
 if(mode==='latest-update')group.latest={id:rows[0].toolCallId,status:rows[0].status};
 if(mode==='partial')group.count=null;
 const summaries=rows.map((row,index)=>({id:row.toolCallId,title:row.title,kind:row.kind,status:row.status,position:{start:index,end:index+1,item:0},group,...(index%3===0?{presentation:{action:'command',command:'synthetic'}}:{})}));
 let begins=0,cancels=0,requests=0;
 const api=async(name,args)=>{
  if(name==='history_begin')return 'private-lease-'+(++begins);
  if(name==='history_cancel'){cancels++;return null}
  assert.equal(name,'history_activity');requests++;
  const q=args.query;
  if(q.kind==='locate')return{read:{state:'ready',more:false},tools:[{summary:summaries[0]}]};
  const end=q.backwards?(q.after?.start??count):Math.min(count,(q.after?.start??-1)+129),start=q.backwards?Math.max(0,end-128):(q.after?.start??-1)+1;
  const batch=summaries.slice(start,end).map(summary=>({summary:{...summary}}));
  if(mode==='backward-field-loss'&&q.backwards)delete batch[0].summary.presentation;
  if(mode==='status'&&batch.length)batch[0].summary.status='untrusted';
  if(mode==='order'&&batch.length>2)[batch[0],batch[1]]=[batch[1],batch[0]];
  return{read:{state:'ready',more:q.backwards?start>0:end<count},tools:batch};
 };
 return{api,get counts(){return{begins,cancels,requests}},count,summaries};
}
for(const appended of [false,true]){
 const source=fixture(appended),answer=await installedToolDirectory(source.api,'private-id','private-binding',{cursor:'private-snapshot',positions:[{}]},source.count,appended);
 assert.equal(answer.facts.forwardPages,3);assert.equal(answer.facts.backwardPages,3);
 assert.equal(answer.facts.latestOrdinal,appended?260:259);assert.equal(answer.facts.tools,appended?261:260);
 assert.equal(source.counts.begins,7);assert.equal(source.counts.cancels,7);
 assert.equal(answer.rows.at(-1).id,appended?'rc44-call-260':'rc44-call-259');
 if(appended){assert.equal(answer.rows[0].status,'failed');assert.equal(answer.rows[258].status,'completed');assert.equal(answer.rows[259].status,'failed');assert.equal(answer.rows[260].status,'completed')}
 function numeric(value){if(Array.isArray(value))return value.every(numeric);if(value&&typeof value==='object')return Object.values(value).every(numeric);return typeof value==='number'&&Number.isFinite(value)}
 assert(numeric(answer.facts));
 assertNumericToolReport(answer.facts);
 assert(!JSON.stringify(answer.facts).includes('private'));
 const copy=structuredClone(answer.rows);assertInstalledToolRowsMatch(answer.rows,copy);
 delete copy.find(row=>row.presentation).presentation;
 assert.throws(()=>assertInstalledToolRowsMatch(answer.rows,copy),error=>error.stageCode===18,'optional presentation loss is not hidden by compact count/latest comparison');
}
for(const [mode,code]of [['latest-update',8],['partial',8],['status',11],['order',11],['backward-field-loss',12]]){
 const source=fixture(false,mode);
 await assert.rejects(installedToolDirectory(source.api,'private-id','private-binding',{cursor:'private',positions:[{}]},260),error=>error.stageCode===code,mode+' remains a live counterexample');
 assert.equal(source.counts.begins,source.counts.cancels,'rejected reads release their actual lease');
}
for(const link of ['https://127.0.0.1:9000/?k=secret','http://example.invalid:9000/?k=secret','http://127.0.0.1:9000/'])assert.throws(()=>toolHttpApi(link));
await assert.rejects(startInstalledToolSource({cli:'/not-an-owned-process'}),error=>error.stageCode===4);
assert.throws(()=>assertNumericToolReport({passed:true,bearer:1}),error=>error.stageCode===21);
assert.throws(()=>assertNumericToolReport({stageCode:'private device/path/token'}),error=>error.stageCode===21);
{
 const first=new Error('private first failure'),cancel=new Error('private cancel failure');let released=0;
 const api=async name=>{if(name==='history_begin')return'private-key';if(name==='history_cancel'){released++;throw cancel}throw first};
 await assert.rejects(installedToolDirectory(api,'private-id','private-binding',{cursor:'private',positions:[{}]},260),error=>error===first);
 assert.equal(released,1,'cancellation cannot hide the original read failure');
}
{
 let requests=0;
 const server=createServer((request,response)=>{
  requests++;assert.equal(request.headers.authorization,'Bearer private-test-token');assert.equal(request.url,'/api/devices');assert.equal(request.method,'POST');
  if(requests===1){response.setHeader('content-type','application/json');response.end('{"ok":true}')}else{response.statusCode=403;response.end('private rejected body')}
 });
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 try{
  const api=toolHttpApi('http://127.0.0.1:'+server.address().port+'/?k=private-test-token');
  assert.deepEqual(await api('devices'),{ok:true});
  await assert.rejects(api('devices'),error=>error.httpStatus===403&&!String(error).includes('private'));
  assert.equal(requests,2,'business errors are not silently retried');
 }finally{server.closeAllConnections();await new Promise(resolve=>server.close(resolve))}
}
console.log('PASS H3 synthetic directory: 260/261 tools, forward/backward3 pages, old-call updates, latest invocation, optional fields, partial/status/order counterexamples, cancellation and numeric-only facts');
