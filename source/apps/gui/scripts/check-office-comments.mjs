import assert from 'node:assert/strict';
import {build} from 'esbuild';
const bundle=await build({entryPoints:['src/lib/office-comment-navigation.ts'],bundle:true,write:false,format:'esm',platform:'node',logLevel:'silent'});
const {workbookCommentNavigation}=await import('data:text/javascript;base64,'+Buffer.from(bundle.outputFiles[0].text).toString('base64'));
const deferred=()=>{let resolve;const promise=new Promise(done=>{resolve=done;});return {promise,resolve};};
const fixture=()=>{
 const pending=[],viewer={sheetIndex:0,comments:[{cellRef:'B2'},{cellRef:'C3'}],getComments(){return this.comments;},goToComment(sheet,cell){const wait=deferred();pending.push({sheet,cell,...wait});return wait.promise;}};
 const controller=new AbortController();return {viewer,pending,controller,jump:workbookCommentNavigation(viewer,controller.signal)};
};
{
 const {jump,pending}=fixture();const result=jump(0,'B2');
 pending[0].resolve(false);await Promise.resolve();
 assert.equal(pending.length,2,'A replaced progressive worksheet retries a still-current, still-present comment');
 pending[1].resolve(true);assert.equal(await result,true);
}
{
 const {jump,pending}=fixture();const result=jump(0,'B2');pending[0].resolve(true);assert.equal(await result,true);assert.equal(pending.length,1,'Successful navigation is never repeated');
}
{
 const {jump,pending,viewer}=fixture();const result=jump(0,'B2');viewer.sheetIndex=1;pending[0].resolve(false);assert.equal(await result,false);assert.equal(pending.length,1,'A newer sheet choice cannot be pulled back');
}
{
 const {jump,pending,viewer}=fixture();const result=jump(0,'B2');viewer.comments=[];pending[0].resolve(false);assert.equal(await result,false);assert.equal(pending.length,1,'A missing comment remains an explicit failure');
}
{
 const {jump,pending}=fixture();const old=jump(0,'B2'),newer=jump(0,'C3');pending[0].resolve(false);assert.equal(await old,false);assert.equal(pending.length,2,'A newer comment cancels the old retry');pending[1].resolve(true);assert.equal(await newer,true);
}
{
 const {jump,pending,controller}=fixture();const result=jump(0,'B2');controller.abort();pending[0].resolve(false);assert.equal(await result,false);assert.equal(pending.length,1,'Closing the document cancels retry');
}
{
 const {jump,pending}=fixture();const result=jump(0,'B2');pending[0].resolve(false);await Promise.resolve();pending[1].resolve(false);assert.equal(await result,false);assert.equal(pending.length,2,'An actual failure is not retried indefinitely');
}
console.log('Office comments: progressive replacement, current document/sheet/comment ownership and bounded retry passed');
