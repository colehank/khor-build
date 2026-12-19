import {readFileSync,writeFileSync,mkdtempSync,rmSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {pathToFileURL} from 'node:url';
import assert from 'node:assert/strict';
const dir=mkdtempSync(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-cache-reuse-'));
try{
 for(const name of ['read-performance','history-message-cache','history-page-cache','history-window','history-source','history-read-retry','history-reader']){
  const js=stripTypeScriptTypes(readFileSync('src/lib/'+name+'.ts','utf8'),{mode:'strip'}).replace(/from '(\.\/(?:history-[a-z-]+|read-performance))'/g,"from '$1.mjs'");writeFileSync(join(dir,name+'.mjs'),js);
 }
 const {historyReader}=await import(pathToFileURL(join(dir,'history-reader.mjs')).href);
 const {historyPageCache,clearHistoryPageCache}=await import(pathToFileURL(join(dir,'history-page-cache.mjs')).href);
 const page=old=>({entries:[{key:old?'past':'tail',frame:{kind:'note'}}],older:old?null:'before',newer:old?'before':'tip',encoded_bytes:100,has_more:false,reset:false,references:[]});
 const read=async(scope,fail=false)=>{
  let state;const calls=[];
  const reader=historyReader({cacheKey:scope,page:async cursor=>{calls.push(cursor);if(fail)throw Error('permission revoked');return page(!!cursor)},dispose(){}},s=>state=s,()=>true,{schedule(){return 1},cancel(){}},false);
  await reader.start();await reader.older();await reader.dispose();return{state,calls};
 };
 assert.deepEqual((await read('identity:binding')).calls,[null,'before']);
 assert.deepEqual((await read('identity:binding')).calls,[null],'remount validates live tail before reusing an immutable neighbor');
 const denied=await read('identity:binding',true);assert.equal(denied.state.loaded,false);assert.equal(denied.state.window.pages.length,0);assert.deepEqual(denied.calls,[null]);
 assert.deepEqual((await read('identity:binding')).calls,[null,'before'],'terminal authority/source failure purges the shared scope');
 assert.deepEqual((await read('other-identity:binding')).calls,[null,'before'],'another source scope cannot reuse old identity pages');
 clearHistoryPageCache();assert.deepEqual((await read('identity:binding')).calls,[null,'before'],'app lock invalidation removes retained pages');
 clearHistoryPageCache();const caches=Array.from({length:33},(_,i)=>historyPageCache('budget:'+i));
 for(const cache of caches)cache.set('page',{...page(true),encoded_bytes:262144});
 assert.equal(caches.filter(cache=>cache.get('page')).length,32,'shared revisit cache keeps the existing 8 MiB global budget');
 clearHistoryPageCache();
 const {historyMessageCache:bodies}=await import(pathToFileURL(join(dir,'history-message-cache.mjs')).href);
 const oldReader=historyPageCache('locked'),oldGeneration=bodies.generation;
 const fullText='x'.repeat(17000);
 bodies.set('retained',fullText,oldGeneration);
 assert.equal(bodies.get('retained'),fullText);
 clearHistoryPageCache();
 assert.equal(bodies.get('retained'),undefined,'lock and revocation drop reconstructed long messages');
 oldReader.set('old',page(true));
 bodies.set('late',fullText,oldGeneration);
 const freshReader=historyPageCache('locked');
 assert.equal(freshReader.get('old'),undefined,'late pages cannot re-populate a revoked identity');
 assert.equal(bodies.get('late'),undefined,'late body cannot re-populate a revoked identity');
 freshReader.set('fresh',page(true));
 bodies.set('fresh',fullText,bodies.generation);
 oldReader.clear();
 assert.equal(oldReader.get('fresh'),undefined,'retired readers cannot borrow a fresh admission');
 assert(freshReader.get('fresh'),'retired cleanup cannot evict the current reader');
 assert.equal(bodies.get('fresh'),fullText);
 clearHistoryPageCache();
 console.log('PASS bounded page reuse: fresh admission, remount, source/identity isolation, terminal errors, lock invalidation and eviction');
}finally{rmSync(dir,{recursive:true,force:true})}
