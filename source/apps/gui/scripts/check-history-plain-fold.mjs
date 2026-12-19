// Pure source replay: no generated bindings, backend, DOM or installed app.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import {stripTypeScriptTypes} from 'node:module';
import {performance} from 'node:perf_hooks';

const lib=new URL('../src/lib/',import.meta.url);
const read=name=>readFileSync(new URL(name+'.ts',lib),'utf8');
function load(source,names,deps={}){
 const code=stripTypeScriptTypes(source,{mode:'strip'}).replace(/^import[^\n]*\n/gm,'').replace(/^export /gm,'');
 return new Function(...Object.keys(deps),code+`;return {${names.join(',')}};`)(...Object.values(deps));
}
const acp=load(read('acp-view'),['applyAcpUpdate','isUserMessage','completedTurnProcess','turnElapsed','projectAcp','agentReplies']);
const message=load(read('history-message'),['messageCoverage']);
const window=load(read('history-window'),['HISTORY_CACHE_LIMITS','EMPTY_HISTORY_WINDOW','receiveHistoryPage','historyEntries','historyReferences']);
const source=read('history-paint');
const oldSnapshot='const before = out.slice();';
const newSnapshot='const before = plain ? { [out.length - 1]: out.at(-1) } : out.slice();';
const oldLoop='for (let index = 0; index < out.length; index += 1) {';
const newLoop='for (let index = plain ? Math.max(0, start - 1) : 0; index < out.length; index += 1) {';
// Keep the full legacy fold as a differential oracle. The sole replacements
// restore its previous snapshot/scan; ACP parsing and metadata stay real.
assert(source.includes(newSnapshot)||source.includes(oldSnapshot),'production fold snapshot exists');
assert(source.includes(newLoop)||source.includes(oldLoop),'production fold loop exists');
const legacySource=source.replace(newSnapshot,oldSnapshot).replace(newLoop,oldLoop);
const names=['appendHistoryEntry','projectHistory','retainHistoryIdentity','historyContributionPoint','historyContributionPresent'];
const deps={...acp,...message,...window,gui:new Proxy({history_capture_gap:count=>'capture '+count},{get:(o,key)=>o[key]??String(key)})};
const actual=load(source,names,deps),legacy=load(legacySource,names,deps);
let checks=0;
const note=(sessionUpdate,extra={})=>({kind:'note',update:{update:{sessionUpdate,...extra}}});
const text=(key,who,value,extra={})=>({key,record:null,starts_message:false,
 frame:note(who+'_message_chunk',{content:{type:'text',text:value}}),...extra});
const indexed=(index,who,value,{starts=true,messageStart=index*100,blockEnd=(index+1)*100,messageEnd=blockEnd,...extra}={})=>text(`${index*100}:0`,who,value,{
 starts_message:starts,record:{start:index*100,end:(index+1)*100,item:0,missing_start:false,missing_end:false},
 source_end:blockEnd,message:{start:messageStart,end:messageEnd,block_end:blockEnd,cursor:'opaque:'+messageStart},...extra});
const event=(key,sessionUpdate,extra={})=>({key,record:null,starts_message:false,frame:note(sessionUpdate,extra)});
const equal=(entries,refs=[],previous)=>{
 const found=actual.projectHistory(entries,refs,previous?.actual),expected=legacy.projectHistory(entries,refs,previous?.legacy);
 assert.deepEqual(found,expected,'full projection, contributions, coverage, timestamps and boundaries agree');checks++;
 const owners=actual.retainHistoryIdentity(previous?.owners??[],found.items);
 assert.deepEqual(owners,legacy.retainHistoryIdentity(previous?.owners??[],expected.items),'display identity agrees');checks++;
 return {actual:found,legacy:expected,owners};
};

// Cross both a chunk and a page boundary at each position. A later tool
// must not turn a delivered answer into progress when older pages arrive.
{
 const chunk=(key,kind,body,sessionUpdate='agent_message_chunk')=>event(key,sessionUpdate,{
   messageId:'same',content:{type:'text',text:body},_meta:{'io.khor.message':{source:'codex-app-server',kind}},
 });
 const updates=[
   chunk('u','internal','quoted marker','user_message_chunk'),
   chunk('c','commentary','progress'),
   chunk('r','reasoning_summary','summary','agent_thought_chunk'),
   chunk('x','raw_reasoning','private marker','agent_thought_chunk'),
   chunk('e','encrypted_reasoning','cipher marker','agent_thought_chunk'),
   chunk('i','internal','injected marker'),
   chunk('a','partial_answer','delivered '),chunk('b','partial_answer','text'),
   event('t','tool_call',{toolCallId:'call',title:'Read',status:'completed'}),
   chunk('f','final_answer','answer'),
 ];
 const live=acp.projectAcp(updates.map(entry=>JSON.stringify(entry.frame.update.update))).items;
 const publicRows=items=>items.map(row=>[row.who,row.semantic,row.text??row.id]);
 assert.deepEqual(publicRows(live),[
   ['user',undefined,'quoted marker'],['agent','commentary','progress'],['thought','reasoning_summary','summary'],
   ['agent','partial_answer','delivered text'],['tool',undefined,'call'],['agent','final_answer','answer'],
 ]);
 for(let split=1;split<updates.length;split++){
   const a={entries:updates.slice(0,split),references:[],older:null,newer:'edge',encoded_bytes:1800,has_more:true,reset:false};
   const b={...a,entries:updates.slice(split),older:'edge',newer:'end',has_more:false};
   for(const forward of [true,false]){
     const start=window.receiveHistoryPage(window.EMPTY_HISTORY_WINDOW,forward?a:b,'tail');
     const prior=actual.projectHistory(window.historyEntries(start));
     const joined=window.receiveHistoryPage(start,forward?b:a,forward?'newer':'older','edge');
     const {items}=actual.projectHistory(window.historyEntries(joined),[],prior);
     assert.deepEqual(publicRows(items),publicRows(live));
     assert(!acp.agentReplies(items).process.has(items[3]));
     checks++;
   }
 }
}

// Native complete messages, old native rows without an index, and streamed
// ACP chunks share this fold. Mixed readers must not lose a tool update.
const mixed=[
 indexed(0,'user','Question', {at_ms:1000}),
 indexed(1,'agent','Native complete answer', {at_ms:1001}),
 text('legacy-user','user','Legacy question'),text('legacy-a','agent','Legacy '),text('legacy-b','agent','answer'),
 event('reason','agent_thought_chunk',{content:{type:'text',text:'Reasoning summary'},_meta:{'io.khor.message':{kind:'reasoning_summary'}}}),
 event('hidden','agent_message_chunk',{content:{type:'text',text:'Private opaque'},_meta:{'io.khor.message':{kind:'raw_reasoning'}}}),
 event('tool','tool_call',{toolCallId:'call-1',title:'Read',kind:'read',status:'in_progress',rawInput:{path:'/synthetic/a'},locations:[{path:'/synthetic/a',line:2}]}),
 text('comment','agent','Intermediate words'),
 event('tool-update','tool_call_update',{toolCallId:'call-1',status:'completed',content:[{type:'content',content:{type:'text',text:'Output'}}],rawOutput:{ok:true}}),
 event('orphan','tool_call_update',{toolCallId:'orphan',status:'completed',rawOutput:'Recovered orphan'}),
 event('tool-repeat','tool_call',{toolCallId:'call-1',title:'Renamed',rawInput:{path:'/synthetic/b'}}),
 event('resource','user_message_chunk',{content:{type:'image',data:'AAAA',mimeType:'image/png'}}),
 event('resource-text','user_message_chunk',{content:{type:'resource',resource:{uri:'file:///synthetic/a',mimeType:'text/plain',text:'Resource body'}}}),
 event('array','agent_message_chunk',{content:[{type:'text',text:'Array stays under its original parser rule'}]}),
 event('empty','agent_message_chunk',{content:{type:'text',text:''}}),
 event('plan','plan',{entries:[{content:'First',status:'pending'}]}),
 event('plan-update','plan',{entries:[{content:'First',status:'completed'},{content:'Second',status:'pending'}]}),
 event('compact','compaction_update',{compactionId:'c',status:'in_progress'}),
 event('compact-summary','compaction_summary_chunk',{compactionId:'c',content:{type:'text',text:'Summary'}}),
 event('compact-end','compaction_update',{compactionId:'c',status:'completed'}),
 ...['commentary','partial_answer','final_answer','answer'].map(kind=>event(kind,'agent_message_chunk',{
  messageId:kind,content:{type:'text',text:kind},_meta:{'io.khor.message':{kind}}})),
 {key:'finish',record:null,frame:{kind:'turn',stop:'EndTurn'}},
 {key:'diag',record:null,frame:{kind:'diagnostic',text:'Synthetic failure',severity:'error'}},
 {key:'gap',record:null,frame:{kind:'capture_gap'}},
 indexed(2,'user','After gap'),indexed(3,'agent','After answer'),
];
let previous;
for(let end=1;end<=mixed.length;end++)previous=equal(mixed.slice(0,end),[],previous);
const prepended=[indexed(10,'user','Earlier'),indexed(11,'agent','Earlier answer'),...mixed];
previous=equal(prepended,[],previous);
previous=equal(prepended.slice(3),[],previous); // evict contributions
previous=equal(prepended.slice(3),[{start:50,end:70,item:null,missing_start:false,missing_end:false}],previous);
equal([],[],previous); // reset/empty source
const unchanged=actual.projectHistory(mixed);
assert.equal(actual.projectHistory(mixed,[],unchanged),unchanged,'unchanged canonical fold still reuses its snapshot');checks++;

// Admission, packing and eviction use the production bounded window. Retained
// entries remain real object identities; no synthetic successful transport is
// involved in this pure fold comparison.
let bounded=window.EMPTY_HISTORY_WINDOW,boundedPaint;
for(let pageIndex=11;pageIndex>=0;pageIndex--){
 const entries=Array.from({length:128},(_,i)=>indexed(pageIndex*128+i,i%2?'agent':'user','window text '+i));
 const page={entries,references:[],older:'edge:'+pageIndex,newer:'edge:'+(pageIndex+1),encoded_bytes:450000,has_more:true,reset:false};
 bounded=window.receiveHistoryPage(bounded,page,pageIndex===11?'tail':'older',bounded.older);
 boundedPaint=equal(window.historyEntries(bounded),window.historyReferences(bounded),boundedPaint);
}
assert(bounded.pages.length<12,'test actually evicted far-side pages');checks++;

// Exercise all text grouping edges, including boundaries inserted even when
// the parser rejects empty/hidden text. Repeated IDs remain source-specific.
let seed=0x44cafe;
const random=()=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed;};
for(let round=0;round<48;round++){
 const entries=[];
 for(let i=0;i<48;i++){
  const pick=random()%7;
  if(pick<5){
   const entry=text('r'+round+':'+i,pick%2?'agent':'user',pick===4?'':'word-'+i+' 😀 ',{starts_message:!!(random()&1)});
   if(random()&1)entry.frame.update.update.messageId='message-'+random()%3;
   if(random()&1)entry.frame.update.update._meta={'io.khor.message':{kind:['answer','commentary','encrypted_reasoning'][random()%3]}};
   entries.push(entry);
  }else entries.push(mixed[(random()%mixed.length)]);
 }
 const base=equal(entries.slice(12));
 equal(entries,[],base);
 equal(entries.slice(18),[],base);
}

// The same exact contribution remains a valid text anchor after an older
// slice is restored, while changed text, eviction, or reset rejects it.
const chunks=[
 indexed(0,'agent','Intro 😀 ',{messageStart:0,messageEnd:300,blockEnd:100}),
 indexed(1,'agent','unique-anchor',{starts:false,messageStart:0,messageEnd:300,blockEnd:200}),
 indexed(2,'agent',' trailing',{starts:false,messageStart:0,messageEnd:300,blockEnd:300}),
];
const before=equal(chunks.slice(1)),beforeItem=before.actual.items[0];
const point=actual.historyContributionPoint(beforeItem,'unique-anchor',0);assert(point);
const restored=equal(chunks,[],before),restoredItem=restored.actual.items[0];
assert(actual.historyContributionPresent(restoredItem,point,'unique-anchor',0),'prepend retains source-relative text anchor');checks++;
assert.equal(actual.historyContributionPoint(restoredItem,'unique-anchor',0)?.offset,point.offset);checks++;
const rewritten=equal([chunks[0],indexed(1,'agent','changed-anchor',{starts:false,messageStart:0,messageEnd:300,blockEnd:200}),chunks[2]],[],restored);
assert(!actual.historyContributionPresent(rewritten.actual.items[0],point,'unique-anchor',0),'rewrite cannot inherit anchor');checks++;
const evicted=equal([chunks[2]],[],restored);
assert(!actual.historyContributionPresent(evicted.actual.items[0],point,'unique-anchor',0),'evicted contribution cannot inherit anchor');checks++;

// An ordinary text update can only replace the final ACP slot or append.
// Count actual numeric element reads, rather than mirroring the optimized
// implementation or asserting a flaky wall-clock threshold.
function slotReads(size,fold=actual){
 let reads=0;
 const out=new Proxy([],{get(target,key,receiver){if(typeof key==='string'&&/^\d+$/.test(key))reads++;return Reflect.get(target,key,receiver)}});
 let record=null;
 for(let i=0;i<size;i++)record=fold.appendHistoryEntry(out,indexed(i,i%2?'agent':'user','text '+i),[],record);
 assert.equal(out.filter(item=>item.who!=='boundary').length,size);
 return reads;
}
const small=slotReads(256),large=slotReads(512),legacyReads=slotReads(512,legacy);
console.log('PLAIN_FOLD_COST '+JSON.stringify({small,large,legacyReads}));
assert(large<=512*20,'plain-text fold must read bounded final slots, not scan retained rows');
assert(large<=small*2+20,'doubling complete messages must not quadruple snapshot/scanning work');
assert(legacyReads>512*512,'legacy full-array scan remains a live cost counterexample');

if(process.argv.includes('--bench')){
 // Fresh function instances keep the read-counting Proxy and heterogeneous
 // correctness cases out of the benchmark's inline caches on both sides.
 const fresh=foldSource=>load(foldSource,names,{...deps,
  ...load(read('acp-view'),['applyAcpUpdate','isUserMessage','completedTurnProcess','turnElapsed','projectAcp','agentReplies'])});
 const measured={actual:fresh(source),legacy:fresh(legacySource)};
 const entries=Array.from({length:1664},(_,i)=>indexed(i,i%2?'agent':'user',i%2?'RC44 '.repeat(819):'RC44 prompt '+i));
 const previousEntries=entries.slice(128),a=measured.actual.projectHistory(previousEntries),b=measured.legacy.projectHistory(previousEntries);
 assert.deepEqual(measured.actual.projectHistory(entries,[],a),measured.legacy.projectHistory(entries,[],b));
 const timings={actual:[],legacy:[]};
 for(let round=0;round<11;round++)for(const name of round%2?['actual','legacy']:['legacy','actual']){
  const start=performance.now();measured[name].projectHistory(entries,[],name==='actual'?a:b);
  if(round>1)timings[name].push(performance.now()-start);
 }
 const stats=values=>({medianMs:values.slice().sort((a,b)=>a-b)[values.length>>1],maxMs:Math.max(...values)});
 console.log('PLAIN_FOLD_BENCH '+JSON.stringify({entries:entries.length,retained:previousEntries.length,source:fileURLToPath(new URL('history-paint.ts',lib)),actual:stats(timings.actual),legacy:stats(timings.legacy)}));
}
console.log('history plain fold: '+checks+' differential and anchor assertions passed');
