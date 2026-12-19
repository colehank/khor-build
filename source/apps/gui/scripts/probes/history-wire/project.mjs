// Actual production projector over frames returned by the two real APIs.
// This is classified replay evidence, not DOM/installed performance evidence.
import assert from 'node:assert/strict';
import {readFile,writeFile} from 'node:fs/promises';
import {stripTypeScriptTypes} from 'node:module';
import {createHash} from 'node:crypto';
import {isAbsolute} from 'node:path';
const [inputPath,sourcePath,outputPath]=process.argv.slice(2);assert([inputPath,sourcePath,outputPath].every(isAbsolute));
const source=await readFile(sourcePath,'utf8'),wire=JSON.parse(await readFile(inputPath,'utf8'));
const {projectAcp,agentReplies,completedTurnProcess}=await import('data:text/javascript;base64,'+Buffer.from(stripTypeScriptTypes(source,{mode:'strip'})).toString('base64'));
const hash=value=>createHash('sha256').update(typeof value==='string'?value:JSON.stringify(value)).digest('hex');
const marker=name=>'RC44_H3H4_'+name,results=[];
for(const phase of ['initial','appended','native']){
 if(!wire[phase])continue;
 const surfaces=[];
 for(const side of ['local','remote']){
  const updates=wire[phase][side];assert(updates.length>0&&updates.every(value=>value&&typeof value==='object'));
  const {items}=projectAcp(updates.map(value=>JSON.stringify(value))),{process,latest}=agentReplies(items);
  const find=name=>items.filter(item=>'text' in item&&item.text.includes(marker(name)));
  assert.equal(find('PARTIAL').length,1);assert.equal(find('PARTIAL')[0].semantic,'partial_answer');assert(!process.has(find('PARTIAL')[0]));
  assert.equal(find('PUBLIC_SUMMARY').length,1);assert.equal(find('PUBLIC_SUMMARY')[0].semantic,'reasoning_summary');
  assert.equal(find('PROGRESS').length,1);assert.equal(find('PROGRESS')[0].semantic,'commentary');assert(process.has(find('PROGRESS')[0]));
  for(const name of ['RAW','ENCRYPTED','INTERNAL'])assert(find(name).every(item=>item.who==='user'),'non-user private marker survived projection');
  assert(find('RAW').some(item=>item.who==='user'),'the user quotation was removed');
  if(phase!=='native'){assert.equal(find('GENERIC').length,1);assert.equal(find('GENERIC')[0].semantic,undefined);assert.equal(find('GENERIC')[0].who,'thought');}
  if(phase!=='initial'){assert.equal(find('FINAL').length,1);assert.equal(find('FINAL')[0].semantic,'final_answer');assert.equal(latest,find('FINAL')[0]);}
  assert.equal(completedTurnProcess(items),undefined,'a delivered partial answer was archived into process');
  surfaces.push({side,frames:updates.length,items:items.length,partialAnswers:find('PARTIAL').length,publicSummaries:find('PUBLIC_SUMMARY').length,
   progress:find('PROGRESS').length,finalAnswers:find('FINAL').length,genericActivities:find('GENERIC').length,hiddenOutsideUser:0,userQuotePreserved:true,digest:hash(items)});
 }
 assert.equal(surfaces[0].digest,surfaces[1].digest,'local and remote semantic projection differs');results.push({phase,matched:true,surfaces});
}
assert(results.length>0);
await writeFile(outputPath,JSON.stringify({schema:1,passed:true,fixtureDigest:wire.fixtureDigest,projectorSha256:hash(source),results,
 scope:'actual paired history_page classified replay + production projector; no built-in App Server realtime or GUI visibility claim'},null,2));
console.log('PASS paired wire message classification and production projection; built-in realtime/UI remain separate');
