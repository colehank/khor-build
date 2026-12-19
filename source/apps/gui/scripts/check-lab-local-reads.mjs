import assert from 'node:assert/strict';
import http from 'node:http';
import {once} from 'node:events';
import {localReadSource} from '../dev/lab/local-read-source.mjs';
let handler,calls=0,fail=false;
const source=localReadSource({origin:'http://127.0.0.1:5467',token:'server-only-test-credential',request:async(url,options)=>{
 calls++;assert.equal(options.headers.Authorization,'Bearer server-only-test-credential');
 assert(!options.headers.Cookie);await new Promise(resolve=>setTimeout(resolve,15));
 return fail?new Response('PRIVATE-UPSTREAM-DETAIL',{status:401}):Response.json({path:new URL(url).pathname,body:JSON.parse(options.body),reading:47});
}});
source.configureServer({middlewares:{use(_prefix,next){handler=next;}}});
const server=http.createServer((req,res)=>void handler(req,res));server.listen(0,'127.0.0.1');await once(server,'listening');
const origin='http://127.0.0.1:'+server.address().port;
const read=async(command,body={},method='POST')=>{const response=await fetch(origin+'/'+command,{method,headers:{'Content-Type':'application/json',Authorization:'Bearer caller-supplied'},...(method==='POST'?{body:JSON.stringify(body)}:{})});return{status:response.status,value:await response.json()};};
try{
 const first=await Promise.all([read('devices'),read('devices')]);assert.deepEqual(first[0],first[1]);assert.equal(calls,1,'Concurrent readers coalesce');
 assert.equal((await read('devices')).value.reading,47);assert.equal(calls,1,'Polling shares a bounded short-lived cache');
 const before=calls;
 for(const [command,body] of [['remove_account',{}],['devices?command=remove_account',{}],['../api/remove_account',{}],['khor_agent',{action:'configure'}],['load',{machine:'',top:10000}],['devices',null]])assert((await read(command,body)).status>=400);
 assert.equal((await read('devices',{},'GET')).status,405);assert.equal(calls,before,'No refused command reaches the desktop service');
 assert.deepEqual((await read('khor_agent',{action:'read',payload:{ignored:true}})).value.body,{action:'read'});
 assert.equal((await read('load',{machine:'',top:200,by:'cpu',desc:true})).value.body.top,200);
 const preview={machine:'local-fixture',provider:'newapi',name:'Draft',kind:'bill',key:'fixture-query'};
 const previewBefore=calls;await read('preview_account',preview);await read('preview_account',preview);assert.equal(calls,previewBefore+2,'temporary query previews are not cached');
 assert.equal((await read('preview_account',{...preview,key:12})).status,400);
 assert.equal((await read('subscription_candidates',{machine:'local-fixture'})).status,200);
 fail=true;const failed=await read('usage');assert.equal(failed.status,503);assert(!JSON.stringify(failed).includes('PRIVATE-UPSTREAM-DETAIL'),'Backend refusals do not leak private transport details');
 assert.throws(()=>localReadSource({origin:'http://example.com',token:'unused'}),/loopback/);
 console.log('Local Lab reads: allowlist, credential boundary, coalescing, cache and failures pass');
}finally{server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
