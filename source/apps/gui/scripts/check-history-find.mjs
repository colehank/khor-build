import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { Worker as NodeWorker } from 'node:worker_threads';
import { readFile } from 'node:fs/promises';
const args = process.argv.slice(2);
const only = args.includes('--only') ? args[args.indexOf('--only') + 1] : null;
const savedRecord = args.includes('--record-source') ? args[args.indexOf('--record-source') + 1] : null;
const savedPlugin = savedRecord ? [{ name: 'exact-saved-record-source', setup(build) {
  build.onLoad({ filter: /history-find-record\.ts$/ }, async () => ({ contents: await readFile(savedRecord, 'utf8'), loader: 'ts', resolveDir: resolve('src/lib') }));
} }] : [];
const built = await build({ entryPoints: [resolve('src/lib/history-find-model.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const module = { exports: {} };
Function('module', 'exports', built.outputFiles[0].text)(module, module.exports);
const { historyFindBatch, literalMatcher, findQuery, FIND_SNIPPET_BYTES } = module.exports;
const projectionBuilt = await build({ entryPoints: [resolve('src/lib/acp-view.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const projectionModule = { exports: {} };
Function('module', 'exports', projectionBuilt.outputFiles[0].text)(projectionModule, projectionModule.exports);
const { toolInputText } = projectionModule.exports;
const scaffoldBuilt = await build({ entryPoints: [resolve('src/lib/history-record-scaffold.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const scaffoldModule = { exports: {} };
Function('module', 'exports', scaffoldBuilt.outputFiles[0].text)(scaffoldModule, scaffoldModule.exports);
const { recordScaffold, decodeRecordString } = scaffoldModule.exports;
const recordBuilt = await build({ entryPoints: [resolve('src/lib/history-find-record.ts')], plugins: savedPlugin, bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const recordModule = { exports: {} };
Function('module', 'exports', recordBuilt.outputFiles[0].text)(recordModule, recordModule.exports);
const { findRecord } = recordModule.exports;
const recordTextBuilt = await build({ entryPoints: [resolve('src/lib/history-record-text.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const recordTextModule = { exports: {} };
Function('module', 'exports', recordTextBuilt.outputFiles[0].text)(recordTextModule, recordTextModule.exports);
const { limitedToolOutput } = recordTextModule.exports;
const actionBuilt = await build({ entryPoints: [resolve('src/lib/history-find-action.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const actionModule = { exports: {} };
Function('module', 'exports', actionBuilt.outputFiles[0].text)(actionModule, actionModule.exports);
const { historyFindAction } = actionModule.exports;
const replayBuilt=await build({entryPoints:[resolve('src/lib/history-find-stream.ts')],bundle:true,write:false,format:'cjs',platform:'node'});
const replayModule={exports:{}};
Function('module','exports',replayBuilt.outputFiles[0].text)(replayModule,replayModule.exports);
const {replayHistoryQuery,historyPageContext}=replayModule.exports;
const replayHits=async(range,raw,io)=>{
  const iterator=replayHistoryQuery(range,raw,io),hits=[];
  try {while(true){const next=await iterator.next();if(next.done)return {hits,complete:next.value.complete,unsearched:next.value.unsearched};hits.push(next.value);}}
  finally {await iterator.return({complete:false,unsearched:0});}
};

const exportBuilt = await build({ entryPoints: [resolve('src/lib/history-export.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const exportModule = { exports: {} };
Function('module', 'exports', exportBuilt.outputFiles[0].text)(exportModule, exportModule.exports);
const { exportHistoryRecord, exportHistoryToApp, completeHistoryRecord } = exportModule.exports;
const presentationBuilt=await build({entryPoints:[resolve('src/lib/history-record-presentation.ts')],bundle:true,write:false,format:'cjs',platform:'node'});
const presentationModule={exports:{}};
Function('module','exports',presentationBuilt.outputFiles[0].text)(presentationModule,presentationModule.exports);
const {presentHistoryRecord,historyRecordSlots,historyRecordFailure,emptyHistoryRecords}=presentationModule.exports;
const writerBuilt=await build({entryPoints:[resolve('src/lib/native-file-writer.ts')],bundle:true,write:false,format:'cjs',platform:'node',plugins:[{name:'native-writer-io',setup(build){build.onLoad({filter:/[\\/]src[\\/]api\.ts$/},()=>({contents:['fileExportBegin','fileExportAppend','fileExportFinish','fileHandoffCancel','fileHandoffSave'].map(name=>`export const ${name}=(...args)=>globalThis.__nativeWriterIO.${name}(...args);`).join('\n'),loader:'ts'}));}}]});
const writerModule={exports:{}};Function('module','exports',writerBuilt.outputFiles[0].text)(writerModule,writerModule.exports);
const {nativeFileWriter}=writerModule.exports;
const budgetBuilt=await build({entryPoints:[resolve('src/lib/history-record-budget.ts')],bundle:true,write:false,format:'cjs',platform:'node'});
const budgetModule={exports:{}};Function('module','exports',budgetBuilt.outputFiles[0].text)(budgetModule,budgetModule.exports);
const {admitHistoryRecord,retainHistoryRecord}=budgetModule.exports;
const mediaBuilt=await build({entryPoints:[resolve('src/lib/history-media.ts')],bundle:true,write:false,format:'cjs',platform:'node'});
const mediaModule={exports:{}};Function('module','exports',mediaBuilt.outputFiles[0].text)(mediaModule,mediaModule.exports);
const {acquireHistoryMedia}=mediaModule.exports;
const query = (text, caseSensitive = false) => ({ text, caseSensitive });
const note = (key, update) => ({ key, starts_message: true, record: null, frame: { kind: 'note', update: { update } } });
const text = (key, value) => note(key, { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: value } });
const page = (entries, references = []) => ({ entries, references, older: 'older-source-cursor', newer: 'exclusive-source-fence', has_more: false,
  reset: false, encoded_bytes: 100 });
const replayPages=(older,newer)=>({page:async(cursor,forward=false)=>{
  if(cursor===older.newer)return forward?newer:older;
  if(older.entries.some(entry=>entry.record?.cursor===cursor))return older;
  if(newer.entries.some(entry=>entry.record?.cursor===cursor))return newer;
  throw new Error('unexpected fixed replay cursor');
}});
const checks = [];
function test(name, run) { checks.push([name, run]); }
test('copying an indexed search hit uses its original complete response while the tail grows', async () => {
  const entry={...text('0:0','needle at captured EOF'), starts_message:false, source_end:80,
    record:{start:0,end:12,item:0,missing_start:false,missing_end:false,cursor:'first-record'}};
  const captured={...page([entry]),older:null,newer:'captured-EOF'};
  const hit=historyFindBatch(query('needle')).page(captured).hits[0];
  assert(hit?.complete);assert.equal(hit.replay,undefined);
  const answer=await historyFindAction('copy',hit,{page:async(cursor,forward)=>{
    assert.equal(cursor,'captured-EOF');assert.equal(forward,false);return captured;
  }});
  assert.deepEqual(answer,{text:'needle at captured EOF',complete:true,from:0});
});
test('a confirmed private source record does not split search or copying of normal text',async()=>{
  const ref=(start,end,item)=>({start,end,item,cursor:'raw-'+start,missing_start:false,missing_end:false});
  const entries=[{...text('first','hel'),record:ref(0,10,0)},
    {...text('second','lo'),record:ref(20,30,0),starts_message:false}];
  const wire={...page(entries,[ref(10,20,null)]),older:null,hidden:[{start:10,end:20}]};
  const result=historyFindBatch(query('hello')).page(wire);
  assert.equal(result.unsearchedRanges,0);
  assert.equal(result.hits.length,1);
  assert.deepEqual(await historyFindAction('copy',result.hits[0],{page:async()=>wire}),
    {text:'hello',from:0,complete:true});
});
test('uses the actual rendered projection, not fields or encoded attachment bytes', () => {
  const entries = [text('1:0', 'visible'), note('2:0', { sessionUpdate: 'agent_message_chunk',
    content: { type: 'image', data: 'HIDDEN_NEEDLE', mimeType: 'image/png' }, HIDDEN_NEEDLE: 'not body' })];
  assert.equal(historyFindBatch(query('HIDDEN_NEEDLE')).page(page(entries)).hits.length, 0);
  const hit = historyFindBatch(query('VISIBLE')).page(page(entries)).hits[0];
  assert.equal(hit.entry, '1:0');
  assert.equal(hit.before, 'exclusive-source-fence');
  assert.deepEqual([hit.from, hit.to], [0, 7]);
});
test('clipped canonical message parts reconstruct through their bounded source stream', async () => {
  const chunk=(key,value,start,end)=>({...text(key,value),starts_message:false,
    record:{start,end,item:0,missing_start:false,missing_end:false,cursor:`before-${start}`}});
  const entries=[chunk('first:0','hel',0,10),chunk('last:0','lo',10,20)];
  const clipped=page(entries), scan=historyFindBatch(query('hello'));
  assert.equal(scan.page(clipped).hits.length,0,'unknown head waits for its real non-overlap phase instead of emitting provisional hits');
  const boundary={...page([{key:'turn-before',starts_message:true,record:null,frame:{kind:'turn',stop:'EndTurn'}}]),older:null};
  scan.page(boundary);
  const range=scan.takeReplay();
  assert(range,'deferred source interval survives until a real boundary');
  const hit=(await replayHits(range,query('hello'),{page:async()=>clipped})).hits[0];
  assert(hit,'the deferred logical body is searched through the shared painter');
  assert.equal(hit.complete,false,'query replay does not assert complete whole-part copying');
  let reads=0;
  const restored=await historyFindAction('copy',hit,{page:async()=>{reads++;return clipped;}});
  assert.deepEqual(restored,{text:'hello',from:0,complete:true},'only the fully consumed source-fenced body is published');
  assert.equal(reads,1,'the body is reconstructed independently of the clipped UI window');
  const large={...page([chunk('large-first','中'.repeat(11000),0,20),chunk('large-last','中'.repeat(11000),20,40)]),older:null};
  const largeHit=historyFindBatch(query('中')).page(large).hits[0];
  await assert.rejects(historyFindAction('copy',largeHit,{page:async()=>large}),error=>error.code==='too_large',
    'streaming copy rejects a complete body over 64KiB rather than returning its prefix');
  const whole={...clipped,older:null};
  const completeHit=historyFindBatch(query('hello')).page(whole).hits[0];
  assert.equal(completeHit.complete,true);
  const copied=await historyFindAction('copy',completeHit,{page:async()=>whole});
  assert.equal(copied.text,'hello');assert.equal(copied.complete,true);
  const mixed = [{...entries[0],starts_message:true},entries[1]];
  const secondPage = historyFindBatch(query('hello'));
  secondPage.page(page([]));
  assert.equal(secondPage.page(page(mixed)).hits[0].complete,false,
    'a complete first record cannot certify a following streamed suffix at an unknown tail');
  const unknownTail = {...page([{...text('native:0','hello'),record:entries[0].record}]),
    references:[{...entries[1].record,item:null}]};
  assert.equal(historyFindBatch(query('hello')).page(unknownTail).hits[0].complete,false,
    'an unprojected tail is not bypassed by a message-start fact');
  const unknownHit=historyFindBatch(query('hello')).page(unknownTail).hits[0];
  await assert.rejects(historyFindAction('copy',unknownHit,{page:async()=>unknownTail}),error=>error.code==='incomplete',
    'reaching the source fence does not complete an unprojected raw tail');
});
test('whole-part copy proves a following raw message boundary instead of copying an incomplete prefix', async () => {
  const body='H_MAC_ROW_1199', bytes=new TextEncoder().encode(JSON.stringify({body:'RAW_NEXT_'.repeat(8192)}));
  const ref={start:100,end:100+bytes.length,item:0,cursor:'before-raw-next',missing_start:false,missing_end:false};
  const small={...text('small-message',body),record:{start:0,end:100,item:0,cursor:'before-small',missing_start:false,missing_end:false}};
  const later={...text('later-message','AFTER'),record:{start:ref.end,end:ref.end+100,item:0,cursor:'before-later',missing_start:false,missing_end:false}};
  const source=rawRef=>({...page([small,later],[rawRef]),older:null});
  const hit=historyFindBatch(query(body)).page(source(ref)).hits[0];
  assert(hit.replay,'the actual normal-page hit uses whole-part replay');
  const io=(startsMessage=true,rawRef=ref)=>({
    page:async()=>source(rawRef),
    record:async(_cursor,from)=>{
      const chunk=bytes.subarray(from-ref.start,Math.min(bytes.length,from-ref.start+64*1024));
      return {offset:from,data:Buffer.from(chunk).toString('base64'),next:from+chunk.length<ref.end?from+chunk.length:null};
    },
    // Fixed producer facts: the same scaffold selects either a complete
    // native message or an SDK continuation, without a second normalizer.
    project:async(_cursor,start,end,scaffold)=>({record:{...ref,start,end},transforms:[],complete:scaffold!==null,
      entries:scaffold===null?[]:[{...text('projection:0',JSON.parse(scaffold).body),starts_message:startsMessage}]}),
  });
  assert.deepEqual(await historyFindAction('copy',hit,io()),{text:body,from:0,complete:true},
    'RAW_NEXT_MESSAGE_BOUNDARY: a real next native start completes the preceding 14-byte message');
  await assert.rejects(historyFindAction('copy',hit,io(false)),error=>error.code==='incomplete',
    'an unproven SDK continuation must not certify the prefix as a whole body');
  await assert.rejects(historyFindAction('copy',hit,io(true,{...ref,missing_start:true})),error=>error.code==='incomplete');
  await assert.rejects(historyFindAction('copy',hit,io(true,{...ref,missing_end:true})),error=>error.code==='incomplete');
  await assert.rejects(historyFindAction('copy',hit,{...io(),record:async()=>null}),/cancelled/);
  await assert.rejects(historyFindAction('copy',hit,{...io(),page:async()=>({...source(ref),reset:true})}),error=>error.code==='source_changed');
  const changed=io();changed.project=async()=>({record:{...ref,start:ref.start+1},entries:[],transforms:[],complete:false});
  await assert.rejects(historyFindAction('copy',hit,changed),/changed its requested range/);

});
test('page seam preserves the actual non-overlap matcher phase', async () => {
  const chunk=(key,value,start,end)=>({...text(key,value),starts_message:false,
    record:{start,end,item:0,cursor:`before-${start}`,missing_start:false,missing_end:false}});
  for(const [left,right] of [['aaaaaaa','a'],['a','aaaaaaa']]){
    const older={...page([chunk('old-phase',left,0,left.length)]),older:null,newer:'phase-middle'};
    const newer={...page([chunk('new-phase',right,left.length,8)]),older:'phase-middle',newer:'phase-end'};
    const scan=historyFindBatch(query('aa'));
    assert.equal(scan.page(newer).hits.length,0,'UNKNOWN_PREFIX_PHASE: no wrong provisional non-overlap hits');
    assert.equal(scan.page(older).hits.length,0);
    const range=scan.takeReplay();assert(range);
    const result=await replayHits(range,query('aa'),replayPages(older,newer));
    assert.deepEqual(result.hits.map(hit=>[hit.from,hit.to]),[[0,2],[2,4],[4,6],[6,8]],
      'SEAM_NONOVERLAP_PHASE: only the actual message start determines non-overlap phase');
  }
  // A real earlier Call means its later update is not a new body boundary.
  // Confirm it in the same source IO lane before publishing any phase-dependent hit.
  const call={...note('tool-call',{sessionUpdate:'tool_call',toolCallId:'known-tool',title:'read',kind:'read',status:'in_progress'}),
    starts_message:false,record:{start:0,end:1,item:0,cursor:'before-call',missing_start:false,missing_end:false}};
  const older={...page([call,chunk('tool-prefix','a',1,2)]),older:null,newer:'tool-middle'};
  const newer={...page([chunk('tool-first','aa',2,4),
    {...note('tool-update',{sessionUpdate:'tool_call_update',toolCallId:'known-tool',status:'completed'}),starts_message:false,
      record:{start:4,end:5,item:0,cursor:'before-update',missing_start:false,missing_end:false}},
    chunk('tool-last','aaa',5,8)]),older:'tool-middle',newer:'tool-end'};
  const io=replayPages(older,newer), scan=historyFindBatch(query('aa'));
  const context=await historyPageContext(newer,io);
  assert.equal(context.facts.length,1,'only an actual earlier Call establishes this fold identity');
  assert.equal(scan.page(newer,context).hits.length,0,'a page-local orphan must not publish the wrong later phase');
  scan.page(older,await historyPageContext(older,io));
  const range=scan.takeReplay();assert(range);
  const result=await replayHits(range,query('aa'),io);
  assert.deepEqual(result.hits.filter(hit=>hit.entry!=='tool-call').map(hit=>[hit.from,hit.to]),[[0,2],[2,4],[4,6]]);
  // The same production iterator is also consumed through the real Worker IO
  // lane: pause at 32 hits, inspect/copy while paused, then resume its phase.
  const threadOld={...page([chunk('thread-old','a'.repeat(70),0,70)]),older:null,newer:'thread-middle'};
  const threadNew={...page([chunk('thread-new','a'.repeat(70),70,140)]),older:'thread-middle',newer:'thread-tail'};
  const threadIO=replayPages(threadOld,threadNew);
  let arrival=deferred(), lease=0;
  const source=historySource('thread-phase-source',{
    begin:async()=>`phase-${++lease}`,cancel:async()=>{},
    page:async(_binding,_lease,cursor,forward)=>cursor===null ? threadNew : threadIO.page(cursor,forward),
    record:async()=>{throw new Error('ordinary phase replay must not read raw records');},
  });
  const reader=historyFind(source,query('aa'),state=>{if(!state.busy && (state.hits.length || state.error || state.done))arrival.resolve(state);});
  try{
    reader.start();const first=await arrival.promise;
    assert.equal(first.error,null);assert.equal(first.hits.length,32);assert.equal(first.scannedPages,2);
    assert.deepEqual(await reader.inspect(first.hits[0],'copy'),{text:'a'.repeat(140),from:0,complete:true});
    arrival=deferred();reader.next();const second=await arrival.promise;
    arrival=deferred();reader.next();const third=await arrival.promise;
    assert.deepEqual([first.hits.length,second.hits.length,third.hits.length],[32,32,6]);
    assert.deepEqual([...first.hits,...second.hits,...third.hits].map(hit=>hit.from),Array.from({length:70},(_,index)=>index*2));
    assert.equal(third.scannedPages,2,'replay and copy IO do not count the normal source pages again');
    assert.equal(third.unsearchedRanges,0);assert.equal(third.done,true);
  }finally{await reader.dispose();}

});
test('ordinary canonical page seams use the shared painter and query-sized carry' , async () => {
  const chunk=(key,value,start,end,extra={})=>({...text(key,value),starts_message:false,
    record:{start,end,item:0,cursor:`before-${start}`,missing_start:false,missing_end:false},
    frame:{kind:'note',update:{update:{sessionUpdate:'agent_message_chunk',content:{type:'text',text:value},...extra}}}});
  const older={...page([chunk('opaque-old','hel',0,10)]),newer:'middle-fence',older:null};
  const newer={...page([chunk('opaque-new','lo',10,20)]),newer:'tail-fence',older:'middle-fence'};
  const scan=historyFindBatch(query('hello'));
  assert.equal(scan.page(newer).hits.length,0);
  assert.equal(scan.page(older).hits.length,0);
  const range=scan.takeReplay();assert(range);
  const hit=(await replayHits(range,query('hello'),replayPages(older,newer))).hits[0];
  assert(hit,'CROSS_PAGE_QUERY: a legitimate contiguous message cannot disappear at the page boundary');
  assert.deepEqual([hit.entry,hit.from,hit.to],['opaque-old',0,5]);
  const reads=[];
  const context=await historyFindAction('context',hit,{page:async(cursor,forward)=>{reads.push([cursor,forward]);return replayPages(older,newer).page(cursor,forward);}});
  assert.equal(context.text,'hello');
  assert.deepEqual(reads,[['before-0',true],['middle-fence',true]]);
  const copied=await historyFindAction('copy',hit,replayPages(older,newer));
  assert.deepEqual(copied,{text:'hello',from:0,complete:true},'whole-part copy streams across pages without putting the group into the UI window');
  const appended={...newer,newer:'opaque-new-version-after-append',entries:[...newer.entries,
    chunk('after-query-append',' MUST_NOT_COPY',20,30),{...chunk('after-query-boundary','later',30,40),starts_message:true}]};
  assert.deepEqual(await historyFindAction('copy',hit,replayPages(older,appended)),{text:'hello',from:0,complete:true},
    'APPEND_SNAPSHOT_CEILING: a changed opaque cursor must not extend the captured body into later same-group chunks');
  const known=historyFindBatch(query('hel'));
  const capturedTail={...chunk('snapshot-tail','later independent body',30,40),starts_message:true};
  known.page({...newer,entries:[capturedTail]}); // Capture a real contribution, not a guessed EOF cursor.
  const prefixPage={...older,entries:[{...chunk('known-first','he',0,5),starts_message:true},chunk('known-next','l',5,10)]};
  const prefixHit=known.page(prefixPage).hits[0];assert.equal(prefixHit.complete,false);
  assert.deepEqual(await historyFindAction('copy',prefixHit,replayPages(prefixPage,{...newer,entries:[...newer.entries,capturedTail]})),{text:'hello',from:0,complete:true},
    'a known prefix also extends past its query cutoff to the real source-fenced body end');
  await assert.rejects(historyFindAction('copy',hit,{page:async(cursor,forward)=>
    cursor==='middle-fence' ? {...newer,reset:true} : replayPages(older,newer).page(cursor,forward)}),error=>error.code==='source_changed');
  await assert.rejects(historyFindAction('copy',hit,{page:async(cursor,forward)=>
    cursor==='middle-fence' ? null : replayPages(older,newer).page(cursor,forward)}),/cancelled/);
  for(const boundary of [
    {...newer,entries:[{...newer.entries[0],starts_message:true}]},
    {...newer,entries:[{key:'opaque-turn',starts_message:true,record:null,frame:{kind:'turn',stop:'EndTurn'}},...newer.entries]},
    {...newer,entries:[chunk('opaque-new','lo',20,30)],references:[{start:10,end:20,item:null,cursor:'before-10',missing_start:false,missing_end:false}]},
    {...newer,entries:[chunk('opaque-new','lo',10,20,{messageId:'different'})]},
  ]) {
    const divided=historyFindBatch(query('hello'));
    divided.page(boundary);
    const left={...older,entries:[chunk('opaque-old','hel',0,10,{messageId:'known'})]};
    assert.equal(divided.page(left).hits.length,0);
    const replay=divided.takeReplay();
    if(replay)assert.equal((await replayHits(replay,query('hello'),replayPages(left,boundary))).hits.length,0);
  }
  const fold=historyFindBatch(query('İ'.repeat(16)));
  const foldNew={...newer,entries:[chunk('fold-new','i\u0307'.repeat(12),10,20)]};
  const foldOld={...older,entries:[chunk('fold-old','i\u0307'.repeat(4),0,10)]};
  fold.page(foldNew);fold.page(foldOld);
  const foldRange=fold.takeReplay();assert(foldRange);
  assert.equal((await replayHits(foldRange,query('İ'.repeat(16)),replayPages(foldOld,foldNew))).hits.length,1,
    'the actual sequential matcher keeps Unicode expansion across source pages');
});
test('streams Unicode matching across chunks with exact original offsets', () => {
  const matcher = literalMatcher(query('中文😀x'));
  assert.deepEqual(matcher.feed('head中').ranges, []);
  assert.deepEqual(matcher.feed('文😀').ranges, []);
  assert.deepEqual(matcher.feed('Xtail').ranges, [{ from: 4, to: 9 }]);
  const expanded = literalMatcher(query('i'));
  assert.deepEqual(expanded.feed('İ').ranges, [{ from: 0, to: 1 }]);
  assert.deepEqual(literalMatcher(query('ΟΣ')).feed('ος').ranges, [{ from: 0, to: 2 }]);
  assert.equal(historyFindBatch(query('VISIBLE', true)).page(page([text('1:0', 'visible')])).hits.length, 0);
});
test('a thirty-two-hit batch resumes inside its record without dropped matches', () => {
  const scan = historyFindBatch(query('match'));
  const first = scan.page(page([text('1:0', 'match '.repeat(70))]));
  const second = scan.next();
  const third = scan.next();
  assert.deepEqual([first.hits.length, second.hits.length, third.hits.length], [32, 32, 6]);
  const offsets = [...first.hits, ...second.hits, ...third.hits].map(hit => hit.from);
  assert.deepEqual(offsets, Array.from({ length: 70 }, (_, i) => i * 6));
  assert.equal(third.pageDone, true);
});
test('result bytes can stop before thirty-two hits without losing the rejected match', () => {
  const scan = historyFindBatch(query('a'));
  const before = '\\'.repeat(4000);
  let result = scan.page({ ...page([text('1:0', 'a '.repeat(70))]), newer: before });
  const found = [];
  for (let batches = 0; ; batches++) {
    assert.equal(batches < 70, true);
    assert.equal(new TextEncoder().encode(JSON.stringify(result)).length <= 64 * 1024, true);
    found.push(...result.hits.map(hit => hit.from));
    if (result.pageDone) break;
    result = scan.next();
  }
  assert.deepEqual(found, Array.from({ length: 70 }, (_, i) => i * 2));
});
test('tool updates and rich text use the existing display projection', () => {
  const entries = [note('1:0', { sessionUpdate: 'tool_call', toolCallId: 'call', title: 'Edit',
    content: [{ type: 'content', content: { type: 'text', text: 'old output' } }] }),
  note('2:0', { sessionUpdate: 'tool_call_update', toolCallId: 'call',
    content: [{ type: 'diff', path: 'a.txt', oldText: '原来', newText: '现在的正文' }] })];
  assert.equal(historyFindBatch(query('old output')).page(page(entries)).hits.length, 0);
  assert.equal(historyFindBatch(query('现在的正文')).page(page(entries)).hits.length, 1);
  assert.equal(historyFindBatch(query('newText')).page(page(entries)).hits.length, 0);
});
test('retains bounded UTF-8 snippets and explicitly reports unresolved raw ranges', () => {
  const value = '😀'.repeat(90) + 'needle' + '中'.repeat(90);
  // Explicit physical fixture facts: one malformed line, followed by one
  // complete native message. Ranges come from bytes, never from entry keys.
  const malformed = new TextEncoder().encode('not-json\n');
  const native = new TextEncoder().encode(JSON.stringify({type:'assistant',message:{role:'assistant',content:[{type:'text',text:value}]}})+'\n');
  const record = {cursor:'exclusive-source-fence',start:malformed.length,end:malformed.length+native.length,
    item:0,missing_start:false,missing_end:false};
  const unresolved = {cursor:record.cursor,start:0,end:malformed.length,item:null,missing_start:false,missing_end:false};
  const answer = historyFindBatch(query('needle')).page(page([{...text('1:0',value),record}], [unresolved]));
  assert.equal(new TextEncoder().encode(answer.hits[0].snippet).length <= FIND_SNIPPET_BYTES, true);
  assert.equal(answer.hits[0].snippet.includes('\ufffd'), false);
  assert.equal(answer.unsearchedRanges, 1);
});
test('query and page budgets reject invalid work without losing a pending page', () => {
  assert.throws(() => findQuery(query('')));
  assert.throws(() => findQuery(query('a'.repeat(257))));
  assert.throws(() => findQuery(query('\ud800')));
  const scan = historyFindBatch(query('a'));
  assert.throws(() => scan.page({ ...page([]), encoded_bytes: 512 * 1024 + 1 }));
  assert.throws(() => scan.page(page([text('x'.repeat(300000), 'a')])));
  const accepted = scan.page(page([text('1:0', 'a'.repeat(40))]));
  assert.equal(accepted.hits.length, 32);
  assert.throws(() => scan.page(page([])));
  assert.equal(scan.next().hits.length, 8);
});
test('tool input render/copy/search share text and oversized pretty input is rejected before constructing it', () => {
  const raw = { path: '中文', values: [null, true, '😀\n\u0000', { value: 42 }] };
  const rendered = toolInputText(raw);
  assert.equal(rendered.text, JSON.stringify(raw, null, 2));
  const bytes = new TextEncoder().encode(rendered.text).length;
  assert.deepEqual(toolInputText(raw, bytes), rendered);
  assert.equal(toolInputText(raw, bytes - 1).complete, false);
  assert.deepEqual(toolInputText({ command: 'echo NEEDLE' }, 64 * 1024), { text: 'echo NEEDLE', command: true, complete: true });
  const tool = note('1:0', { sessionUpdate: 'tool_call', toolCallId: 'call', title: 'Run', rawInput: { command: 'echo NEEDLE' } });
  assert.equal(historyFindBatch(query('needle')).page(page([tool])).hits.length, 1);
  const stringify = JSON.stringify;
  let constructed = 0;
  JSON.stringify = (...args) => { constructed++; return stringify(...args); };
  try {
    const oversized = toolInputText({ body: 'x'.repeat(70 * 1024) }, 64 * 1024);
    assert.equal(oversized.complete, false);
    assert.equal(oversized.text, undefined);
    assert.equal(constructed, 0);
  } finally { JSON.stringify = stringify; }
  const deep = { value: 'x'.repeat(30000) };
  let nested = deep;
  for (let i = 0; i < 90; i++) nested = { nested, pad: ' '.repeat(150) };
  assert.equal(new TextEncoder().encode(JSON.stringify(nested)).length < 64 * 1024, true, 'fixture compact input remains inline-sized');
  assert.equal(new TextEncoder().encode(JSON.stringify(nested, null, 2)).length > 64 * 1024, true, 'fixture pretty body actually exceeds its budget');
  const answer = historyFindBatch(query('absent')).page(page([note('2:0', { sessionUpdate: 'tool_call', toolCallId: 'large', title: 'Call', rawInput: nested })]));
  assert.equal(answer.unsearchedRanges, 1);
});
test('pure projection releases the unused home admission once, including failed transport', async () => {
  const calls = [];
  const projected = { entries: [], complete: false, record: { cursor: 'joined' } };
  const source = historySource('binding', {
    begin: async () => 'projection-lease',
    cancel: async key => { calls.push(['cancel', key]); },
    project: async (...args) => { calls.push(['project', ...args]); return projected; },
    page: async () => { throw new Error('projection must not scan a page'); },
    record: async () => { throw new Error('projection must not read original bytes'); },
  });
  assert.equal(await source.project('fragment', 1, 100, '{}'), projected);
  assert.deepEqual(calls.map(call => call[0]), ['project', 'cancel']);
  assert.equal(calls[0][1], 'binding');
  assert.equal(calls[0][2], 'projection-lease');
  assert.deepEqual(await source.dispose(), { failures: 0, lastError: null });
  const failed = [];
  const failure = new Error('projection refused');
  const other = historySource('binding', {
    begin: async () => 'failed-projection', cancel: async key => { failed.push(key); },
    project: async () => { throw failure; },
    page: async () => { throw new Error('unexpected page'); }, record: async () => { throw new Error('unexpected raw'); },
  });
  await assert.rejects(other.project('fragment', 1, 100, null), error => error === failure);
  assert.deepEqual(failed, ['failed-projection']);
  await other.dispose();
  const heldAck = deferred(), cancelling = deferred();
  const controller = new AbortController();
  let cancels = 0;
  const held = historySource('binding', {
    begin: async () => 'held-projection',
    cancel: async () => { cancels++; cancelling.resolve(); await heldAck.promise; },
    project: async () => projected,
    page: async () => { throw new Error('unexpected page'); }, record: async () => { throw new Error('unexpected raw'); },
  });
  const heldJob = held.project('fragment', 1, 100, '{}', controller.signal);
  await cancelling.promise;
  controller.abort();
  const disposed = held.dispose();
  heldAck.resolve();
  assert.equal(await heldJob, null, 'retirement during release ACK must reject an already-computed projection');
  await disposed;
  assert.equal(cancels, 1);
  const entered = deferred(), heldWork = deferred();
  let earlyCancels = 0;
  const early = historySource('binding', {
    begin: async () => 'early-projection', cancel: async () => { earlyCancels++; },
    project: async () => { entered.resolve(); return heldWork.promise; },
    page: async () => { throw new Error('unexpected page'); }, record: async () => { throw new Error('unexpected raw'); },
  });
  const earlyJob = early.project('fragment', 1, 100, '{}');
  await entered.promise;
  const earlyDisposed = early.dispose();
  await new Promise(resolve => setImmediate(resolve));
  heldWork.resolve(projected);
  assert.equal(await earlyJob, null);
  await earlyDisposed;
  assert.equal(earlyCancels, 1, 'a completed early release must not be repeated when work answers');
});
test('giant record preparation streams prefixes and exact raw ranges despite field order and split Unicode', () => {
  const body = '<system-reminder>' + '中😀'.repeat(25000) + 'NEEDLE';
  const binary = 'A'.repeat(180000);
  const file = '\t路径\n'.repeat(13000);
  // Discriminators follow the large values. The scanner preserves structure,
  // not a guessed provider/field order, and retains no complete large string.
  const raw = JSON.stringify({ files: [['a.txt', file]], images: [['image/png', binary]],
    text: body, turn: 'local-turn', kind: 'prompt' }) + '\n';
  const bytes = new TextEncoder().encode(raw);
  const parser = recordScaffold(17, 'fixture');
  const widths = [1, 2, 3, 7, 4093, 65536];
  for (let at = 0, step = 0; at < bytes.length; step++) {
    const end = Math.min(bytes.length, at + widths[step % widths.length]);
    parser.push(bytes.subarray(at, end), 17 + at); at = end;
  }
  const prepared = parser.finish(17 + bytes.length);
  assert.equal(new TextEncoder().encode(prepared.json).length <= 64 * 1024, true);
  assert.equal(prepared.json.length < 2000, true);
  const skeleton = JSON.parse(prepared.json);
  assert.equal(skeleton.kind, 'prompt');
  assert.equal(skeleton.turn, 'local-turn');
  assert.equal(skeleton.text.startsWith('<system-reminder>'), true);
  assert.equal(prepared.json.includes('NEEDLE'), false);
  assert.equal(prepared.strings.length, 3);
  const originals = prepared.strings.map(range => JSON.parse(new TextDecoder().decode(bytes.subarray(range.start - 17, range.end - 17))));
  assert.deepEqual(originals, [file, binary, body]);
  assert.equal(prepared.strings.every(range => Object.keys(range).sort().join(',') === 'end,marker,prefix,start'), true);
  assert.throws(() => parser.push(new Uint8Array(), 17 + bytes.length), /retired/);
});
test('the record lexer validates escape and grammar boundaries and fails budgets explicitly', () => {
  for (const raw of [String.raw`{"value":"中😀\ud83d\ude03\n\t\\\"","n":-1.25e+2,"other":[true,false,null,{},[]]}`,
    ' {"duplicate":1,"duplicate":2} ', '"plain"', '[0,-0,1e2]']) {
    const bytes = new TextEncoder().encode(raw), parser = recordScaffold(0, 'small');
    for (let at = 0; at < bytes.length; at++) parser.push(bytes.subarray(at, at + 1), at);
    assert.deepEqual(JSON.parse(parser.finish(bytes.length).json), JSON.parse(raw));
  }
  for (const raw of ['[1,]', '{"a":1,}', '{"a" 1}', '{"a":01}', 'true false', String.raw`"\x"`, String.raw`"\ud800"`, '{']) {
    const bytes = new TextEncoder().encode(raw), parser = recordScaffold(0, 'bad');
    assert.throws(() => { parser.push(bytes, 0); parser.finish(bytes.length); });
  }
  const incomplete = recordScaffold(0, 'utf8');
  const bytes = Uint8Array.from([0x22, 0xe4, 0xb8]);
  incomplete.push(bytes, 0);
  assert.throws(() => incomplete.finish(bytes.length));
  const discontinuous = recordScaffold(1, 'gap');
  assert.throws(() => discontinuous.push(new Uint8Array([0x7b]), 2), /contiguous/);
  const oversized = recordScaffold(0, 'chunk');
  assert.throws(() => oversized.push(new Uint8Array(65537), 0), /chunk.*budget/);
  const many = new TextEncoder().encode(JSON.stringify(Array.from({ length: 129 }, () => 'x'.repeat(1025))));
  const limited = recordScaffold(0, 'ranges');
  assert.throws(() => { for (let at = 0; at < many.length; at += 65536) limited.push(many.subarray(at, at + 65536), at); limited.finish(many.length); }, /too many/);
  const structure = new TextEncoder().encode(JSON.stringify(Object.fromEntries(Array.from({ length: 8000 }, (_, i) => [`key${i}`, 0]))));
  const metadata = recordScaffold(0, 'structure');
  assert.throws(() => { for (let at = 0; at < structure.length; at += 65536) metadata.push(structure.subarray(at, at + 65536), at); metadata.finish(structure.length); }, /scaffold budget/);
  const key = new TextEncoder().encode(JSON.stringify({ ['\u0000'.repeat(12000)]: 1 }));
  const keys = recordScaffold(0, 'keys');
  const stringify = JSON.stringify;
  let constructed = 0;
  JSON.stringify = (...args) => { constructed++; return stringify(...args); };
  try {
    assert.throws(() => { for (let at = 0; at < key.length; at += 65536) keys.push(key.subarray(at, at + 65536), at); }, /key.*scaffold budget/);
    assert.equal(constructed, 0, 'escaped key budget must fail before constructing its JSON string');
  } finally { JSON.stringify = stringify; }
});
test('the second pass shares that lexer and pauses a decoded match without buffering its remaining body', () => {
  const raw = String.raw`"前\ud83d\ude03\nNEEDLE中😀tail"`;
  const bytes = new TextEncoder().encode(raw);
  const emitted = [];
  let pause = true;
  const decoder = decodeRecordString(100, (char, from, to, start, end) => {
    emitted.push({ char, from, to, start, end });
    if (pause && char === 'N') { pause = false; return false; }
    return true;
  });
  decoder.push(bytes, 100);
  assert.equal(decoder.pending(), true);
  assert.equal(emitted.map(atom => atom.char).join(''), '前😃\nN');
  assert.throws(() => decoder.push(new Uint8Array(), 100 + bytes.length), /not been consumed/);
  // The illegal extra push retires that reader. Re-run a legitimate pause
  // to prove resume separately, without accepting a poisoned decoder.
  const matching = literalMatcher(query('😃\nneedle'));
  const matches = [];
  const second = decodeRecordString(100, (char, _from, _to, start, end) => {
    for (const range of matching.feed(char, 1).ranges) matches.push({ ...range, lastRawStart: start, lastRawEnd: end });
    return false;
  });
  second.push(bytes, 100);
  while (second.pending()) second.resume();
  second.finish(100 + bytes.length);
  assert.equal(matches.length, 1);
  assert.deepEqual([matches[0].from, matches[0].to], [1, 10]);
  const unicode = emitted.find(atom => atom.char === '😃');
  assert.equal(new TextDecoder().decode(bytes.subarray(unicode.start - 100, unicode.end - 100)), String.raw`\ud83d\ude03`);
  const notString = decodeRecordString(0, () => true);
  assert.throws(() => notString.push(new TextEncoder().encode('{}'), 0), /not a JSON string/);
});
test('giant projected templates stream original strings, escaped pretty input and cross-block matches', async () => {
  const content = 'head中😀' + 'x'.repeat(170000) + 'NEEDLE' + '\n'.repeat(2000) + 'tail';
  const raw = JSON.stringify({ hidden: 'NEEDLE'.repeat(12000), body: content, second: 'NEXT' });
  const bytes = new TextEncoder().encode(raw), start = 123;
  const ref = { start, end: start + bytes.length, cursor: 'original', item: null, missing_start: false, missing_end: false };
  const reads = [];
  const io = {
    record: async (cursor, from) => {
      assert.equal(cursor, 'joined'); reads.push(from);
      const data = bytes.subarray(from - start, Math.min(from - start + 65536, bytes.length));
      return { offset: from, data: Buffer.from(data).toString('base64'), next: from + data.length < ref.end ? from + data.length : null };
    },
    project: async (_cursor, first, end, scaffold) => {
      assert.deepEqual([first, end], [ref.start, ref.end]);
      const value = scaffold ? JSON.parse(scaffold) : null;
      return { record: { ...ref, cursor: 'joined' }, transforms: [], complete: true,
        entries: value ? [text('projection:0', value.body + '\n' + value.second)] : [] };
    },
  };
  const scan = findRecord(query('needle'), ref, 'before', io);
  const first = await scan.next();
  assert.equal(first.done, false); assert.equal(first.value.from, content.indexOf('NEEDLE'));
  assert.equal(first.value.record.cursor, 'joined'); assert.equal(first.value.snippet.includes('NEEDLE'), true);
  assert.deepEqual(await scan.next(), { done: true, value: true });
  assert.equal(reads.length >= Math.ceil(bytes.length / 65536) + 1, true, 'normalization and body reads both use bounded original chunks');
  const crossing = findRecord(query('tail\nnext'), ref, 'before', io);
  assert.equal((await crossing.next()).value.from, content.length - 4);
  await crossing.return();
  const prettyIO = { ...io, project: async (_cursor, _first, _end, scaffold) => ({ record: { ...ref, cursor: 'joined' }, transforms: [], complete: true,
    entries: scaffold ? [note('projection:0', { sessionUpdate: 'tool_call', toolCallId: 'c', title: 'Call', rawInput: { text: JSON.parse(scaffold).body } })] : [] }) };
  const escaped = findRecord(query(String.raw`NEEDLE\n\n`), ref, 'before', prettyIO);
  assert.equal((await escaped.next()).done, false, 'pretty raw input searches its actual escaped displayed spelling');
  await escaped.return();
  const absent = findRecord(query('hidden'), ref, 'before', io);
  assert.deepEqual(await absent.next(), { done: true, value: true }, 'JSON keys never become searchable body text');
});
test('normalizer facts decode one encoded tool input and preserve invalid-input fallback', async () => {
  const command = 'echo ' + '中😀'.repeat(22000) + ' COMMAND_NEEDLE';
  const argumentsText = JSON.stringify({ hidden: 'HIDDEN_NEEDLE'.repeat(10000), command });
  const make = (argumentsText, failInner = false) => {
    const bytes = new TextEncoder().encode(JSON.stringify({ payload: { arguments: argumentsText } }));
    const ref = { start: 0, end: bytes.length, cursor: 'encoded-tool-input', item: null, missing_start: false, missing_end: false };
    let projections = 0;
    return { ref, io: {
      record: async (_cursor, from) => {
        if (failInner && projections === 1) throw new Error('source changed during encoded preparation');
        const data = bytes.subarray(from, from + 65536);
        return { offset: from, data: Buffer.from(data).toString('base64'), next: from + data.length < bytes.length ? from + data.length : null };
      },
      project: async (_cursor, _start, _end, scaffold) => {
        if (!scaffold) return { record: ref, entries: [], transforms: [], complete: false };
        projections++;
        let input = JSON.parse(scaffold).payload.arguments, parsed = false;
        try { input = JSON.parse(input); parsed = true; } catch { /* actual normalizer's string fallback */ }
        return { record: ref, complete: true, transforms: [{ kind: 'json_string', pointer: '/payload/arguments', parsed }],
          entries: [note('projection:0', { sessionUpdate: 'tool_call', toolCallId: 'c', title: 'Tool', rawInput: input })] };
      },
    }, projections: () => projections };
  };
  const found = make(argumentsText);
  const scan = findRecord(query('command_needle'), found.ref, 'before', found.io);
  const hit = await scan.next();
  assert.equal(hit.done, false); assert.equal(hit.value.from, command.indexOf('COMMAND_NEEDLE'));
  assert.deepEqual(await scan.next(), { done: true, value: true });
  assert.equal(found.projections(), 2, 'selected string is prepared then passed back through the same normalizer');
  const hidden = make(argumentsText);
  assert.deepEqual(await findRecord(query('HIDDEN_NEEDLE'), hidden.ref, 'before', hidden.io).next(), { done: true, value: true },
    'a command-only displayed input must not search another encoded JSON field');
  const fallback = make('not JSON ' + 'x'.repeat(150000) + ' FALLBACK_NEEDLE');
  const raw = findRecord(query('fallback_needle'), fallback.ref, 'before', fallback.io);
  assert.equal((await raw.next()).done, false);
  assert.deepEqual(await raw.next(), { done: true, value: true });
  assert.equal(fallback.projections(), 1, 'invalid inner syntax retains the exact original string fallback');
  const changed = make(argumentsText, true);
  await assert.rejects(findRecord(query('needle'), changed.ref, 'before', changed.io).next(), /source changed during encoded/);
});
test('normalizer output policy trims Unicode whitespace and searches only its visible UTF-8 prefix', async () => {
  const stream = async function* (text) { yield* text; };
  assert.equal(await limitedToolOutput(stream('1234567\u3000 \tZ'), 8, ' CUT'), '1234567 CUT', 'a later short whitespace must not jump over the first UTF-8 cut boundary');
  assert.equal(await limitedToolOutput(stream('\uFEFFhead \u0085'), 16, ' CUT'), '\uFEFFhead', 'Rust trim keeps BOM and removes NEL');
  const output = ' \u0085' + '中😀'.repeat(12000) + ' HIDDEN_TAIL_NEEDLE  ';
  const bytes = new TextEncoder().encode(JSON.stringify({ content: output }));
  assert.equal(bytes.length > 65536, true, 'the output actually exceeds the inline record boundary');
  const ref = { start: 0, end: bytes.length, cursor: 'bounded-tool-output', item: null, missing_start: false, missing_end: false };
  const io = {
    record: async (_cursor, from) => {
      const data = bytes.subarray(from, from + 65536);
      return { offset: from, data: Buffer.from(data).toString('base64'), next: from + data.length < bytes.length ? from + data.length : null };
    },
    project: async (_cursor, _start, _end, scaffold) => ({ record: ref, complete: true,
      transforms: [{ kind: 'tool_output', item: 7, max_bytes: 16384, suffix: '\n… visible cut' }],
      entries: scaffold ? [note('projection:7', { sessionUpdate: 'tool_call_update', toolCallId: 'call',
        content: [{ type: 'content', content: { type: 'text', text: JSON.parse(scaffold).content } }] })] : [] }),
  };
  const head = findRecord(query('中😀'), ref, 'before', io);
  assert.equal((await head.next()).value.from, 0, 'Rust White_Space trim includes NEL'); await head.return();
  assert.deepEqual(await findRecord(query('HIDDEN_TAIL_NEEDLE'), ref, 'before', io).next(), { done: true, value: true });
  assert.equal((await findRecord(query('visible cut'), ref, 'before', io).next()).done, false, 'the existing marked cut suffix is visible text');
});
test('context and full-part copy share the normalized source stream, with an explicit copy limit', async () => {
  const body = 'start ' + '中😀'.repeat(25000) + ' NEEDLE tail';
  const bytes = new TextEncoder().encode(JSON.stringify({ body }));
  const ref = { start: 0, end: bytes.length, cursor: 'copy-source', item: null, missing_start: false, missing_end: false };
  const io = {
    page: async () => { throw new Error('giant copy must use its exact original reference'); },
    record: async (_cursor, from) => {
      const data = bytes.subarray(from, from + 65536);
      return { offset: from, data: Buffer.from(data).toString('base64'), next: from + data.length < bytes.length ? from + data.length : null };
    },
    project: async (_cursor, _start, _end, scaffold) => ({ record: ref, transforms: [], complete: true,
      entries: scaffold ? [text('projection:0', JSON.parse(scaffold).body)] : [] }),
  };
  const at = body.indexOf('NEEDLE');
  const hit = { before: 'before', entry: '0:0', part: 0, from: at, to: at + 6, snippet: '', record: ref };
  const context = await historyFindAction('context', hit, io);
  assert.equal(context.complete, false); assert.equal(context.text.includes('NEEDLE'), true);
  assert.equal(context.text.slice(hit.from - context.from, hit.to - context.from), 'NEEDLE');
  assert.equal(new TextEncoder().encode(context.text).length < 2048, true);
  await assert.rejects(historyFindAction('copy', hit, io), error => error.message === 'too_large');
});
test('original-record export preserves bytes across UTF-8 boundaries and aborts partial targets', async () => {
  const bytes = new TextEncoder().encode('中😀'.repeat(30000));
  const reference = { cursor: 'export-source', start: 100, end: bytes.length + 100 };
  const writes = [];
  let closed = 0, aborted = 0, reads = 0;
  const source = { record: async (cursor, from) => {
    reads++; assert.equal(cursor, 'export-source');
    const data = bytes.subarray(from - 100, from - 100 + 65536);
    return { offset: from, data: Buffer.from(data).toString('base64'), next: from + data.length < reference.end ? from + data.length : null };
  } };
  const target = { write: async data => writes.push(Buffer.from(data)), close: async () => { closed++; }, abort: async () => { aborted++; } };
  await exportHistoryRecord(source, reference, target, new AbortController().signal);
  assert.equal(Buffer.concat(writes).equals(Buffer.from(bytes)), true); assert.equal(closed, 1); assert.equal(aborted, 0);
  assert.equal(writes.every(chunk => chunk.length <= 65536), true);
  const stop = new AbortController(); reads = 0; writes.length = 0;
  await assert.rejects(exportHistoryRecord(source, reference, { ...target, write: async data => { writes.push(Buffer.from(data)); stop.abort(); } }, stop.signal), /cancelled/);
  assert.equal(reads, 1); assert.equal(closed, 1); assert.equal(aborted, 1);
  await assert.rejects(exportHistoryRecord({ record: async () => ({ offset: 100, data: 'eA==', next: null }) }, reference, target, new AbortController().signal), /continuation/);
  assert.equal(aborted, 2);
});
test('raw export finds both physical boundaries without parsing or retaining all fragments', async () => {
  const ref = (start, end, missing_start, missing_end, cursor) => ({ start, end, missing_start, missing_end, cursor, item: null });
  const basis = ref(100, 200, true, true, 'basis');
  const calls = [];
  const io = { page: async (cursor, newer) => {
    calls.push([cursor, newer]);
    const piece = !newer ? cursor === 'basis' ? ref(50, 100, true, true, 'left') : ref(0, 50, false, true, 'start')
      : cursor === 'basis' ? ref(100, 200, true, true, 'basis') : ref(200, 300, true, false, 'end');
    return {...page([], [piece]), newer: cursor === 'basis' ? 'next' : 'end', has_more: cursor === 'basis'};
  }, project: async (cursor, start, end, scaffold) => {
    assert.deepEqual([cursor, start, end, scaffold], ['end', 0, 300, null]);
    return { record: ref(0, 300, true, true, 'joined') };
  } };
  const result = await completeHistoryRecord(io, basis, new AbortController().signal);
  assert.deepEqual(calls, [['basis', false], ['left', false], ['basis', true], ['next', true]]);
  assert.deepEqual([result.start, result.end, result.cursor, result.missing_start, result.missing_end], [0, 300, 'joined', false, false]);
  const malformedButWhole = ref(0, 11, false, false, 'invalid-json');
  assert.equal(await completeHistoryRecord({page: () => { throw new Error('do not parse a known original'); }, project: () => { throw new Error('no body projection'); }}, malformedButWhole, new AbortController().signal), malformedButWhole);
});
test('record completion accepts a fragment that became a parsed inline message', async () => {
  const whole = {start: 100, end: 240, cursor: 'whole', missing_start: false, missing_end: false, item: 0};
  const parsed = {...text('parsed', 'The complete reply'), record: whole};
  for (const fragment of [
    {...whole, end: 160, cursor: 'streaming-prefix', missing_end: true, item: null},
    {...whole, start: 160, cursor: 'page-suffix', missing_start: true, item: null},
  ]) {
    const calls = [];
    const result = await completeHistoryRecord({
      page: async (cursor, newer) => {
        calls.push([cursor, newer]);
        return {...page([parsed]), references: []};
      },
      project: async (_cursor, start, end) => {
        assert.equal(_cursor, 'whole', 'joining uses the fresh cursor that observed the completed record');
        assert.deepEqual([start, end], [100, 240]);
        return {record: whole};
      },
    }, fragment, new AbortController().signal);
    assert.deepEqual([result.start, result.end, result.missing_start, result.missing_end, result.item],
      [100, 240, false, false, null]);
    assert.deepEqual(calls, [[fragment.cursor, fragment.missing_end]]);
  }
});
test('forward record lookup can replay a proven prefix before reaching the requested fragment end', async () => {
  const start = 100;
  const ref = (from, end, missingEnd = true) => ({start: from, end, item: null, cursor: String(end), missing_start: from !== start, missing_end: missingEnd});
  const basis = ref(start, 550);
  const pages = [ref(start, 250), ref(250, 400), ref(start, 550), ref(550, 700, false)];
  const calls = [];
  const result = await completeHistoryRecord({
    page: async (cursor, newer) => {
      calls.push([cursor, newer]);
      const piece = pages[calls.length - 1];
      return {...page([], [piece]), newer: 'page-' + calls.length, has_more: piece.missing_end};
    },
    project: async (cursor, from, end) => {
      assert.deepEqual([cursor, from, end], ['700', start, 700]);
      return {record: ref(start, 700, false)};
    },
  }, basis, new AbortController().signal);
  assert.deepEqual(calls, [['550', true], ['page-1', true], ['page-2', true], ['page-3', true]]);
  assert.deepEqual([result.start, result.end], [start, 700]);

  for (const invalid of [ref(start, 250), ref(280, 400), ref(250, 400, false), {...ref(250, 400), missing_start: false}]) {
    let reads = 0;
    await assert.rejects(completeHistoryRecord({
      page: async () => {
        assert(++reads <= 2, 'replayed bytes must advance inside the same physical record');
        return {...page([], [reads === 1 ? pages[0] : invalid]), newer: 'page-' + reads, has_more: true};
      }, project: () => assert.fail('unproven records cannot be projected'),
    }, basis, new AbortController().signal), /incomplete/);
    assert.equal(reads, 2);
  }
});
test('raw export rejects reset, unfinished records and cancellation instead of guessing a complete boundary', async () => {
  const basis = {start: 100, end: 200, cursor: 'basis', missing_start: true, missing_end: true, item: null};
  const unused = () => { throw new Error('invalid source must not be projected'); };
  await assert.rejects(completeHistoryRecord({page: async () => ({...page([]), reset: true}), project: unused}, basis, new AbortController().signal), /source changed/);
  await assert.rejects(completeHistoryRecord({page: async () => ({...page([], [{...basis, start: 200, end: 300, missing_start: false}]), has_more: false}), project: unused}, {...basis, missing_start: false}, new AbortController().signal), /incomplete/);
  const waiting = deferred(), entered = deferred(), stop = new AbortController(); let reads = 0;
  const work = completeHistoryRecord({page: async () => { reads++; entered.resolve(); return waiting.promise; }, project: unused}, basis, stop.signal);
  const rejected = assert.rejects(work, /cancelled/);
  await entered.promise; stop.abort(); waiting.resolve(page([])); await rejected;
  assert.equal(reads, 1);
});
test('valid JSON retains only source-proven physical record boundaries', async () => {
  const bytes = new TextEncoder().encode(JSON.stringify({body: 'needle' + 'x'.repeat(70000)}) + '\n');
  const basis = {start: 0, end: bytes.length, cursor: 'basis', missing_start: false, missing_end: false, item: null};
  const io = {record: async (_cursor, from) => {const data = bytes.subarray(from, from + 65536);return {offset: from, data: Buffer.from(data).toString('base64'), next: from + data.length < bytes.length ? from + data.length : null};},
    project: async (_cursor, _start, _end, scaffold) => ({record: {...basis, cursor: 'joined', missing_start: true, missing_end: true}, transforms: [], complete: true, entries: scaffold ? [text('projection:0', JSON.parse(scaffold).body)] : []}),
  };
  for (const known of [true, false]) {
    const scanner = findRecord(query('needle'), {...basis, missing_start: !known, missing_end: !known}, 'before', io);
    const result = await scanner.next();
    assert.equal(result.done, false);
    assert.deepEqual([result.value.record.missing_start, result.value.record.missing_end], [!known, !known]);
    await scanner.return();
  }
});
test('overlapping deferred fragments share one projection and only proven empty slots are reused',()=>{
 const part=(start,end,missing_start,missing_end,item=null)=>({start,end,missing_start,missing_end,item,cursor:'source-'+start});
 const first=part(20,80,false,true),middle=part(60,120,true,true),last=part(80,140,true,false);
 const after=part(140,160,false,false),sibling=part(20,80,false,true,1);
 const slots=historyRecordSlots([], [first,sibling,middle,last,after]);
 assert.deepEqual(slots.flat(),[first,sibling,after]);
 const empty=emptyHistoryRecords();
 empty.remember(first);
 assert(!empty.has(first),'a fragment is never proof of empty output');
 empty.remember(part(20,140,false,false,0));
 assert(empty.has({...middle,item:0}));
 assert(!empty.has(first),'one empty slot cannot suppress a whole record');
 assert(!empty.has(sibling));assert(!empty.has(after));
 empty.remember(part(20,140,false,false));
 assert(empty.has(first));assert(empty.has(sibling));assert(empty.has(last));
 assert(!empty.has(part(20,180,false,false)),'an extended record must be inspected again');
});
test('confirmed bookkeeping records are silent and unsupported projections differ from failed reads',async()=>{
 const bytes=new TextEncoder().encode('{"type":"compacted","payload":{"message":"state"}}');
 const ref={cursor:'complete-empty',start:0,end:bytes.length,missing_start:false,missing_end:false,item:null};
 let known=true;
 const source={
  page:async()=>{throw Error('unexpected paging');},
  record:async(_cursor,from)=>({offset:from,next:null,data:Buffer.from(bytes.subarray(from)).toString('base64')}),
  project:async()=>({record:ref,complete:known,entries:[],transforms:[]}),
 };
 assert.deepEqual(await presentHistoryRecord(source,ref,new AbortController().signal),[]);
 assert.deepEqual(await presentHistoryRecord(source,{...ref,item:0},new AbortController().signal),[]);
 const signal=new AbortController().signal;
 await assert.rejects(presentHistoryRecord({...source,record:async()=>{throw Error('PRIVATE network context');}},ref,signal),
   error=>error.constructor.name==='HistoryReadError');
 const missing={...source,page:async()=>({entries:[],references:[],encoded_bytes:32,has_more:false,newer:'end'})};
 await assert.rejects(presentHistoryRecord(missing,{...ref,missing_end:true},signal),error=>historyRecordFailure(error)==='partial');
 const deep=Buffer.from('['.repeat(129)+'0'+']'.repeat(129));
 const deepRef={...ref,end:deep.length};
 const nested={...source,project:async()=>({record:deepRef,complete:false,entries:[],transforms:[]}),record:async()=>({offset:0,next:null,data:deep.toString('base64')})};
 await assert.rejects(presentHistoryRecord(nested,deepRef,signal),error=>historyRecordFailure(error)==='limit');
 const publicDiagnostic={...source,project:async()=>({record:ref,complete:true,transforms:[],entries:[
   {key:'projection:0',starts_message:true,record:null,frame:{kind:'diagnostic',severity:'warning',text:'Public warning'}}]})};
 const [diagnostic]=await presentHistoryRecord(publicDiagnostic,ref,signal);
 assert.deepEqual([diagnostic.who,diagnostic.text,diagnostic.severity],['sys','Public warning','warning']);
 await assert.rejects(presentHistoryRecord(publicDiagnostic,{...ref,item:7},signal),error=>historyRecordFailure(error)==='unsupported');
 const corrupt={...source,record:async()=>({offset:0,next:null,data:Buffer.alloc(bytes.length,123).toString('base64')})};
 await assert.rejects(presentHistoryRecord(corrupt,ref,signal),error=>historyRecordFailure(error)==='unsupported');
 known=false;
 await assert.rejects(presentHistoryRecord(source,ref,new AbortController().signal),error=>historyRecordFailure(error)==='unsupported');
});
test('semantic original records restore projected image data and text without raw JSON', async()=>{
 const image='abcd'.repeat(20000),message='中文🪷'.repeat(12000);
 const bytes=new TextEncoder().encode(JSON.stringify({image,message}));
 const ref={start:0,end:bytes.length,cursor:'semantic-source',missing_start:false,missing_end:false,item:null};
 const source={
  page:async()=>{throw new Error('whole record does not page');},
  record:async(_cursor,from)=>{const chunk=bytes.subarray(from,from+65536);return {offset:from,data:Buffer.from(chunk).toString('base64'),next:from+chunk.length<bytes.length?from+chunk.length:null};},
  project:async(_cursor,_start,_end,scaffold)=>({record:ref,transforms:[],complete:true,entries:scaffold?[
   note('projection:0',{sessionUpdate:'user_message_chunk',content:{type:'image',mimeType:'image/png',data:JSON.parse(scaffold).image}}),
   text('projection:1',JSON.parse(scaffold).message)]:[]}),
 };
 const items=await presentHistoryRecord(source,ref,new AbortController().signal);
 assert.equal(items.length,2);assert.equal(items[0].who,'resource');assert.equal(items[0].data,image);
 assert.equal(items[1].text,message);assert(!JSON.stringify(items).includes('khor-record-string'));
 await assert.rejects(presentHistoryRecord(source,ref,new AbortController().signal,1024),error=>historyRecordFailure(error)==='limit');
 const stopped=new AbortController();stopped.abort();await assert.rejects(presentHistoryRecord(source,ref,stopped.signal),/取消/);
 const slots=historyRecordSlots([{historyRecords:[{record:{...ref,start:0,end:10,item:0}}]},
  {historyRecords:[{record:{...ref,start:100,end:110,item:0}}]},{}],[{...ref,start:10,end:100}]);
 assert.equal(slots[0].length,0);assert.equal(slots[1].length,1);assert.equal(slots[2].length,0);
});
test('native data URL images restore the exact normalized base64 field',async()=>{
 const image='abcd'.repeat(20000),url='data:image/png;base64,'+image;
 const bytes=new TextEncoder().encode(JSON.stringify({image:url}));
 const ref={start:0,end:bytes.length,cursor:'image-source',missing_start:false,missing_end:false,item:0};
 const source={page:async()=>{throw new Error('whole record does not page');},
  record:async(_cursor,from)=>{const chunk=bytes.subarray(from,from+65536);return {offset:from,data:Buffer.from(chunk).toString('base64'),next:from+chunk.length<bytes.length?from+chunk.length:null};},
  project:async(_cursor,_start,_end,scaffold)=>({record:ref,transforms:[],complete:true,entries:scaffold?[note('projection:0',{sessionUpdate:'user_message_chunk',content:{type:'image',mimeType:'image/png',data:JSON.parse(scaffold).image.split(';base64,')[1]}})]:[]}),
 };
 const items=await presentHistoryRecord(source,ref,new AbortController().signal);
 assert.equal(items[0].data,image);assert(!items[0].data.startsWith('data:'));
});
test('semantic record admission cancels queued reads and releases its retained budget',async()=>{
 const first=await admitHistoryRecord(new AbortController().signal),second=await admitHistoryRecord(new AbortController().signal);
 const stop=new AbortController(),waiting=admitHistoryRecord(stop.signal);const rejected=assert.rejects(waiting,/取消/);stop.abort();await rejected;
 let entered=false;const next=admitHistoryRecord(new AbortController().signal).then(release=>{entered=true;return release;});
 await Promise.resolve();assert.equal(entered,false);first();first();const third=await next;
 const retained=retainHistoryRecord('x'.repeat(24*1024*1024));
 assert.throws(()=>retainHistoryRecord('x'.repeat(16*1024*1024)),/附件较多/);
 retained();retained();const restored=retainHistoryRecord('x'.repeat(24*1024*1024));restored();
 second();third();
});
test('large native tool output applies the producer clipping policy before materializing its body',async()=>{
 const bytes=new TextEncoder().encode(JSON.stringify({output:'x'.repeat(2*1024*1024)}));
 const ref={start:0,end:bytes.length,cursor:'tool-source',missing_start:false,missing_end:false,item:0};
 const source={page:async()=>{throw new Error('whole record does not page');},
  record:async(_cursor,from)=>{const chunk=bytes.subarray(from,from+65536);return {offset:from,data:Buffer.from(chunk).toString('base64'),next:from+chunk.length<bytes.length?from+chunk.length:null};},
  project:async(_cursor,_start,_end,scaffold)=>({record:ref,transforms:[{kind:'tool_output',item:0,max_bytes:16384,suffix:'cut'}],complete:true,entries:scaffold?[note('projection:0',{sessionUpdate:'tool_call_update',toolCallId:'same-tool',status:'completed',content:[{type:'content',content:{type:'text',text:JSON.parse(scaffold).output}}]})]:[]}),
 };
 const items=await presentHistoryRecord(source,ref,new AbortController().signal);
 assert.equal(items[0].id,'same-tool');assert.equal(items[0].status,'completed');assert.equal(items[0].out,'x'.repeat(16384)+'cut');
});
test('native semantic writers retain late ACK ownership and publish only complete bytes',async()=>{
 const begin=deferred(),entered=deferred(),calls=[];
 globalThis.__nativeWriterIO={fileExportBegin:async()=>{calls.push('begin');entered.resolve();await begin.promise;},fileHandoffCancel:async()=>{calls.push('cancel');},fileExportAppend:async()=>{throw new Error('cancelled writer must not append');}};
 const stop=new AbortController(),writer=nativeFileWriter('conversation.md',stop.signal);
 const writing=writer.write(new Uint8Array([1,2,3]));const rejected=assert.rejects(writing,/取消/);
 await entered.promise;stop.abort();assert.deepEqual(calls,['begin']);begin.resolve();await rejected;await writer.abort();
 assert.deepEqual(calls,['begin','cancel']);
 const parts=[],offsets=[];let total=null,saved=false,cancelled=false;
 globalThis.__nativeWriterIO={fileExportBegin:async()=>{},fileExportAppend:async(_id,offset,data)=>{offsets.push(offset);parts.push(Buffer.from(data,'base64'));},fileExportFinish:async(_id,size)=>{total=size;},fileHandoffSave:async()=>{assert.equal(total,70000);saved=true;return true;},fileHandoffCancel:async()=>{cancelled=true;}};
 const complete=nativeFileWriter('attachment.png',new AbortController().signal),bytes=Uint8Array.from({length:70000},(_,index)=>index%251);
 await complete.write(bytes);assert.equal(saved,false);await complete.close();
 assert.deepEqual(offsets,[0,65536]);assert.deepEqual(Buffer.concat(parts),Buffer.from(bytes));assert(saved&&cancelled);
 delete globalThis.__nativeWriterIO;
});
test('native export owns late start ACKs and cancellation through the OS presenter', async () => {
  const ready = { moved: 12, total: 12, ready: true, cancelled: false, error: null };
  const ref = { start: 100, end: 112 };
  const start = deferred(), cleanup = deferred();
  const calls = [];
  const stop = new AbortController();
  let settled = false;
  const pending = exportHistoryToApp({
    start: () => { calls.push('start'); return start.promise; },
    state: async () => { throw new Error('a retired job must not poll'); },
    cancel: () => { calls.push('cancel'); return cleanup.promise; },
    save: async () => { calls.push('save'); return true; },
  }, ref, stop.signal).finally(() => { settled = true; });
  const rejected = assert.rejects(pending, /cancelled/);
  stop.abort(); start.resolve(ready);
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(calls, ['start', 'cancel']);
  assert.equal(settled, false, 'leaving waits for real cleanup of its late job');
  cleanup.resolve(); await rejected;
  const presentation = deferred(), reached = deferred();
  const duringSave = new AbortController(); let cancels = 0;
  const showing = exportHistoryToApp({ start: async () => ready,
    state: async () => { throw new Error('completed job must not poll'); },
    cancel: async () => { cancels++; },
    save: () => { reached.resolve(); return presentation.promise; },
  }, ref, duringSave.signal);
  const showingRejected = assert.rejects(showing, /cancelled/);
  await reached.promise; duringSave.abort(); presentation.resolve(true); await showingRejected;
  assert.equal(cancels, 1, 'abort and finally share one cancellation');
  assert.equal(await exportHistoryToApp({ start: async () => ready, state: async () => ready,
    cancel: async () => { throw new Error('successful presentation must not cancel'); }, save: async () => false,
  }, ref, new AbortController().signal), false, 'dismissed Save panel is not reported as a completed export');
});
test('repeated cached raw ranges still yield the worker task queue within one scan budget', async () => {
  const bytes = new TextEncoder().encode(JSON.stringify({ body: 'x'.repeat(12000) }));
  const ref = { start: 0, end: bytes.length, cursor: 'cached', item: null, missing_start: false, missing_end: false };
  let taskRan = false, reads = 0;
  const timer = setTimeout(() => { taskRan = true; }, 0);
  const io = {
    record: async () => { reads++; return { offset: 0, data: Buffer.from(bytes).toString('base64'), next: null }; },
    project: async (_cursor, _start, _end, scaffold) => ({ record: ref, transforms: [], complete: true,
      entries: scaffold ? [text('projection:0', Array.from({ length: 64 }, () => JSON.parse(scaffold).body).join('\n'))] : [] }),
  };
  try {
    assert.deepEqual(await findRecord(query('absent'), ref, 'before', io).next(), { done: true, value: true });
    assert.equal(reads, 1, 'all repeated body visits deliberately reuse the same original chunk');
    assert.equal(taskRan, true, 'cached-range scans must service cancellation tasks before finishing');
  } finally { clearTimeout(timer); }
});
test('media survives viewport retirement and revisits without restarting source IO',async()=>{
 let loads=0,finish,signal;
 const load=async stop=>{loads++;signal=stop;return new Promise(resolve=>{finish=resolve})};
 const first=acquireHistoryMedia('media-viewport-revisit',load);await Promise.resolve();first.release();
 const next=acquireHistoryMedia('media-viewport-revisit',load);assert.equal(loads,1);assert.equal(signal.aborted,false);
 const body={id:'image',title:'Image',kind:'other',status:'completed',media:[{kind:'image',data:'QUJD',mime:'image/png'}]};finish(body);
 assert.equal(await next.promise,body);next.release();const revisit=acquireHistoryMedia('media-viewport-revisit',load);
 assert.equal(await revisit.promise,body);assert.equal(loads,1);revisit.release();
 let tries=0;const failure=acquireHistoryMedia('media-retry',async()=>{tries++;throw Error('offline')});await assert.rejects(failure.promise,/offline/);failure.release();
 const retry=acquireHistoryMedia('media-retry',async()=>{tries++;return body});assert.equal(await retry.promise,body);assert.equal(tries,2);retry.release();
});
test('unused media work and stalled media reads retire with a retryable error',async()=>{
 const timeout=globalThis.setTimeout,clear=globalThis.clearTimeout,timers=new Map();let serial=0;
 globalThis.setTimeout=(fn,ms)=>{const id=++serial;timers.set(id,{fn,ms});return id};globalThis.clearTimeout=id=>timers.delete(id);
 try{for(const [key,delay]of [['media-deadline',60000],['media-abandoned',15000]]){
  let signal;const lease=acquireHistoryMedia(key,async stop=>{signal=stop;return new Promise(()=>{})});await Promise.resolve();
  const rejected=assert.rejects(lease.promise,error=>error.constructor.name==='HistoryReadError');if(delay===15000)lease.release();
  const timer=[...timers.values()].find(timer=>timer.ms===delay);assert(timer);timer.fn();await rejected;assert.equal(signal.aborted,true);lease.release();
 }assert.equal(timers.size,0,'Retired source work leaves no deadline timers');}finally{globalThis.setTimeout=timeout;globalThis.clearTimeout=clear}
});
test('decoded media revisits obey their separate bounded cache',async()=>{
 const data='QUJD'.repeat(500000),body={id:'image',media:[{kind:'image',data,mime:'image/png'}]};let firstLoads=0;
 const load=async()=>{firstLoads++;return body};let first=acquireHistoryMedia('media-cache-first',load);await first.promise;first.release();
 for(let i=0;i<7;i++){const lease=acquireHistoryMedia('media-cache-'+i,async()=>body);await lease.promise;lease.release()}
 first=acquireHistoryMedia('media-cache-first',load);await first.promise;assert.equal(firstLoads,2,'The oldest unmounted large image is evicted');first.release();
});
test('media previews read each original chunk once with bounded lookahead', async () => {
  const data='QUJD'.repeat(300000),raw={notification:{update:{sessionUpdate:'tool_call',toolCallId:'image',title:'Image',kind:'other',status:'completed',content:[{type:'content',content:{type:'image',mimeType:'image/png',data}}]}}};
  const bytes=Buffer.from(JSON.stringify(raw)+'\n'),ref={start:0,end:bytes.length,cursor:'media',item:0,missing_start:false,missing_end:false};
  let reads=0,active=0,peak=0,cooperated=false;const timer=setTimeout(()=>{cooperated=true},0);
  const source={page:async()=>{throw Error('complete source needs no page')},record:async(_cursor,from)=>{
    reads++;active++;peak=Math.max(peak,active);await new Promise(resolve=>setTimeout(resolve,1));active--;
    const end=Math.min(from+65536,bytes.length);return {offset:from,next:end<bytes.length?end:null,data:bytes.subarray(from,end).toString('base64')};
  },project:async(_cursor,_start,_end,scaffold)=>({record:ref,entries:scaffold?[note('projection:0',JSON.parse(scaffold).notification.update)]:[],transforms:[],complete:!!scaffold})};
  try{const result=await presentHistoryRecord(source,ref,new AbortController().signal,undefined,undefined,false,true);
    assert.equal(result[0].media[0].data,data);assert(reads<=Math.ceil(bytes.length/65536),'The scaffold and selected media reuse original chunks');
    assert(peak>1&&peak<=4,'Latency is overlapped within four source reads');assert(cooperated,'Large media decoding yields to UI tasks');
  }finally{clearTimeout(timer)}
});
test('giant searches expose source errors and incomplete structure, with no full text fallback', async () => {
  const ref = { start: 0, end: 2, cursor: 'raw', item: null, missing_start: false, missing_end: false };
  const io = { project: async (_c, _s, _e, scaffold) => ({ record: ref, transforms: [], complete: false, entries: [] }),
    record: async () => ({ offset: 0, data: Buffer.from('{]').toString('base64'), next: null }) };
  assert.deepEqual(await findRecord(query('x'), ref, 'before', io).next(), { done: true, value: false });
  await assert.rejects(findRecord(query('x'), ref, 'before', { ...io, record: async () => { throw new Error('source changed'); } }).next(), /source changed/);
  await assert.rejects(findRecord(query('x'), ref, 'before', { ...io, record: async () => ({ offset: 1, data: 'e30=', next: null }) }).next(), /range or byte/);
});
const deferred = () => {
  let resolve;
  const promise = new Promise(yes => { resolve = yes; });
  return { promise, resolve };
};
const workerBuilt = await build({ entryPoints: [resolve('src/lib/history-find.worker.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const controllerBuilt = await build({ entryPoints: [resolve('src/lib/history-find.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node', define: { 'import.meta.url': JSON.stringify(pathToFileURL(resolve('src/lib/history-find.ts')).href) } });
const controllerModule = { exports: {} };
Function('module', 'exports', controllerBuilt.outputFiles[0].text)(controllerModule, controllerModule.exports);
const sourceBuilt = await build({ entryPoints: [resolve('src/lib/history-source.ts')], bundle: true,
  write: false, format: 'cjs', platform: 'node' });
const sourceModule = { exports: {} };
Function('module', 'exports', sourceBuilt.outputFiles[0].text)(sourceModule, sourceModule.exports);
const { historyFind } = controllerModule.exports;
const { historySource } = sourceModule.exports;
const ownedWorkers = new Set();
const workerExits = [];
const OriginalWorker = globalThis.Worker;
class BrowserWorker {
  constructor() {
    // Browser transport adapter only: the actual production worker, matcher,
    // and projection execute in a separate Node worker thread unchanged.
    this.worker = new NodeWorker(`const { parentPort } = require('node:worker_threads');
      globalThis.self = { postMessage: value => parentPort.postMessage(value) };
      parentPort.on('message', data => self.onmessage?.({ data }));
      ${workerBuilt.outputFiles[0].text}`, { eval: true });
    ownedWorkers.add(this.worker);
    workerExits.push(new Promise(resolve => this.worker.once('exit', () => { ownedWorkers.delete(this.worker); resolve(); })));
    this.worker.on('message', data => this.onmessage?.({ data }));
    this.worker.on('error', error => this.onerror?.({ message: String(error) }));
  }
  postMessage(message) { this.worker.postMessage(message); }
  terminate() { void this.worker.terminate(); }
}
globalThis.Worker = BrowserWorker;
test('actual worker resumes a source page and disposal cancels its old read without revival', async () => {
  const waiting = deferred();
  const entered = deferred();
  const results = [];
  const cancelled = [];
  let leases = 0;
  const source = historySource('binding', {
    begin: async () => `lease${++leases}`,
    cancel: async key => { cancelled.push(key); },
    page: async (_binding, key, before) => {
      if (before === null) return page([text('1:0', 'needle '.repeat(70))]);
      assert.equal(before, 'older-source-cursor');
      entered.resolve(key);
      return waiting.promise;
    },
    record: () => { throw new Error('normal search must not expand raw records'); },
  });
  let arrived = deferred();
  const reader = historyFind(source, query('needle'), state => {
    results.push(state);
    if (!state.busy) arrived.resolve(state);
  });
  try {
    reader.start();
    assert.equal((await arrived.promise).hits.length, 32);
    arrived = deferred(); reader.next();
    assert.equal((await arrived.promise).hits.length, 32);
    arrived = deferred(); reader.next();
    const third = await arrived.promise;
    assert.equal(third.hits.length, 6);
    assert.equal(third.scannedPages, 1);
    reader.next();
    const lease = await entered.promise;
    const cleanup = reader.dispose();
    const published = results.length;
    waiting.resolve({ ...page([text('stale:0', 'needle')]), older: null });
    assert.deepEqual(await cleanup, { failures: 0, lastError: null });
    assert.equal(cancelled.includes(lease), true);
    assert.equal(results.length, published);
  } finally {
    waiting.resolve({ ...page([]), older: null });
    await reader.dispose();
  }
});
test('actual worker joins fragmented source ranges and resumes giant hits through owned RPC leases', async () => {
  const body = '中😀' + ('needle ' + 'x'.repeat(3000)).repeat(70);
  const bytes = new TextEncoder().encode(JSON.stringify({ hidden: 'needle'.repeat(5000), body }));
  const middle = Math.floor(bytes.length / 2);
  const ref = { start: 0, end: bytes.length, item: null, cursor: 'joined', missing_start: false, missing_end: false };
  const calls = [], cancelled = [];
  let leases = 0, arrived = deferred(), last;
  const source = historySource('giant-binding', {
    begin: async () => `giant${++leases}`, cancel: async key => { cancelled.push(key); },
    page: async (_id, _key, before) => before === null
      ? { ...page([], [{ ...ref, start: middle, cursor: 'right-fragment', missing_start: true }]), older: 'left-page' }
      : { ...page([], [{ ...ref, end: middle, cursor: 'left-fragment', missing_end: true }]), older: null },
    project: async (_id, key, cursor, start, end, scaffold) => {
      calls.push(['project', key, cursor, start, end]);
      assert.deepEqual([start, end], [0, bytes.length]);
      return { record: ref, transforms: [], complete: true, entries: scaffold ? [text('projection:7', JSON.parse(scaffold).body)] : [] };
    },
    record: async (_id, _key, cursor, from) => {
      assert.equal(cursor, 'joined'); calls.push(['record', from]);
      const data = bytes.subarray(from, from + 65536);
      return { offset: from, data: Buffer.from(data).toString('base64'), next: from + data.length < bytes.length ? from + data.length : null };
    },
  });
  const reader = historyFind(source, query('needle'), state => {
    last = state; if (!state.busy && (state.hits.length || state.done || state.error)) arrived.resolve(state);
  });
  try {
    reader.start();
    const first = await arrived.promise;
    assert.equal(first.error, null); assert.equal(first.hits.length, 32);
    assert.equal(first.scannedPages, 2); assert.equal(first.hits[0].entry, '0:7');
    arrived = deferred(); reader.next(); const second = await arrived.promise;
    arrived = deferred(); reader.next(); const third = await arrived.promise;
    assert.deepEqual([first.hits.length, second.hits.length, third.hits.length], [32, 32, 6]);
    assert.deepEqual([...first.hits, ...second.hits, ...third.hits].map(hit => hit.from), Array.from({ length: 70 }, (_, i) => 3 + i * 3007));
    assert.equal(third.done, true); assert.equal(third.complete, true);
    assert.equal(calls.filter(call => call[0] === 'project').length, 2);
    for (const call of calls.filter(call => call[0] === 'project')) assert.equal(cancelled.filter(key => key === call[1]).length, 1);
    const cleanup = await reader.dispose(); assert.equal(cleanup.failures, 0);
    const count = calls.length; await reader.next(); assert.equal(calls.length, count);
  } finally { await reader.dispose(); }
});
test('a changed raw source clears already displayed giant search hits', async () => {
  const bytes = new TextEncoder().encode(JSON.stringify({ body: 'needle '.repeat(32) + 'x'.repeat(150000) + 'needle' }));
  const ref = { start: 0, end: bytes.length, cursor: 'changed-record', item: null, missing_start: false, missing_end: false };
  let changed = false, arrived = deferred();
  const source = historySource('changing-raw', {
    begin: async () => crypto.randomUUID(), cancel: async () => {},
    page: async () => ({ ...page([], [ref]), older: null }),
    project: async (_id, _key, _cursor, _start, _end, scaffold) => ({ record: ref, transforms: [], complete: true,
      entries: scaffold ? [text('projection:0', JSON.parse(scaffold).body)] : [] }),
    record: async (_id, _key, _cursor, from) => {
      if (changed) throw new Error('source changed while reading');
      const data = bytes.subarray(from, from + 65536);
      return { offset: from, data: Buffer.from(data).toString('base64'), next: from + data.length < bytes.length ? from + data.length : null };
    },
  });
  const reader = historyFind(source, query('needle'), state => { if (state.hits.length || state.error) arrived.resolve(state); });
  try {
    reader.start(); assert.equal((await arrived.promise).hits.length, 32);
    changed = true; arrived = deferred(); reader.next();
    const failed = await arrived.promise;
    assert.match(failed.error, /source changed/); assert.deepEqual(failed.hits, []); assert.equal(failed.complete, false);
  } finally { await reader.dispose(); }
});
test('actual giant worker disposal cancels a held raw read without posting late matches', async () => {
  const entered = deferred(), held = deferred(), cancelled = [], states = [];
  const ref = { start: 0, end: 200000, item: null, cursor: 'raw', missing_start: false, missing_end: false };
  let lease = 0;
  const source = historySource('giant-cancel', {
    begin: async () => `cancel${++lease}`, cancel: async key => { cancelled.push(key); },
    page: async () => ({ ...page([], [ref]), older: null }),
    project: async () => ({ record: ref, entries: [], transforms: [], complete: false }),
    record: async (_id, key) => { entered.resolve(key); return held.promise; },
  });
  const reader = historyFind(source, query('needle'), state => states.push(state));
  try {
    reader.start(); const key = await entered.promise;
    const closing = reader.dispose(); const count = states.length;
    held.resolve({ offset: 0, data: Buffer.from('"needle"').toString('base64'), next: null });
    await closing;
    assert.equal(cancelled.filter(value => value === key).length, 1);
    assert.equal(states.length, count);
  } finally { held.resolve(null); await reader.dispose(); }
});
test('actual worker context and copy re-read the source independently of the rendered cache', async () => {
  let changed = false, arrived = deferred(), last;
  const reads = [];
  const body = 'source context NEEDLE 原文';
  const source = historySource('action-binding', {
    begin: async () => crypto.randomUUID(), cancel: async () => {},
    page: async (_id, _key, cursor) => {
      reads.push(cursor);
      assert.equal(cursor === null || cursor === 'exclusive-source-fence', true);
      return { ...page([text('17:0', body)]), older: null, reset: changed };
    },
    record: async () => { throw new Error('normal source part does not require raw expansion'); },
  });
  const reader = historyFind(source, query('needle'), state => { last = state; if (state.hits.length || state.error) arrived.resolve(state); });
  try {
    reader.start(); const first = await arrived.promise, hit = first.hits[0];
    assert.equal((await reader.inspect(hit, 'context')).text, body);
    const copy = await reader.inspect(hit, 'copy');
    assert.equal(copy.text, body); assert.equal(copy.complete, true);
    assert.deepEqual(reads, [null, 'exclusive-source-fence', 'exclusive-source-fence']);
    changed = true;
    await assert.rejects(reader.inspect(hit, 'context'), /source_changed/);
    assert.deepEqual(last.hits, []);
    await assert.rejects(reader.inspect(hit, 'copy'), /no longer active/);
  } finally { await reader.dispose(); }
});
test('source replacement stops the real worker and never presents the new page as old matches', async () => {
  const arrived = deferred();
  const source = historySource('binding', {
    begin: async () => 'replacement-lease', cancel: async () => {},
    page: async () => ({ ...page([text('new:0', 'needle')]), reset: true }),
    record: () => { throw new Error('unexpected raw read'); },
  });
  const reader = historyFind(source, query('needle'), state => { if (state.reset) arrived.resolve(state); });
  try {
    reader.start();
    const reset = await arrived.promise;
    assert.equal(reset.reset, true);
    assert.equal(reset.complete, false);
    assert.deepEqual(reset.hits, []);
  } finally { await reader.dispose(); }
  const invalid = deferred();
  let last;
  const stopped = historyFind(historySource('binding', {
    begin: async () => { throw new Error('invalid query must never begin IO'); },
    cancel: async () => {}, page: async () => { throw new Error('unexpected page IO'); },
    record: async () => { throw new Error('unexpected raw IO'); },
  }), query('x'.repeat(257)), state => { last = state; if (state.error) invalid.resolve(); });
  try {
    await invalid.promise;
    await stopped.start();
    assert.equal(last.busy, false);
  } finally { await stopped.dispose(); }
});
const selectedChecks = only ? checks.filter(([name]) => name === only) : checks;
assert.equal(selectedChecks.length > 0, true, 'the selected history search fixture must exist');
try {
  await Promise.race([
    (async () => { for (const [name, run] of selectedChecks) { await run(); console.log('PASS', name); } })(),
    new Promise((_, reject) => { const timer = setTimeout(() => reject(new Error('history find fixture exceeded 10s')), 10_000); timer.unref(); }),
  ]);
} finally {
  for (const worker of ownedWorkers) await worker.terminate();
  await Promise.all(workerExits);
  globalThis.Worker = OriginalWorker;
}
assert.equal(ownedWorkers.size, 0);
console.log(`${selectedChecks.length} source-backed history find checks passed; actual worker threads, no browser/native-normalization claim`);
