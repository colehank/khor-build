import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { resolve } from 'node:path';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
const built = await build({ stdin: { contents: ['history-window', 'history-source', 'history-reader', 'history-record', 'history-paint','history-turns','history-message', 'acp-view','chat-media','history-readable-export','history-page-cache','history-viewport','history-message-cache','history-tools'].map(name => `export * from './${name}';`).join('\n'), resolveDir: resolve('src/lib'), loader: 'ts' }, bundle: true, write: false, format: 'cjs', platform: 'node' });
const module = { exports: {} };
Function('module', 'exports', built.outputFiles[0].text)(module, module.exports);
const { HISTORY_CACHE_LIMITS: LIMITS, EMPTY_HISTORY_WINDOW: EMPTY, receiveHistoryPage: receive, historyEntries, historySource, historyReader, decodeRecordSection, paintHistory, projectHistory, projectAcp, retainHistoryIdentity, historyReferenceBetween, historyContributionPoint, historyContributionPresent } = module.exports;
// Read the production AgentContent prop itself: this counterexample must fail
// on the old overall-tail rule rather than on a missing helper/export.
const chatSource = ts.createSourceFile('ChatView.tsx', readFileSync(resolve('src/views/ChatView.tsx'),'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
let streamingExpression, awaitingReplyExpression, controlFold;
function findStreaming(node) {
  if(ts.isFunctionDeclaration(node)&&node.name?.text==='eat')controlFold=node.getText(chatSource);
  if (ts.isVariableDeclaration(node) && node.name.getText(chatSource) === 'awaitingReply') {
    awaitingReplyExpression = node.initializer?.getText(chatSource);
  }
  if ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && node.tagName.getText(chatSource) === 'AgentContent') {
    const prop = node.attributes.properties.find(prop => ts.isJsxAttribute(prop) && prop.name.getText(chatSource) === 'streaming');
    streamingExpression = prop?.initializer?.expression?.getText(chatSource);
  }
  ts.forEachChild(node, findStreaming);
}
findStreaming(chatSource);
assert(controlFold,'production control fold exists');
const eatControl=Function(ts.transpileModule(controlFold,{compilerOptions:{target:ts.ScriptTarget.ES2022}}).outputText+';return eat;')();
{
 const rows=[],ask={kind:'ask',ask:99,title:'Confirm',options:[['allow','Allow']]};
 assert.equal(eatControl(rows,ask,false),true);
 assert.equal(eatControl(rows,structuredClone(ask),false),false);
 assert.equal(rows.length,1,'reattachment repeats one control rather than another clickable card');
 eatControl(rows,{kind:'answered',ask:99,option:'allow'},false);
 eatControl(rows,ask,false);assert.equal(rows[0].answer,'allow','repeated ask never reopens a completed decision');
 eatControl(rows,{...ask,ask:100},false);assert.equal(rows.length,2,'different pending requests stay independent');
}
assert(streamingExpression, 'production AgentContent streaming prop exists');
assert(awaitingReplyExpression, 'production streaming state exists');
const streamAt = (painted, entries, controls, flags = {}) => {
  const items = [...painted, ...controls], item = painted.at(-1), i = painted.length - 1;
  const latestBody = module.exports.latestHistoryBody?.(painted, entries) ?? null;
  return Function('inTurn','still','history','item','i','items','latestBody',
    `const awaitingReply = (${awaitingReplyExpression}); return (${streamingExpression});`)(
    flags.inTurn ?? true, flags.still ?? false, {window:{latest:flags.latest ?? true}}, item, i, items, latestBody);
};
const note = (sessionUpdate, extra = {}) => ({ kind: 'note', update: { update: { sessionUpdate, ...extra } } });
const entry = (key, text = key) => ({ key, starts_message: true, record: null, frame: note('agent_message_chunk', { content: { type: 'text', text } }) });
const page = (key, { count = 1, bytes = 100, older = `before:${key}`, newer = `after:${key}`, more = false, reset = false, refs = [] } = {}) => ({ entries: Array.from({ length: count }, (_, i) => entry(`${key}:${i}`)), older, newer, has_more: more, reset, references: refs, encoded_bytes: bytes });
// Background fill must not turn a live reader into an old-history reader
// when tiny streamed pages fill the bounded cache. Real upward input may.
{
 const full={...EMPTY,pages:Array.from({length:LIMITS.pages},(_,i)=>page(String(i))),latest:true};
 assert.equal(module.exports.canPrefetchOlder(full,true),false);
 assert.equal(module.exports.canPrefetchOlder(full,true,true),true);
 assert.equal(module.exports.canPrefetchOlder(full,false),true);
 assert.equal(module.exports.canPrefetchOlder({...full,pages:[page('short')]},true),true);
}
const deferred = () => { let resolve, reject; const promise = new Promise((yes, no) => { resolve = yes; reject = no; }); return { promise, resolve, reject }; };
const flush = () => new Promise(resolve => setImmediate(resolve));
const checks = [];
{
  const first = {...entry('old', 'Previous answer'), at_ms: 1800000000000};
  const turn = {key:'finished', starts_message:true, record:null, frame:{kind:'turn', stop:'EndTurn'}};
  const start = {...entry('start', 'New '), at_ms: 1800000001000};
  const chunk = {...entry('chunk', 'answer'), starts_message:false, at_ms: 1800000002000};
  const previous = projectHistory([first, turn, start]);
  const appended = projectHistory([first, turn, start, chunk], [], previous);
  assert.strictEqual(appended.items[0], previous.items[0], 'streaming reuses the earlier projected message');
  assert.equal(previous.items.at(-1).text, 'New ', 'the prior projection stays unchanged');
  assert.deepEqual(appended.items, paintHistory([first, turn, start, chunk]));
  assert.equal(appended.items.at(-1).text, 'New answer');
  assert.equal(appended.items.at(-1).atMs, start.at_ms, 'streamed messages keep their first recorded time');
  for (const entries of [[start, chunk], [entry('older'), first, turn, start, chunk], [first, turn, entry('start', 'Reset '), chunk]]) {
    assert.deepEqual(projectHistory(entries, [], appended).items, paintHistory(entries), 'eviction, prepend and changed input refold the window');
  }
  const refs = [{start: 10, end: 15, item: 0}];
  assert.deepEqual(projectHistory([first, turn, start, chunk], refs, appended).items, paintHistory([first, turn, start, chunk], refs), 'new source references can change grouping');
}
const test = (name, run) => checks.push([name, run]);
test('repeated live tool starts keep one invocation until a new user or turn', () => {
 const out=[];const start={sessionUpdate:'tool_call',toolCallId:'same',title:'Read',rawInput:{command:'cat a'}};
 module.exports.applyAcpUpdate(out,start);module.exports.applyAcpUpdate(out,{...start,status:'in_progress'});
 assert.equal(out.length,1);assert.equal(out[0].status,'in_progress');
 out.push({who:'boundary'});module.exports.applyAcpUpdate(out,{...start,status:'completed'});assert.equal(out.filter(x=>x.who==='tool').length,1);
 out.push({who:'boundary',turn:'EndTurn'});module.exports.applyAcpUpdate(out,start);assert.equal(out.filter(x=>x.who==='tool').length,2);
 out.push({who:'user',text:'Next'});module.exports.applyAcpUpdate(out,start);assert.equal(out.filter(x=>x.who==='tool').length,3);
});
test('tool details merge explicit presence across canonical updates',()=>{
 const frame=(body,index)=>({key:'x:'+index,starts_message:false,record:null,frame:note(body.sessionUpdate,body)});
 const items=paintHistory([
  frame({sessionUpdate:'tool_call',toolCallId:'a',rawInput:{command:'ls'},content:[{type:'diff',path:'a',oldText:'old',newText:'new'}]},0),
  frame({sessionUpdate:'tool_call_update',toolCallId:'a',rawOutput:'output'},1),
  frame({sessionUpdate:'tool_call_update',toolCallId:'a',status:'completed'},2),
 ]);
 assert(items[0].toolChange.output);assert(items[0].toolChange.content);
 const merged=module.exports.mergeHistoryTool({...items[0],out:'stale'},items[0]);
 assert.equal(merged.out,'output');assert.equal(merged.diff.next,'new');
 const cleared=paintHistory([frame({sessionUpdate:'tool_call',toolCallId:'a',content:[]},0),frame({sessionUpdate:'tool_call_update',toolCallId:'a',status:'completed'},1)])[0];
 assert.equal(module.exports.mergeHistoryTool(merged,cleared).diff,null);
 assert.equal(module.exports.mergeHistoryTool(merged,cleared).out,null);
});
test('only a complete turn folds its tools and intermediate text before the final answer', () => {
 const prompt = {...entry('prompt'), at_ms: 1000, frame: note('user_message_chunk', {content: {type:'text',text:'question'}})};
 const tool = {...entry('tool'), starts_message:false, frame: note('tool_call', {toolCallId:'read', kind:'read', status:'completed'})};
 const progress = {...entry('progress', 'Checking the file'),frame:note('agent_message_chunk',{content:{type:'text',text:'Checking the file'},_meta:{'io.khor.message':{source:'codex-app-server',kind:'commentary'}}})};
 const final = entry('answer', 'The requested result');
 const turn = {...entry('turn'), at_ms: 39000, frame:{kind:'turn', stop:'EndTurn'}};
 const feed = [prompt, progress, tool, final, turn];
 const work = list => module.exports.completedHistoryWork(projectHistory(list).steps);
 assert.deepEqual(work(feed), [{keys:['progress:0','tool:0'],elapsed:38000}]);
 assert.deepEqual(work(feed.slice(0,-1)), []);
 assert.deepEqual(work(feed.slice(1)), []);
 assert.deepEqual(work([prompt, progress, tool, final, {...turn, frame:{kind:'turn',stop:'Cancelled'}}]), []);
 assert.deepEqual(work([prompt, progress, final, tool, turn]), []);
 assert.deepEqual(work([prompt, progress, tool, final, {...turn, at_ms:undefined}]), [{keys:['progress:0','tool:0'],elapsed:undefined}]);
});
test('canonical active body is independent of retained live permission and optimistic suffixes', () => {
  const done = {key:'opaque-finished',starts_message:true,record:null,frame:{kind:'turn',stop:'EndTurn'}};
  const thought = {...entry('opaque-current'), starts_message:false, frame:note('agent_thought_chunk',
    {content:{type:'text',text:Array.from({length:15},(_,i)=>`流式思考 ${i}。`).join('\n\n')}})};
  const entries = [done,thought], painted = paintHistory(entries);
  const controls = [{who:'ask',ask:99,title:'Still awaiting permission',options:[['allow','Allow']],answer:null},
    {who:'user',text:'Unconfirmed optimistic draft',token:'draft'}];
  assert.equal(streamAt(painted,entries,controls),true,'ACTIVE_CANONICAL_BODY: retained controls cannot steal streaming from canonical thought');
  assert.equal(controls.length,2,'both permission and optimistic suffix remain represented');
  assert.equal(streamAt(painted,entries,controls,{inTurn:false}),false);
  assert.equal(streamAt(painted,entries,controls,{still:true}),false);
  assert.equal(streamAt(painted,entries,controls,{latest:false}),false);
  assert.equal(module.exports.latestHistoryBody(painted,[...entries,done]),null,'ended old body must not reopen before next-turn content exists');
  const gap={key:'opaque-gap',starts_message:true,record:null,frame:{kind:'capture_gap',opening:'unknown',interrupted:true}};
  assert.equal(module.exports.latestHistoryBody(paintHistory([...entries,gap]),[...entries,gap]),null);
  assert.equal(module.exports.latestHistoryBody(painted,[]),null,'missing contribution facts do not authorize old history activity');
  assert.equal(module.exports.latestHistoryBody(painted,[{...thought,key:'different-source'}]),null);
  assert.equal(module.exports.latestHistoryBody(painted,entries),painted[0]);
});
test('page eviction retains reload endpoints', () => {
  let w = receive(EMPTY, page(String(LIMITS.pages+1)), 'tail');
  for (let i = LIMITS.pages; i >= 0; i--)
    w = receive(w, page(String(i)), 'older');
  assert.equal(w.pages.length, LIMITS.pages);
  assert.equal(w.older, 'before:0');
  assert.equal(w.newer, 'after:'+(LIMITS.pages-1));
  assert.equal(w.latest, false);
  w = receive(w, page(String(LIMITS.pages)), 'newer');
  assert.equal(w.older, 'before:1');
});
test('prefetch identity advances with each opaque history cursor',()=>{
 const w=receive(EMPTY,page('tail'),'tail');
 const first=module.exports.historyPrefetchTarget(w,true,true,true);
 const next=module.exports.historyPrefetchTarget({...w,older:'opaque:second'},true,true,true);
 assert.deepEqual(first,{direction:'older',cursor:'before:tail'});
 assert.deepEqual(next,{direction:'older',cursor:'opaque:second'});
 assert.notEqual(first.direction+':'+first.cursor,next.direction+':'+next.cursor,'permission true cannot substitute for a cursor');
 assert.equal(module.exports.historyPrefetchTarget(w,false,true,true),null);
 assert.equal(module.exports.historyPrefetchTarget({...w,latest:false},false,true,false),null,'A positioned history read does not page toward either edge without reading intent');
});
test('a newly painted boundary row counts before WebKit updates the virtual offset', () => {
  const before = {row: '1536', distance: 142, height: 16752};
  const after = {row: '1472', distance: 142, height: 14204};
  assert.equal(module.exports.historyEdgeUnchanged(before, after), false);
  assert.equal(module.exports.historyEdgeUnchanged(before, {...after, row: before.row}), true);
  assert.equal(module.exports.historyEdgeUnchanged(before, {...before, height: before.height + 160}), false);
});
test('scrolling toward newer history wins when both paging edges are visible', () => {
  const w = receive(EMPTY, page('middle', { more: true }), 'tail');
  assert.deepEqual(module.exports.historyPrefetchTarget(w, true, true, false, false, true),
    { direction: 'newer', cursor: 'after:middle' });
  assert.deepEqual(module.exports.historyPrefetchTarget(w, true, true, false, true),
    { direction: 'older', cursor: 'before:middle' });
  assert.equal(module.exports.historyPrefetchTarget({...w,latest:true},true,true,true,false,true),null,
    'Reaching latest while scrolling down must not reverse direction and fetch older pages');
  assert.equal(module.exports.historyPrefetchTarget(w,true,true,false),null,
    'Layout changes cannot choose a paging direction for a history reader');
});
test('returning from a positioned read reuses the still-warm live tail', async () => {
  let state;
  const calls = [];
  const source = { page: async cursor => {
    calls.push(cursor);
    return cursor ? page('middle', {more: true}) : page('tail');
  }, dispose: async () => ({failures: 0, lastError: null}) };
  const reader = historyReader(source, next => {state = next;}, () => true, {schedule: () => 0, cancel: () => {}});
  await reader.start();
  const tail = state.window;
  await reader.at('before:middle');
  assert.equal(state.window.latest, false);
  await reader.latest(true);
  assert.equal(state.window, tail);
  assert.deepEqual(calls, [null, 'before:middle']);
  await reader.dispose();
});
test('contiguous streamed short pages retain a viewport-sized history within the existing budget',()=>{
 const chunk=(from,to)=>({entries:Array.from({length:to-from},(_,i)=>entry(String(from+i))),references:[],
  older:from?`at:${from}`:null,newer:`at:${to}`,has_more:false,reset:false,encoded_bytes:(to-from)*100});
 let w=receive(EMPTY,chunk(396,400),'tail');
 for(let from=392;from>=0;from-=4)w=receive(w,chunk(from,from+4),'older');
 assert.equal(w.latest,true,'Small wire pages must not discard latest history while room remains');
 assert.equal(historyEntries(w).length,400,'Capacity is measured in content, not the server page count');
 assert.equal(w.older,null);assert.equal(w.newer,'at:400');assert(w.pages.length<=8);
 for(let entry=0;entry<400;entry++)assert.equal(module.exports.historyResumeCursor(w,String(entry)),`at:${Math.floor(entry/4)*4+4}`,'Packed content retains every original wire-page resume point');
 for(const retained of w.pages)assert(retained.entries.length<=128&&retained.encoded_bytes<=512*1024);
 const middle=receive(w,chunk(400,404),'newer');assert.equal(historyEntries(middle).length,404);assert.equal(middle.older,null);
 const separated=receive(receive(EMPTY,page('tail'),'tail'),page('unrelated'),'older');
 assert.equal(separated.pages.length,2,'Opaque cursors must prove contiguity before combining cached pages');
});
test('native before and after cursor encodings join only through their completed request',()=>{
 const tail=page('tail',{older:'opaque-before-record-B'}),older=page('older',{newer:'opaque-after-record-A'});
 const w=receive(EMPTY,tail,'tail');
 assert.equal(receive(w,older,'older').pages.length,2,'Cursor strings alone do not prove this native boundary');
 const joined=receive(w,older,'older',w.older);
 assert.equal(joined.pages.length,1,'The serialized reader request proves adjacency without decoding opaque cursor positions');
 assert.deepEqual(historyEntries(joined).map(e=>e.key),['older:0','tail:0']);
 assert.equal(joined.older,'before:older');assert.equal(joined.newer,'after:tail');
 assert.equal(module.exports.historyResumeCursor(joined,'older:0'),'opaque-after-record-A');
 assert.equal(module.exports.historyResumeCursor(joined,'tail:0'),'after:tail');
 assert.equal(receive(w,older,'older','another-request').pages.length,2,'A stale or unrelated request does not authorize a merge');
 const next=page('next',{older:'opaque-before-record-C'});
 const after=receive(w,next,'newer',w.newer);assert.equal(after.pages.length,1);
 assert.equal(after.older,w.older);assert.equal(after.newer,'after:next');
});
test('packed history still evicts at the original entry budget and exposes a reload cursor',()=>{
 const chunk=(from,to)=>({entries:Array.from({length:to-from},(_,i)=>entry(String(from+i))),references:[],
  older:from?`at:${from}`:null,newer:`at:${to}`,has_more:false,reset:false,encoded_bytes:(to-from)*100});
 const end=LIMITS.entries+88;let w=receive(EMPTY,chunk(end-4,end),'tail');
 for(let from=end-8;from>=0;from-=4)w=receive(w,chunk(from,from+4),'older');
 assert(historyEntries(w).length<=LIMITS.entries);assert.equal(historyEntries(w)[0].key,'0');
 assert.equal(w.latest,false);assert.notEqual(w.newer,'at:'+end);assert.notEqual(w.newer,null);
 assert(w.pages.length<=LIMITS.pages);assert(w.pages.reduce((n,p)=>n+p.encoded_bytes,0)<=LIMITS.bytes);
});
test('following a growing logical message replaces its previous body and resume cursor',()=>{
  const growing = (i, includePrompt=false) => {
    const entries = [...(includePrompt ? [entry('previous')] : []), entry('stable', 'x'.repeat(20000)+i)];
    const response = {...page('stable'), entries, older:includePrompt ? null : 'at:'+i, newer:'at:'+(i+1)};
    response.encoded_bytes = new TextEncoder().encode(JSON.stringify(response)).length+10;
    return response;
  };
  let w=receive(EMPTY,growing(0,true),'tail');
  for(let i=1;i<=200;i++) w=receive(w,growing(i),'newer',w.newer);
  assert.deepEqual(historyEntries(w).map(e=>e.key),['previous','stable'],'updates cannot evict messages that still fit');
  assert.equal(historyEntries(w)[1].frame.update.update.content.text,'x'.repeat(20000)+'200');
  assert.equal(module.exports.historyResumeCursor(w,'stable'),'at:201','resume opens the latest admitted version');
  assert.equal(w.pages.flatMap(p=>p.entries).length,2,'retain only one full copy of a growing body');
  assert(w.pages.flatMap(p=>p.checkpoints??[]).length<=2,'replaced checkpoints cannot grow indefinitely');
  assert(w.pages.reduce((n,p)=>n+p.encoded_bytes,0)<22000,'only retained bodies and cursor metadata consume the byte budget');
});
test('complete message paging preserves physical control records between text blocks', async () => {
  const {readHistoryMessage}=module.exports;
  const content=(start,end,text)=>({...entry(start+':0',text),record:{start,end,item:0,cursor:'raw',missing_start:false,missing_end:false},
    message:{start:0,end:70,block_end:end,cursor:'begin'}});
  const control=(start,tag)=>({...content(start,start+10,''),starts_message:false,message:null,
    frame:{kind:'note',update:{update:{sessionUpdate:tag}}}});
  const tags=['available_commands_update','current_mode_update','config_option_update','session_info_update','usage_update'];
  const rows=[content(0,10,'first'),...tags.map((tag,i)=>control(10*(i+1),tag)),content(60,70,'last')];
  const fetch=(list,signal)=>({page:async cursor=>{
    const i=cursor==='begin'?0:Number(cursor);
    if(signal && i===2)signal.abort();
    return {...page('body'),entries:[list[i]],newer:String(i+1)};
  }});
  const range=rows[0].message;
  const signal=new AbortController().signal;
  assert.equal(await readHistoryMessage(fetch(rows),range,signal),'firstlast');
  for(const replacement of [control(20,'tool_call'),control(20,'future_event'),
    {...control(20,tags[1]),record:{...rows[2].record,end:19}},
    {...control(20,tags[1]),record:{...rows[2].record,missing_end:true}}]){
    const wrong=[...rows];wrong[2]=replacement;
    await assert.rejects(readHistoryMessage(fetch(wrong),range,signal),/range changed/);
  }
  const controller=new AbortController();
  await assert.rejects(readHistoryMessage(fetch(rows,controller),range,controller.signal),/cancelled/);
});
test('a logical message larger than the entire scrolling cache hydrates and copies from either edge', async () => {
  const {readHistoryMessage} = module.exports;
  const blockCount = 90, end = blockCount * 100;
  const pieces = Array.from({length:blockCount},(_,i)=>String(i).padStart(4,'0')+'a'.repeat(32700)+'界');
  const row = i => ({
    ...entry(String(i*100)+':0',pieces[i]), starts_message:i===0,
    record:{start:i*100,end:i*100+10,item:0,missing_start:false,missing_end:false,cursor:'raw:'+i},
    message:{start:0,end,block_end:(i+1)*100,cursor:'from:0'},
  });
  const group = (start,count) => {
    const entries=Array.from({length:count},(_,i)=>row(start+i));
    return {...page('segment'),entries,older:start?'from:'+start:null,newer:'from:'+(start+count),
      encoded_bytes:count*33000,has_more:start+count<blockCount};
  };
  const source={page:async(cursor,forward)=>{
    assert.equal(forward,true);const start=Number(cursor.split(':')[1]);
    return group(start,Math.min(3,blockCount-start));
  }};
  const signal=new AbortController().signal;
  for(const start of [0,39,87]){
    const [painted]=paintHistory(group(start,3).entries);
    assert.equal(painted.historyKey,'0:0:0','same bubble identity regardless of visible block');
    assert.equal(painted.message.from,start*100);
    assert.equal(await readHistoryMessage(source,painted.message.range,signal),pieces.join(''));
  }
  const bad={page:async()=>({...group(0,2),entries:[row(0),row(2)]})};
  await assert.rejects(readHistoryMessage(bad,row(0).message,signal),/range changed/);
  const split=paintHistory([entry('prologue','before'),row(4),row(5),{...entry('epilogue','after'),starts_message:false}]);
  assert.deepEqual(split.map(i=>i.text),['before',pieces[4]+pieces[5],'after']);
});
test('indexed coverage replaces an intervening legacy raw suffix in either reading direction', () => {
  const block=(start,end,text,coverage)=>({...entry(start+':0',text),starts_message:false,
    record:{start,end,item:0,missing_start:false,missing_end:false,cursor:'raw:'+start},
    ...(coverage ? {source_end:coverage} : {})});
  const packet=(entries,tag)=>({...page(tag),entries});
  const a=block(0,10,'A',10), b=block(10,20,'B'), c=block(20,30,'C'), abcd=block(0,10,'ABCD',40);
  const trace=(w)=>paintHistory(historyEntries(w)).map(x=>x.text);
  let w=receive(EMPTY,packet([a],'a'),'tail');
  w=receive(w,packet([b,c],'legacy'),'newer',w.newer);
  assert.deepEqual(trace(w),['ABC']);
  w=receive(w,packet([abcd],'current'),'newer',w.newer);
  assert.deepEqual(trace(w),['ABCD']);
  for(const direction of ['older','newer']){
    const thinner=receive(w,packet([block(0,10,'A'),b,c],'old-peer'),direction,
      direction==='newer'?w.newer:w.older);
    assert.deepEqual(trace(thinner),['ABCD']);
  }
});
test('an ordinary message becomes one indexed bubble as it crosses the first block boundary', () => {
  const before = {...entry('0:0','A'), starts_message:false,
    record:{start:0,end:10,item:0,missing_start:false,missing_end:false,cursor:'raw:0'}};
  const range = {start:0,end:50,cursor:'first-block',block_end:40};
  const first = {...before,frame:entry('0:0','ABCD').frame,starts_message:true,message:range,source_end:40};
  const second = {...entry('40:0','E'),starts_message:false,record:{...before.record,start:40,end:50},
    message:{...range,block_end:50},source_end:50};
  const initial=receive(EMPTY,{...page('before'),entries:[before]},'tail');
  const next=receive(initial,{...page('extended'),entries:[first,second]},'newer',initial.newer);
  const items=paintHistory(historyEntries(next));
  assert.deepEqual(items.map(item=>item.text),['ABCDE']);
  assert.deepEqual(items[0].message,{range:second.message,from:0,contiguous:true});
  assert.equal(items[0].historyKey,'0:0:0');
});
test('frame and byte caps independently evict', () => {
  let w = EMPTY;
  for (let i = 0; i < LIMITS.entries/128+1; i++)
    w = receive(w, page(String(i), { count: 128 }), i ? 'newer' : 'tail');
  assert.equal(historyEntries(w).length, LIMITS.entries);
  w = EMPTY;
  for (let i = 0; i < LIMITS.bytes/(512*1024)+1; i++)
    w = receive(w, page(String(i), { bytes: 512 * 1024 }), i ? 'newer' : 'tail');
  assert.equal(w.pages.length, LIMITS.bytes/(512*1024));
  assert.equal(w.pages.reduce((n, p) => n + p.encoded_bytes, 0), LIMITS.bytes);
  assert.throws(() => receive(w, page('bad', { bytes: 512 * 1024 + 1 }), 'newer'));
});
test('empty older progress survives newer page', () => {
  let w = receive(EMPTY, page('base'), 'tail');
  w = receive(w, page('scan', { count: 0, older: null }), 'older');
  w = receive(w, page('append'), 'newer');
  assert.equal(w.older, null);
});
test('empty newer progress survives older page', () => {
  let w = receive(EMPTY, page('base'), 'tail');
  w = receive(w, page('scan', { count: 0, newer: 'advanced' }), 'newer');
  w = receive(w, page('old'), 'older');
  assert.equal(w.newer, 'advanced');
});
test('reset clears old-generation keys and references', () => {
  let w = receive(EMPTY, page('same', { refs: [{ start: 0, end: 5, item: null, cursor: 'old' }] }), 'tail');
  w = receive(w, page('same', { reset: true }), 'newer');
  assert.equal(w.pages.length, 1);
  assert.deepEqual(w.pages[0].references, []);
  assert.equal(historyEntries(w).length, 1);
});
test('source-proven hidden fragments retain raw boundaries across pages, packing, and reset', () => {
  const ref = (start,end,missing_start,missing_end) => ({start,end,missing_start,missing_end,item:null,cursor:'raw-'+start});
  const first=ref(20,40,false,true), middle=ref(40,60,true,true), last=ref(60,90,true,false), publicRecord=ref(90,100,false,false);
  const older={...page('one',{refs:[first]}),source_bytes:150};
  const proof={start:20,end:90};
  const center={...page('two',{refs:[middle]}),source_bytes:150,hidden:[proof]};
  const newer={...page('three',{refs:[last,publicRecord]}),source_bytes:150};
  let window=receive(EMPTY,older,'tail');
  assert.deepEqual(module.exports.historyReferences(window),[first],'old owners still expose unclassified content');
  window=receive(window,center,'newer',window.newer);
  window=receive(window,newer,'newer',window.newer);
  assert.equal(window.pages.length,1,'wire pages packed');
  assert.deepEqual(window.pages[0].references,[first,middle,last,publicRecord],'raw boundary proofs stay available');
  assert.deepEqual(module.exports.historyReferences(window),[publicRecord]);
  assert.deepEqual(module.exports.historyReferences({...window,pages:[older,center,newer]}),[publicRecord]);
  const reset=receive(window,{...older,reset:true},'newer');
  assert.deepEqual(module.exports.historyReferences(reset),[first]);
  for (const hidden of [[{start:-1,end:90}], [{start:20,end:151}], [{start:21,end:90}], [null]]) {
    assert.deepEqual(module.exports.historyDisplayPage({...older,hidden}).references,[first]);
  }
});
test('growing unfinished reference replaces prior page', () => {
  const ref = end => ({ start: 0, end, item: null, missing_start: false, missing_end: true, cursor: String(end) });
  let w = receive(EMPTY, page('raw', { count: 0, refs: [ref(10)] }), 'tail');
  for (let end = 20; end < 1000; end += 10)
    w = receive(w, page('raw', { count: 0, refs: [ref(end)] }), 'newer');
  assert.equal(w.pages.length, 1);
  assert.equal(w.pages[0].references[0].end, 990);
  assert.equal(w.older, 'before:raw');
});
test('parsed messages retire their earlier fragments while retaining unrelated record items', () => {
  const fragment = {start: 100, end: 150, item: null, missing_start: false, missing_end: true, cursor: 'partial'};
  const whole = {...fragment, end: 200, item: 0, missing_end: false, cursor: 'complete'};
  const separate = {...whole, item: 1, cursor: 'unexpanded-tool'};
  const message = {...entry('complete'), record: whole};
  let w = receive(EMPTY, page('partial', {count: 0, refs: [fragment, separate]}), 'tail');
  w = receive(w, {...page('complete'), entries: [message]}, 'newer');
  assert.deepEqual(module.exports.historyReferences(w), [separate]);
  assert.deepEqual(historyEntries(w), [message]);
});
test('an indexing page is retried at the same position using a fresh lease', async () => {
  const calls=[],expected=page('complete');
  let count=0;
  const source=historySource('view',{
    begin:async()=>String(++count),cancel:async()=>assert.fail('a completed read has consumed its lease'),
    page:async(id,key,cursor,newer)=>{calls.push({id,key,cursor,newer});return count===1 ? {...page('pending'),indexing:true} : expected;},
  });
  assert.equal(await source.page('source-position',true),expected);
  assert.deepEqual(calls.map(c=>[c.key,c.cursor,c.newer]),[['1','source-position',true],['2','source-position',true]]);
  await source.dispose();
});
test('abort or disposal during index backoff never opens another lease', async () => {
  for(const close of [false,true]){
    let begins=0,indexed=0;const signal=new AbortController();
    const source=historySource('view',{begin:async()=>String(++begins),cancel:async()=>{},
      page:async()=>{indexed++;return {...page('indexing'),indexing:true};}});
    const pending=source.page('fixed',false,signal.signal);await flush();assert.equal(indexed,1);
    if(close)await source.dispose();else signal.abort();
    assert.equal(await pending,null);assert.equal(begins,1);
    await source.dispose();
  }
});
test('dispose cancels pending begin without dispatching IO', async () => {
  const begin = deferred(), calls = [];
  const s = historySource('s', { begin: () => begin.promise, cancel: async (key) => calls.push(['cancel', key]), page: async () => { calls.push(['page']); return page('x'); } });
  const job = s.page(null), disposed = s.dispose();
  begin.resolve('lease');
  assert.equal(await job, null);
  assert.deepEqual(await disposed, { failures: 0, lastError: null });
  assert.deepEqual(calls, [['cancel', 'lease']]);
});
test('global seek retires its own lease and drops a late position on abort', async () => {
  const wire = deferred(), called = deferred(), released = [];
  const source = historySource('view', { begin: async () => 'lease', cancel: async key => released.push(key),
    seek: async (...args) => { called.resolve(args); return wire.promise; } });
  const controller = new AbortController();
  const read = source.seek('version', 0.42, controller.signal);
  assert.deepEqual(await called.promise, ['view', 'lease', 'version', 0.42]);
  controller.abort();
  wire.resolve('position');
  assert.equal(await read, null);
  await source.dispose();
  assert.deepEqual(released, ['lease']);
});

test('reading positions resolve to their prompt even when only a later reply remains mounted',()=>{
 const turns=[2,10,125].map(n=>({entry:n+':0',before:'source-'+n,prompt:String(n)}));
 const at=module.exports.historyTurnAtEntry;
 assert.equal(at(turns,'1:0'),null);
 assert.equal(at(turns,'2:0'),turns[0].entry);
 assert.equal(at(turns,'9:8'),turns[0].entry);
 assert.equal(at(turns,'10:0'),turns[1].entry);
 assert.equal(at(turns,'124:3'),turns[1].entry);
 assert.equal(at(turns,'800:0'),turns[2].entry);
 assert.equal(at([],'800:0'),null);
});
test('turn directory reads metadata pages in order and stops at an already indexed tail after append',async()=>{
  const turn = n => ({entry:n+':0',before:'jump-'+n,prompt:'Question '+n});
  const calls = [], slices = {
    tail: {turns:[turn(4),turn(5)],older:'second'}, second:{turns:[turn(2),turn(3)],older:'first'},
    first:{turns:[turn(1)],older:null}, appended:{turns:[turn(5),turn(6)],older:'should-not-read'}
  };
  let sequence=0;
  const source=historySource('session',{begin:async()=>String(++sequence),cancel:async()=>{},
    turns:async(id,key,cursor,before)=>{
      calls.push({key,cursor,before});
      if(calls.length===1)return {state:'building',turns:[],older:null,snapshot:'tail'};
      return {state:'ready',snapshot:cursor,...slices[before??cursor]};
    },page:()=>assert.fail('the rail must not fetch transcript pages')});
  const signal=new AbortController().signal;
  const first=await module.exports.readTurnDirectory(source,null,[],signal);
  assert.deepEqual(first.turns.map(row=>row.entry),[1,2,3,4,5].map(n=>n+':0'));
  const append=await module.exports.readTurnDirectory(source,'appended',first.turns,signal);
  assert.deepEqual(append.turns.map(row=>row.before),[1,2,3,4,5,6].map(n=>'jump-'+n));
  assert.deepEqual(calls.map(row=>row.before),[null,null,'second','first',null]);
  assert.deepEqual(calls.map(row=>row.cursor),[null,'tail','tail','tail','appended']);
  assert.equal(new Set(calls.map(row=>row.key)).size,5);
  await source.dispose();
});
test('legacy and cancelled directories never fall back to scanning the transcript',async()=>{
  const legacy=historySource('older owner',{page:()=>assert.fail(),begin:()=>assert.fail()});
  const signal=new AbortController().signal;
  assert.equal((await module.exports.readTurnDirectory(legacy,'snapshot',[],signal)).state,'unsupported');
  await legacy.dispose();
  const started=deferred(), controller=new AbortController();
  let leases=0;
  const building=historySource('session',{begin:async()=>String(++leases),cancel:async()=>{},
    turns:async()=>{started.resolve();return {state:'building',turns:[],older:null};}});
  const result=module.exports.readTurnDirectory(building,'snapshot',[],controller.signal);
  await started.promise;
  controller.abort();
  assert.equal(await result,null);
  assert.equal(leases,1);
  await building.dispose();
});
test('directory and transcript use the exact jump cursor, numeric order, and available reply preview',()=>{
  const known={entry:'123:0',before:'exact',prompt:'附件',reply:'答复'};
  const local={...known,before:'page-boundary',prompt:'附件名称',reply:undefined};
  assert.deepEqual(module.exports.mergeHistoryTurns([known],[local,{entry:'7:0',before:'earlier',prompt:'Hi'}])
    .map(turn=>[turn.entry,turn.before,turn.reply]),[['7:0','earlier',undefined],['123:0','exact','答复']]);
  assert.deepEqual(module.exports.mergeHistoryTurns([known],[local,{...local,entry:'124:0'}],true)
    .map(turn=>turn.entry),['123:0'],'a partial prompt at the beginning of a window cannot add a ghost turn');
  assert(module.exports.turnUsesRecord('123:0',{start:123,item:null}));
  assert(!module.exports.turnUsesRecord('123:1',{start:123,item:0}));
});
test('transport failure cancels lease and preserves original error', async () => {
  const calls = [], failure = new Error('transport');
  const s = historySource('s', { begin: async () => 'key', cancel: async (key) => calls.push(key), page: async () => { throw failure; } });
  await assert.rejects(s.page(null), error => error === failure);
  assert.deepEqual(calls, ['key']);
  assert.equal((await s.dispose()).failures, 0);
});
test('dispose waits for abort cancellation with bounded failure summary', async () => {
  const response = deferred(), cancel = deferred(), controller = new AbortController();
  let cancels = 0;
  const s = historySource('s', { begin: async () => 'key', cancel: () => { cancels++; return cancel.promise; }, page: () => response.promise });
  const job = s.page(null, false, controller.signal);
  await flush();
  controller.abort();
  await flush();
  response.resolve(page('x'));
  assert.equal(await job, null);
  let finished = false;
  const disposal = s.dispose().then(result => { finished = true; return result; });
  await flush();
  assert.equal(finished, false);
  cancel.reject(new Error('x'.repeat(1000)));
  const result = await disposal;
  assert.equal(cancels, 1);
  assert.equal(result.failures, 1);
  assert.equal(result.lastError.length, 512);
});
function fixture(visible = true, watch = true) {
  let canFollow = visible, callback = null;
  const calls = [], changes = [], responses = [];
  const source = historySource('s', { begin: async () => `lease:${calls.length}`, cancel: async (key) => calls.push(['cancel', key]), page: (id, key, cursor, newer) => { calls.push(['page', cursor, newer]); const response = deferred(); responses.push(response); return response.promise; } });
  const reader = historyReader(source, state => changes.push(state), () => canFollow, { schedule: run => { callback = run; return 1; }, cancel: () => { callback = null; } }, watch);
  return { reader, calls, changes, responses, visible: value => { canFollow = value; }, tick: () => { const run = callback; callback = null; run?.(); } };
}
test('returning to a previously read historical cursor does not repeat source IO',async()=>{
 const f=fixture();
 const initial=f.reader.start();await flush();f.responses[0].resolve(page('tail'));await initial;
 const older=f.reader.older();await flush();f.responses[1].resolve(page('left'));await older;
 const revisit=f.reader.at('before:tail');await flush();
 const reads=f.responses.length;
 if(f.responses[2])f.responses[2].resolve(page('left'));
 await revisit;await f.reader.dispose();
 assert.equal(reads,2,'Visited source pages survive outside the two adjacent prefetch slots');
});
test('explicit jumps retain the old viewport until target and following context are ready',async()=>{
 const f=fixture();const start=f.reader.start();await flush();f.responses[0].resolve(page('old'));await start;
 const jump=f.reader.around('target');await flush();f.responses[1].resolve(page('prompt',{newer:'after-prompt'}));await flush();
 assert.equal(f.responses.length,3);assert.equal(historyEntries(f.changes.at(-1).window)[0].key,'old:0');
 f.responses[2].resolve(page('reply'));await jump;
 assert.deepEqual(historyEntries(f.changes.at(-1).window).map(row=>row.key),['prompt:0','reply:0']);
 assert.equal(f.changes.at(-1).window.latest,true,'Forward context proves the source end independently of reader following');await f.reader.dispose();
});
test('reused forward context never freezes fresh live polling',async()=>{
 const f=fixture();const start=f.reader.start();await flush();f.responses[0].resolve(page('tail',{newer:'live-end'}));await start;
 const older=f.reader.older();await flush();f.responses[1].resolve(page('left',{newer:'left-end'}));await older;
 const at=f.reader.at('before:tail');await at;
 await f.reader.newer();
 assert.equal(f.changes.at(-1).window.latest,false,'A previously observed EOF is revalidated before declaring the live end');
 const follow=f.reader.newer();await flush();const reads=f.responses.length;
 if(reads>2)f.responses.at(-1).resolve(page('new-output',{newer:'new-end'}));
 await follow;assert.equal(reads,3,'The cache only serves historical forward reads');await f.reader.dispose();
});
test('historical cache has one global byte budget and resets one owner independently',()=>{
 const left=module.exports.historyPageCache(),right=module.exports.historyPageCache();
 left.set('old',page('old',{bytes:512*1024}));
 for(let i=0;i<17;i++)right.set(String(i),page(String(i),{bytes:512*1024}));
 assert.equal(left.get('old'),undefined,'Opening more readers does not multiply retained page memory');
 assert(right.get('16'));left.clear();assert(right.get('16'));
 right.clear();assert.equal(right.get('16'),undefined);
});
test('turn and source positions ignore reserved rows and use explicit message identity',()=>{
 const row=(dataset,top,height)=>({dataset,getBoundingClientRect:()=>({top,bottom:top+height,height}),querySelectorAll:()=>[],hasAttribute:name=>name==='data-history-space'&&dataset.space});
 const pane={scrollTop:100,scrollHeight:1400,clientHeight:600,closest:()=>null,getBoundingClientRect:()=>({top:50,bottom:650}),querySelectorAll:()=>[
  row({space:true,index:'0'},-1000,1000),row({historyEntry:'20:0',historyStart:'20',historyEnd:'200',index:'1'},0,200),row({historyEntry:'200:0',historyStart:'200',historyEnd:'600',index:'2'},200,400)]};
 const view=module.exports.historyViewport(pane,false,['wrong:0']);
 assert.equal(view.entry,'20:0');assert.equal(view.from,65);assert.equal(view.to,600);assert.equal(view.tail,false);
});
test('glass navigation and a floating composer exclude covered text from reading coordinates',()=>{
 const row=(entry,start,end,top,height)=>({dataset:{historyEntry:entry,historyStart:String(start),historyEnd:String(end)},getBoundingClientRect:()=>({top,bottom:top+height,height}),querySelectorAll:()=>[],hasAttribute:()=>false});
 const screen={style:{getPropertyValue:name=>name==='--chat-composer-room'?'180px':''},querySelector:()=>({getBoundingClientRect:()=>({bottom:130})})};
 const pane={scrollTop:100,scrollHeight:1400,clientHeight:600,closest:selector=>selector==='[data-session-screen]'?screen:null,getBoundingClientRect:()=>({top:50,bottom:650}),querySelectorAll:()=>[
  row('20:0',20,200,0,200),row('200:0',200,600,200,400)]};
 const view=module.exports.historyViewport(pane,false);
 assert.equal(view.from,137,'The first readable source position clears the glass header');assert.equal(view.to,470,'Text behind the floating input does not count toward the visible source span');
});
test('read-ahead distance grows with motion and IO latency within a bounded number of viewports',()=>{
 const lead=module.exports.historyPrefetchDistance;
 assert.equal(lead(700,0,300),1400);
 assert(lead(700,4,800)>lead(700,4,200));
 assert.equal(lead(700,100,10000),4200);
});
test('opposite adjacent pages remain available while their common middle window is read',async()=>{
 const f=fixture();
 const start=f.reader.start();await flush();f.responses[0].resolve(page('middle',{more:true}));await start;
 f.reader.prefetch('older');await flush();f.responses[1].resolve(page('left',{bytes:512*1024}));await flush();
 f.reader.prefetch('newer');await flush();f.responses[2].resolve(page('right',{bytes:512*1024}));await flush();
 const count=f.responses.length;
 await f.reader.older();await f.reader.newer();
 assert.equal(f.responses.length,count,'Both prepared neighbours are reused');
 assert(historyEntries(f.changes.at(-1).window).some(entry=>entry.key==='left:0'));
 assert(historyEntries(f.changes.at(-1).window).some(entry=>entry.key==='right:0'));
 await f.reader.dispose();
});
test('adjacent pages warm outside the rendered window and are admitted without another read',async()=>{
 const f=fixture();
 const start=f.reader.start();await flush();f.responses[0].resolve(page('tail'));await start;
 const window=f.changes.at(-1).window;
 f.reader.prefetch('older');f.reader.prefetch('older');await flush();
 assert.equal(f.responses.length,2,'same adjacent request is coalesced');
 assert.equal(f.changes.at(-1).window,window);
 assert.equal(f.changes.at(-1).busy,false);
 assert.equal(f.changes.at(-1).warming,'older');
 f.responses[1].resolve(page('before'));await flush();
 assert.equal(f.changes.at(-1).window,window,'warming never appends or evicts a visible row');
 let admitted=0;await f.reader.older(()=>{admitted++;return true;});
 assert.equal(f.responses.length,2,'the prepared page is consumed without source IO');
 assert.equal(admitted,1);
 assert(historyEntries(f.changes.at(-1).window).some(row=>row.key==='before:0'));
 await f.reader.dispose();
});
test('a reader reaching an unfinished prefetch joins that request and can cancel its late answer',async()=>{
 const f=fixture();
 const start=f.reader.start();await flush();f.responses[0].resolve(page('tail'));await start;
 f.reader.prefetch('older');await flush();
 const read=f.reader.older(()=>true);await flush();assert.equal(f.responses.length,2);
 assert.equal(f.changes.at(-1).busy,true);
 f.reader.pause();const paused=f.changes.at(-1).window;
 f.responses[1].resolve(page('obsolete'));await read;await flush();
 assert.equal(f.changes.at(-1).window,paused);
 assert.equal(f.changes.at(-1).warming,undefined);
 assert.equal(f.changes.at(-1).busy,false);
 await f.reader.dispose();
});
test('speculative errors stay silent and ordinary reading retries the same source cursor',async()=>{
 const f=fixture();
 const start=f.reader.start();await flush();f.responses[0].resolve(page('tail'));await start;
 f.reader.prefetch('older');await flush();f.responses[1].reject(Error('offline'));await flush();
 assert.equal(f.changes.at(-1).error,null);
 f.reader.prefetch('older');await flush();assert.equal(f.responses.length,2,'a failed warm read does not spin');
 const read=f.reader.older();await flush();assert.equal(f.responses.length,3);
 assert.deepEqual(f.calls.filter(call=>call[0]==='page').slice(1).map(call=>call[1]),['before:tail','before:tail']);
 f.responses[2].resolve(page('recovered'));await read;
 assert.equal(f.changes.at(-1).error,null);await f.reader.dispose();
});
test('idle live polling lets a prepared older page finish instead of cancelling slow prefetch',async()=>{
 const f=fixture();
 const start=f.reader.start();await flush();f.responses[0].resolve(page('tail'));await start;
 f.reader.prefetch('older');await flush();f.tick();await flush();
 assert.equal(f.responses.length,2);
 assert.equal(f.changes.at(-1).warming,'older');
 f.responses[1].resolve(page('older'));await flush();
 f.tick();await flush();assert.equal(f.responses.length,3);
 f.responses[2].resolve(page('live'));await flush();await f.reader.dispose();
});
test('positioned navigation retires a speculative response and its cached neighbours',async()=>{
 const f=fixture();
 const start=f.reader.start();await flush();f.responses[0].resolve(page('tail'));await start;
 f.reader.prefetch('older');await flush();
 const seek=f.reader.at('another-cut');await flush();
 f.responses[1].resolve(page('obsolete'));f.responses[2].resolve(page('positioned'));await seek;await flush();
 assert.deepEqual(historyEntries(f.changes.at(-1).window).map(row=>row.key),['positioned:0']);
 assert.equal(f.changes.at(-1).warming,undefined);
 await f.reader.dispose();
});
test('a reversal discards an in-flight page and manual forward paging stops after admission', async () => {
  const f = fixture();
  const ready = f.reader.start();
  await flush(); f.responses[0].resolve(page('middle', {more: true})); await ready;
  let up = true;
  const older = f.reader.older(() => up);
  await flush(); up = false; f.responses[1].resolve(page('obsolete')); await older;
  assert.equal(f.changes.at(-1).window.older, 'before:middle');
  const newer = f.reader.newer(() => true);
  await flush(); f.responses[2].reject(new Error('offline')); await newer;
  const retry = f.reader.retry();
  await flush(); f.responses[3].resolve(page('next', {more: true})); await retry;
  f.tick(); await flush();
  assert.equal(f.responses.length, 4, 'A retried manual read leaves the next page to reader input');
  await f.reader.dispose();
});
test('hidden start does no IO; visible reader keeps one page active', async () => {
  const f = fixture(false);
  f.reader.start();
  await flush();
  assert.equal(f.calls.length, 0);
  f.visible(true);
  f.tick();
  await flush();
  assert.equal(f.responses.length, 1);
  f.reader.resume();
  f.reader.newer();
  await flush();
  assert.equal(f.responses.length, 1);
  f.responses[0].resolve(page('tail'));
  await flush();
  await f.reader.dispose();
});
test('snapshot reader loads its tail but never starts incremental polling', async () => {
  const f = fixture(true, false);
  void f.reader.start();
  await flush();
  f.responses[0].resolve(page('snapshot'));
  await flush();
  f.tick();
  f.reader.resume();
  await flush();
  assert.equal(f.responses.length, 1);
  await f.reader.dispose();
});
test('away pauses follow; latest rejects a late prior response', async () => {
  const f = fixture();
  void f.reader.start();
  await flush();
  f.responses[0].resolve(page('tail'));
  await flush();
  f.visible(false);
  f.tick();
  await flush();
  assert.equal(f.responses.length, 1);
  f.visible(true);
  f.tick();
  await flush();
  assert.equal(f.responses.length, 2);
  void f.reader.latest();
  await flush();
  assert.equal(f.responses.length, 3);
  f.responses[2].resolve(page('fresh'));
  await flush();
  f.responses[1].resolve(page('stale'));
  await flush();
  assert.equal(historyEntries(f.changes.at(-1).window)[0].key, 'fresh:0');
  assert(f.calls.some(call => call[0] === 'cancel'));
  await f.reader.dispose();
});
test('a search jump reads its exact source fence and stays there until latest is requested', async () => {
  const f = fixture();
  void f.reader.start(); await flush();
  f.responses[0].resolve(page('tail')); await flush();
  void f.reader.at('search-fence'); await flush();
  assert.deepEqual(f.calls.filter(call => call[0] === 'page').at(-1), ['page', 'search-fence', false]);
  f.responses[1].resolve(page('match', {newer: 'search-fence'})); await flush();
  assert.equal(f.changes.at(-1).window.latest, false);
  assert.deepEqual(historyEntries(f.changes.at(-1).window).map(row => row.key), ['match:0']);
  f.reader.wake(); f.tick(); f.reader.resume(); await flush();
  assert.equal(f.responses.length, 2, 'a new append must not move a selected result');
  void f.reader.latest(); await flush();
  assert.deepEqual(f.calls.filter(call => call[0] === 'page').at(-1), ['page', null, false]);
  f.responses[2].resolve(page('current')); await flush();
  assert.equal(f.changes.at(-1).window.latest, true);
  await f.reader.dispose();
});
test('automatic follow catches up through multiple bounded batches', async () => {
  const f = fixture();
  void f.reader.start();
  await flush();
  f.responses[0].resolve(page('tail'));
  await flush();
  f.tick();
  await flush();
  f.responses[1].resolve(page('backlog', {more: true}));
  await flush();
  assert.equal(f.changes.at(-1).window.latest, false);
  f.tick();
  await flush();
  assert.equal(f.responses.length, 3);
  assert.deepEqual(f.calls.filter(call => call[0] === 'page').at(-1), ['page', 'after:backlog', true]);
  f.responses[2].resolve(page('caught-up'));
  await flush();
  assert.equal(f.changes.at(-1).window.latest, true);
  await f.reader.dispose();
});
test('cursor-only polls preserve the content identity used by the painter', async () => {
  const f = fixture();
  void f.reader.start();
  await flush();
  f.responses[0].resolve(page('tail'));
  await flush();
  const pages = f.changes.at(-1).window.pages;
  f.tick();
  await flush();
  f.responses[1].resolve(page('scan', {count: 0, newer: 'advanced'}));
  await flush();
  assert.equal(f.changes.at(-1).window.pages, pages);
  assert.equal(f.changes.at(-1).window.newer, 'advanced');
  await f.reader.dispose();
});
test('paused readers reject new prefetch, paging and wake reads until resumed',async()=>{
  const calls=[];
  const source={page:async(cursor,newer)=>{calls.push([cursor,newer]);return page('tail');},dispose:async()=>({failures:0,lastError:null})};
  const reader=historyReader(source,()=>{},()=>true,{schedule:()=>1,cancel:()=>{}});
  await reader.start();reader.pause();
  reader.prefetch('older');reader.prefetch('newer');reader.wake();await flush();
  assert.equal(reader.older(),null);assert.equal(reader.newer(),null);
  assert.equal(calls.length,1,'paused rendering effects cannot reopen an adjacent source');
  reader.resume();await flush();assert.equal(calls.length,2);
  reader.prefetch('older');await flush();assert.equal(calls.length,3);
  await reader.dispose();
});
test('pause and exit retire worker and reject late paint', async () => {
  const f = fixture();
  void f.reader.start();
  await flush();
  f.reader.pause();
  const count = f.changes.length;
  const disposed = f.reader.dispose();
  f.responses[0].resolve(page('late'));
  await disposed;
  assert.equal(f.changes.length, count);
  assert(f.calls.some(call => call[0] === 'cancel'));
});
test('streaming section decoder preserves split Chinese and emoji', () => {
  const original = 'a'.repeat(65535) + '中文🙂end', bytes = new TextEncoder().encode(original), decoder = new TextDecoder(), sections = [];
  for (let offset = 0; offset < bytes.length; offset += 65536) {
    const part = bytes.slice(offset, offset + 65536), next = offset + part.length < bytes.length ? offset + part.length : null;
    sections.push(decodeRecordSection({ offset, data: Buffer.from(part).toString('base64'), next }, decoder));
  }
  assert.equal(sections.join(''), original);
  assert(!sections.join('').includes('\ufffd'));
  assert(sections.every(section => section.length <= 65536));
});
test('canonical ACP chunks share message text while complete records retain boundaries', () => {
  const chunk = (key, text, who = 'agent_message_chunk') => ({...entry(key, text), starts_message: false,
    frame: note(who, {content: {type: 'text', text}})});
  for (const who of ['agent_message_chunk', 'agent_thought_chunk']) {
    const first = chunk('10:0', 'hel', who), second = chunk('20:0', 'lo', who);
    const painted = paintHistory([first, second]);
    assert.equal(painted.length, 1, 'CANONICAL_CHUNK_GROUPING: two legitimate chunks are one message');
    assert.equal(painted[0].text, 'hello');
    assert.equal(painted[0].historyKey, paintHistory([first])[0].historyKey, 'append retains disclosure identity');
    assert.deepEqual(painted[0].historyEntries, ['10:0', '20:0'], 'both source records remain represented');
    assert.deepEqual(paintHistory([first, {...second, starts_message: true}]).map(item => item.text), ['hel', 'lo']);
    assert.deepEqual(paintHistory([first, {key:'15:0', starts_message:true, record:null, frame:{kind:'turn',stop:'EndTurn'}}, second]).map(item => item.text), ['hel', 'lo']);
  }
  assert.equal(paintHistory([chunk('10:0','hel'), chunk('30:0', 'hel')])[0].text, 'helhel', 'equal legitimate chunks are never deduplicated');
});
test('raw source references prevent invented text across an unprojected record', () => {
  const record = (start,end) => ({start,end,item:0,missing_start:false,missing_end:false,cursor:'same-source'});
  const first={...entry('left:0','hel'),starts_message:false,record:record(0,10)};
  const last={...entry('right:0','lo'),starts_message:false,record:record(20,30)};
  const raw=record(10,20),painted=paintHistory([first,last],[raw]);
  assert.deepEqual(painted.map(item=>item.text),['hel','lo'],'unprojected bytes cannot silently disappear inside a joined message');
  assert.equal(painted[0].historyRecords[0].record,first.record);
  assert.equal(painted[1].historyRecords[0].record,last.record);
  assert.deepEqual(raw,record(10,20),'the original raw reference is untouched');
  const slot = item => ({...record(0,30),item});
  assert(historyReferenceBetween(slot(1),slot(0),slot(2)), 'a missing middle parser item is a source gap too');
  assert(!historyReferenceBetween(slot(0),slot(1),slot(2)), 'an earlier sibling is not a gap between later items');
  assert(historyReferenceBetween(slot(null),slot(1),slot(2)), 'a whole/unknown overlapping record remains unknown');
  assert.deepEqual(paintHistory([{...first,record:slot(0)},{...last,record:slot(2)}],[slot(1)]).map(item=>item.text),['hel','lo']);
});
test('shared ACP projection respects optional message IDs without requiring them', () => {
  const update = (text, messageId) => ({sessionUpdate:'agent_message_chunk', content:{type:'text',text}, ...(messageId ? {messageId} : {})});
  const read = values => projectAcp(values.map(JSON.stringify)).items;
  assert.deepEqual(read([update('hel'),update('lo')]).map(item => item.text), ['hello']);
  assert.deepEqual(read([update('hel','one'),update('lo','one')]).map(item => item.text), ['hello']);
  assert.deepEqual(read([update('hel','one'),update('lo','two')]).map(item => item.text), ['hel','lo']);
  assert.deepEqual(read([update('hel','one'),update('lo')]).map(item => item.text), ['hello'], 'omission is unknown, not an asserted new message');
  assert.deepEqual(read([update('hel'),update('lo','one'),update('!','two')]).map(item => item.text), ['hello','!'], 'a later reported ID still gives a real boundary');
});
test('long-message revisit cache preserves source revisions and stays bounded', () => {
 const cache=module.exports.historyMessageCache, first='long-revisit-v1', next='long-revisit-v2';
 const body='正文😀'.repeat(6000);
 cache.set(first,body);assert.equal(cache.get(first),body);
 assert.equal(cache.get(next),undefined,'another source revision cannot reuse stale text');
 cache.set('short','small');assert.equal(cache.get('short'),undefined);
 for(let i=0;i<40;i++)cache.set('long-budget-'+i,'x'.repeat(70000));
 assert.equal(cache.get(first),undefined,'the shared body budget evicts old messages');
 assert.equal(cache.get('long-budget-0'),undefined);
 assert.equal(cache.get('long-budget-39'),'x'.repeat(70000));
 cache.set('oversized','x'.repeat(3*1024*1024));assert.equal(cache.get('oversized'),undefined);
});
test('retained contribution identity is bounded and assigned one to one', () => {
  const chunk = (key, value) => ({...entry(key, value), starts_message:false});
  const recent = retainHistoryIdentity([],paintHistory([chunk('20:0','middle'),chunk('30:0','tail')]));
  const prepended = retainHistoryIdentity(recent,paintHistory([chunk('10:0','prefix'),chunk('20:0','middle'),chunk('30:0','tail')]));
  assert.equal(prepended[0].displayKey,recent[0].displayKey,'older prefix retains existing disclosure owner');
  assert.equal(prepended[0].text,'prefixmiddletail');
  const split = retainHistoryIdentity(recent,paintHistory([entry('20:0','middle'),entry('30:0','tail')]));
  assert.equal(new Set(split.map(item=>item.displayKey)).size,2,'one prior owner cannot be reused by two groups');
  const reset = retainHistoryIdentity([],paintHistory([chunk('10:0','prefix'),chunk('20:0','middle'),chunk('30:0','tail')]));
  assert.equal(reset[0].displayKey,reset[0].historyKey,'reset has no old owner map');
  assert.notEqual(reset[0].displayKey,recent[0].displayKey);
  const words=index=>`entry${index} carries${index} stable${index} visible${index} words${index} across${index} this${index} retained${index} contribution${index}. `;
  const entries=Array.from({length:LIMITS.entries+128},(_,index)=>chunk(`opaque-${index}`,words(index)));
  const filled=paintHistory(entries.slice(128))[0], capped=paintHistory(entries.slice(0,LIMITS.entries))[0];
  const offset=49,sample=words(200).slice(offset-24,offset+24);
  const point=historyContributionPoint(filled,sample,-24);
  assert.deepEqual(point,{entry:'opaque-200',offset},'the real shared body locates the retained contribution, not a group-tail distance');
  assert.equal(historyContributionPresent(capped,point,sample,-24),true,'newer tail eviction does not retire a still-present source point');
  assert.equal(capped.historyEntries.includes('opaque-'+(LIMITS.entries+127)),false);
  assert.equal(historyContributionPresent(capped,{entry:'opaque-'+(LIMITS.entries+127),offset},words(LIMITS.entries+127).slice(offset-24,offset+24),-24),false);
  assert.equal(filled.historyTextSpans.length,LIMITS.entries);assert.equal(capped.historyTextSpans.length,LIMITS.entries);
  assert.equal(paintHistory(entries.slice(0,LIMITS.entries+1))[0].historyTextSpans,null,'optional provenance is unavailable rather than growing beyond its budget');
  assert.equal(historyContributionPoint(paintHistory([chunk('duplicate-a','repeat'),chunk('duplicate-b','repeat')])[0],'repeat',0),null);
  assert.deepEqual(paintHistory([chunk('u16-a','😀'),chunk('u16-b','Z')])[0].historyTextSpans,
    [{entry:'u16-a',from:0,to:2},{entry:'u16-b',from:2,to:3}]);
});
test('activity rows retain their identity through prepend, append, trim and split',()=>{
  const group=(...members)=>({who:'tools',historyKey:'tools:'+members[0],historyEntries:members});
  const first=retainHistoryIdentity([],[group('call-b','call-c')]);
  const older=retainHistoryIdentity(first,[group('call-a','call-b','call-c')]);
  const newer=retainHistoryIdentity(older,[group('call-a','call-b','call-c','call-d')]);
  const trimmed=retainHistoryIdentity(newer,[group('call-c','call-d')]);
  for(const rows of [older,newer,trimmed])assert.equal(rows[0].displayKey,first[0].displayKey);
  const split=retainHistoryIdentity(newer,[group('call-a','call-b'),group('call-c','call-d')]);
  assert.equal(new Set(split.map(row=>row.displayKey)).size,2,'a split never duplicates a virtual row key');
  assert.notEqual(retainHistoryIdentity(trimmed,[group('unrelated')])[0].displayKey,first[0].displayKey);
});
test('prepend preserves paragraph keys and does not concatenate records', () => {
  const recent = [entry('20:0', 'second'), entry('30:0', 'third')], before = paintHistory(recent), after = paintHistory([entry('10:0', 'first'), ...recent]);
  assert.deepEqual(after.slice(1), before);
  assert.equal(after.length, 3);
  assert.equal(after[1].text, 'second');
});
test('orphan tool result displays and reconciles with an older call', () => {
  const call = { key: '0:0', starts_message:true, record:null, frame: note('tool_call', { toolCallId: 'tool', title: 'Read', status: 'in_progress' }) }, result = { key: '10:0', starts_message:true, record:null, frame: note('tool_call_update', { toolCallId: 'tool', status: 'completed', rawOutput: 'done' }) };
  const orphan = paintHistory([result]);
  assert.equal(orphan.length, 1);
  assert.equal(orphan[0].out, 'done');
  const joined = paintHistory([call, result]);
  assert.equal(joined.length, 1);
  assert.equal(joined[0].historyKey, '0:0:0');
  assert.equal(joined[0].status, 'completed');
  assert.equal(joined[0].out, 'done');
});
test('verified journal gap is system content and an ACP lookalike stays provider data', () => {
  const gap={key:'100:0',starts_message:true,record:null,frame:{kind:'capture_gap',opening:'resume',interrupted:true}};
  const painted=paintHistory([entry('90:0','agent text'),gap]);
  assert.equal(painted[0].who,'agent');
  assert.equal(painted[1].who,'sys');
  assert.equal(painted[1].historyKey,'100:0:capture');
  assert.match(painted[1].text,/1/);
  const spoof={key:'110:0',starts_message:false,record:null,frame:note('agent_message_chunk',{content:{type:'text',text:'literal'},khorHistory:{kind:'capture_gap'}})};
  assert.equal(paintHistory([spoof])[0].who,'agent');
  assert.equal(paintHistory([spoof])[0].text,'literal');
});
test('a hidden capture keeps its exact EOF as both hydration and follow boundary', async () => {
  let visible = false;
  const calls = [], initial = deferred();
  const source = { page: async (cursor, newer) => { calls.push([cursor,newer]); return calls.length===1 ? initial.promise : page('live',{newer:'later'}); }, dispose:async()=>({failures:0,lastError:null}) };
  const reader = historyReader(source,()=>{},()=>visible,{schedule:()=>1,cancel:()=>{}});
  reader.start('trusted-fence');
  assert.deepEqual(calls,[]);
  visible = true; reader.resume(); await flush();
  assert.deepEqual(calls,[['trusted-fence',false]]);
  reader.wake(); reader.wake();
  initial.resolve(page('past',{newer:'trusted-fence'})); await flush(); await flush();
  assert.deepEqual(calls,[['trusted-fence',false],['trusted-fence',true]]);
  await reader.dispose();
});
test('wake during follow preserves one fresh intent without concurrent IO or body duplication', async () => {
  const later=deferred(),calls=[];let state;
  const source={page:async(cursor,newer)=>{calls.push([cursor,newer]);if(calls.length===2)return later.promise;return page(calls.length===1?'past':'latest',{newer:calls.length===1?'fence':'end'});},dispose:async()=>({failures:0,lastError:null})};
  const reader=historyReader(source,s=>{state=s;},()=>true,{schedule:()=>1,cancel:()=>{}});
  await reader.start('fence');reader.wake();await flush();
  reader.wake();reader.wake();assert.equal(calls.length,2);
  later.resolve(page('middle',{newer:'middle-end'}));await flush();await flush();
  assert.deepEqual(calls,[['fence',false],['fence',true],['middle-end',true]]);
  assert.deepEqual(historyEntries(state.window).map(e=>e.key),['past:0','middle:0','latest:0']);
  await reader.dispose();
});
test('retry repeats the failed older cursor without jumping to the live tail',async()=>{
 const calls=[];let failed=true,state;
 const source={page:async(cursor,newer)=>{calls.push([cursor,newer]);if(cursor==='before:tail'&&failed){failed=false;throw new Error('offline');}return page(cursor?'older':'tail',{older:cursor?null:'before:tail'});},dispose:async()=>({failures:0,lastError:null})};
 const reader=historyReader(source,next=>{state=next;},()=>true,{schedule:()=>1,cancel:()=>{}});
 await reader.start();await reader.older();assert(state.error);await reader.retry();
 assert.deepEqual(calls,[[null,false],['before:tail',false],['before:tail',false]]);assert.equal(state.error,null);await reader.dispose();
});
test('replay preserves provider diagnostics and ACP turn outcomes in source order', () => {
  const stop = value => ({kind:'turn', stop:value});
  const provider = 'Request rejected by the provider.\nAdditional details.';
  const frames = [stop('EndTurn'), {kind:'diagnostic', severity:'warning', text:'A provider warning'},
    {kind:'diagnostic', severity:'error', text:provider}, stop('Refusal'), stop('MaxTokens'),
    stop('MaxTurnRequests'), stop(provider), stop('Cancelled')];
  const entries = frames.map((frame, index) => ({...entry(String(index)), frame, at_ms:1000 + index}));
  const rows = paintHistory(entries);
  assert.deepEqual(rows.map(row => row.historyEntries[0]), ['1','2','3','4','5','6']);
  assert.equal(rows[0].text, 'A provider warning');
  assert.equal(rows[1].text, provider);
  assert.equal(rows[1].severity, 'error');
  assert.equal(rows[1].atMs, 1002);
  assert.equal(rows[5].text, provider);
  assert(rows.slice(2,5).every(row => typeof row.text === 'string' && row.text.length > 0));
  assert.equal(new Set(rows.slice(2,5).map(row=>row.text)).size, 3);
});

test('compaction stays at its first position and patches only its public summary', () => {
 const update=(key,kind,body)=>({key,starts_message:false,record:null,frame:note(kind,{compactionId:'same',...body})});
 const start=update('c1','compaction_update',{status:'in_progress'});
 const text=value=>({type:'text',text:value});
 const chunk=(key,content)=>update(key,'compaction_summary_chunk',{content});
 const completed=update('c4','compaction_update',{status:'completed'});
 const messages=[entry('intro'),start,chunk('c2',text('part')),entry('later'),chunk('c3',text(' two')),completed];
 const result=paintHistory(messages);
 assert.deepEqual(result.map(item=>item.who),['agent','compaction','agent']);
 assert.deepEqual(result[1].summary,['part two']);
 const replaced=update('replace','compaction_update',{status:'completed',summary:[text('new'),{type:'resource_link',uri:'file:///a',name:'a'}]});
 const revised=paintHistory([...messages,replaced,chunk('final',text(' end'))])[1];
 assert.deepEqual(revised.summary.map(part=>typeof part==='string'?part:part.name),['new','a',' end']);
 const cleared=paintHistory([...messages,update('clear','compaction_update',{status:'completed',summary:null})])[1];
 assert.deepEqual(cleared.summary,[]);
});

test('canonical plans retain separate turns and update only their own turn',()=>{
 const plan=(key,status)=>({key,starts_message:false,record:null,frame:note('plan',{entries:[{content:key.startsWith('first')?'First task':'Second task',status}]})});
 const items=paintHistory([entry('intro'),plan('first-a','pending'),plan('first-b','completed'),{key:'turn',starts_message:true,record:null,frame:{kind:'turn',stop:'EndTurn'}},plan('second','pending')]);
 assert.deepEqual(items.filter(item=>item.who==='plan').map(item=>item.entries),[[{content:'First task',status:'completed'}],[{content:'Second task',status:'pending'}]]);
});
test('Codex image generation in older raw output remains viewable',()=>{
 const result=module.exports.projectAcp([JSON.stringify({sessionUpdate:'tool_call',toolCallId:'image',title:'imageGeneration',rawOutput:{type:'imageGeneration',result:'aGVsbG8=',savedPath:'/work/result.png'},content:[]})]);
 assert.equal(result.items[0].media?.[0]?.kind,'image');assert.equal(result.items[0].media[0].data,'aGVsbG8=');
 assert.equal(result.items[0].media[0].uri,'/work/result.png');
 const blob={who:'resource',kind:'resource',name:'clip',mime:'video/mp4',data:'aGVsbG8='};
 assert.equal(module.exports.inlineMediaSource(blob),'data:video/mp4;base64,aGVsbG8=');
 assert.equal(module.exports.inlineMediaSource({...blob,mime:'text/html'}),null);
 assert.equal(module.exports.inlineMediaSource({...blob,mime:'image/png'}),'data:image/png;base64,aGVsbG8=');
});
test('inline media never fetches a URI, permits raster data, and rejects active content',()=>{
 const {inlineMediaSource,resourceFilePath}=module.exports;
 assert.equal(inlineMediaSource({who:'resource',kind:'image',mime:'image/png',data:'YWJj',name:'image'}),'data:image/png;base64,YWJj');
 assert.equal(inlineMediaSource({who:'resource',kind:'image',mime:'image/svg+xml',data:'YWJj',name:'svg'}),null);
 assert.equal(inlineMediaSource({who:'resource',kind:'image',mime:'image/png',uri:'https://private.example/image',name:'remote'}),null);
 assert.equal(inlineMediaSource({who:'resource',kind:'image',mime:'image/png',data:'<invalid>',name:'bad'}),null);
 assert.equal(resourceFilePath('file:///tmp/my%20file.png'),'/tmp/my file.png');
 assert.equal(resourceFilePath('file://other-host/share.png'),null);assert.equal(resourceFilePath('https://example.com/a'),null);
});
test('readable export reads all source pages chronologically, independent of the visible cache',async()=>{
 const newest=page('new',{older:'old-cursor',newer:'new-end'}),oldest=page('old',{older:null,newer:'old-end'});
 const calls=[],bytes=[];let closed=0,aborted=0;
 const source={page:async(cursor)=>{calls.push(cursor);return cursor===null||cursor==='new-end'?newest:oldest;}};
 await module.exports.exportReadableHistory(source,{write:async value=>bytes.push(value),close:async()=>{closed++;},abort:async()=>{aborted++;}},'A session',new AbortController().signal);
 const text=new TextDecoder().decode(Buffer.concat(bytes));assert(text.indexOf('old:0')<text.indexOf('new:0'));assert(text.includes('# A session'));
 assert.deepEqual(calls,[null,'old-cursor','old-end','new-end']);assert.equal(closed,1);assert.equal(aborted,0);
});
test('readable export carries source-proven hidden ranges across both sides of a page seam',async()=>{
 const slice=(start,end,missing_start,missing_end)=>({start,end,missing_start,missing_end,item:null,cursor:'raw-'+start});
 const chunks=[slice(20,40,false,true),slice(40,60,true,true),slice(60,90,true,false)];
 const parts=chunks.map((ref,i)=>({...page(String(i),{older:i===0?null:'at-'+(i-1),newer:'at-'+i,refs:[ref]}),
   ...(i===1?{hidden:[{start:20,end:90}]}:{})}));
 const bytes=[];
 const source={page:async cursor=>parts[cursor===null?2:Number(cursor.slice(3))],
   record:async()=>assert.fail('known hidden record should not be read'),
   project:async()=>assert.fail('known hidden record should not be projected')};
 await module.exports.exportReadableHistory(source,{write:async value=>bytes.push(value),close:async()=>{},abort:async()=>{}},'Session',new AbortController().signal);
 const result=new TextDecoder().decode(Buffer.concat(bytes));
 for(const i of [0,1,2])assert(result.includes(i+':0'));
});
test('readable export aborts a changed or failed source instead of publishing partial history',async()=>{
 let count=0,closed=0,aborted=0;
 await assert.rejects(()=>module.exports.exportReadableHistory({page:async()=>{if(++count===2)throw new Error('source unavailable');return page('tail',{older:null});}},
 {write:async()=>{},close:async()=>{closed++;},abort:async()=>{aborted++;}},'session',new AbortController().signal),/source unavailable/);
 assert.equal(closed,0);assert.equal(aborted,1);
});
test('readable export preserves a fenced code block across source page boundaries',async()=>{
 const old={...page('old',{older:null,newer:'old-end'}),entries:[{...entry('old','```ts\nconst value = '),starts_message:false}]};
 const next={...page('next',{older:'old',newer:'next-end'}),entries:[{...entry('next','1;\n```'),starts_message:false}]};
 const bytes=[];
 await module.exports.exportReadableHistory({page:async cursor=>cursor===null||cursor==='next-end'?next:old},
 {write:async value=>bytes.push(value),close:async()=>{},abort:async()=>{}},'Code',new AbortController().signal);
 const text=new TextDecoder().decode(Buffer.concat(bytes));
 assert(text.includes('```ts\nconst value = 1;\n```'));assert.equal((text.match(/## 智能体/g)??[]).length,1);
});
let failures = 0;
for (const [name, run] of checks) {
  try {
    await run();
    console.log('PASS', name);
  }
  catch (error) {
    failures++;
    console.error('FAIL', name, error);
  }
}
console.log(`${checks.length - failures}/${checks.length} history checks passed`);
assert.equal(failures, 0);
