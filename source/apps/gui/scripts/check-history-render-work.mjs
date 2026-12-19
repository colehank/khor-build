// Source-only differential replay, not an installed frame benchmark.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import {performance} from 'node:perf_hooks';
const source=readFileSync(new URL('../src/views/ChatView.tsx',import.meta.url),'utf8');
const fn=name=>{
 const start=source.indexOf('function '+name+'(');
 return start<0?'':stripTypeScriptTypes(source.slice(start,source.indexOf('\n}',start)+2),{mode:'strip'});
};
const block=source.slice(source.indexOf('  const rowFacts='),source.indexOf('  const searchItem ='));
const compileFacts=Function('useMemo','items','timeline','completed','activity','attachments',fn('historyRowFacts')+stripTypeScriptTypes(block,{mode:'strip'})+';return rowFacts;');
const actual=(items,timeline,completed,activity,attachments)=>{
 const facts=compileFacts(f=>f(),items,timeline,completed,activity,attachments);
 return row=>typeof facts==='function'?facts(row,completed.groups.get(row.i)?.indices??activity.groups.get(row.i)?.indices??attachments.groups.get(row.i)?.indices??[row.i]):facts[timeline.indexOf(row)];
};
const oracle=(items,row,completed,activity,attachments)=>{
 const indices=completed.groups.get(row.i)?.indices??activity.groups.get(row.i)?.indices??attachments.groups.get(row.i)?.indices??[row.i];
 const records=row.reference?[row.reference]:indices.flatMap(index=>{
  const item=items[index];return [...(item?.historyRecords?.flatMap(part=>part.record?[part.record]:[])??[]),
   ...(item?.message?[{start:item.message.from,end:item.message.range.block_end}]:[])];
 });
 return {'data-history-row':'','data-history-entry':row.reference?`${row.reference.start}:${row.reference.item??0}`:items[row.i]?.historyEntries?.[0],
  'data-history-start':records.length?Math.min(...records.map(r=>r.start)):undefined,
  'data-history-end':records.length?Math.max(...records.map(r=>r.end)):undefined};
};
const empty=()=>({groups:new Map()});
let recordReads=0;
const item=(i,n=12)=>({historyEntries:[`${i*100}:0`],historyRecords:Array.from({length:n},(_,j)=>({get record(){recordReads++;return j%5?{start:i*100+j,end:i*100+j+1}:null;}})),
 ...(i%3===0?{message:{from:i*100-2,range:{block_end:i*100+n+3}}}:{})});
const items=Array.from({length:1664},(_,i)=>item(i)),timeline=items.map((_,i)=>({i,key:String(i)}));
const none=empty();
recordReads=0;
const facts=actual(items,timeline,none,none,none);
for(let frame=0;frame<30;frame++)for(const row of timeline.slice(810,818))facts(row);
const mountedRecordReads=recordReads;
assert(mountedRecordReads<=8*12,'mounted rows alone scan their contributions once per immutable items snapshot; actual reads='+mountedRecordReads);
let checks=0;
const compare=(items,rows,c=empty(),a=empty(),m=empty())=>{
 const read=actual(items,rows,c,a,m);
 for(const row of rows){assert.deepEqual(read(row),oracle(items,row,c,a,m));checks++;}
};
const mixed=[item(0),{},item(2,0),item(3),item(4,3),{historyEntries:['nan'],historyRecords:[{record:{start:NaN,end:Infinity}}]}];
const rows=[...mixed.map((_,i)=>({i})),{i:1,reference:{start:2,end:70,item:3}},{i:99,reference:{start:0,end:1,item:null}}];
const completed={groups:new Map([[0,{indices:[0,2,3]}]])},activity={groups:new Map([[0,{indices:[4]}],[3,{indices:[3,4]}]])},attachments={groups:new Map([[0,{indices:[1]}],[4,{indices:[1,4]}]])};
compare(mixed,rows,completed,activity,attachments);
compare(mixed,rows,empty(),activity,attachments); // fold precedence changes
compare(mixed,rows); // expand all owners again
compare([item(8),...mixed],rows.map(r=>({...r,i:r.i+1}))); // prepend
compare(mixed.slice(2),mixed.slice(2).map((_,i)=>({i}))); // eviction
compare([],[]); // reset never reuses former array offsets
compare([{...mixed[0],historyRecords:[{record:{start:0,end:9999}}]}],[{i:0}]); // same key, changed source
compare([{...mixed[0],message:{from:-30,range:{block_end:40000}}}],[{i:0}]);
// Recompute every row of a 20480-row directory-like shape, including grouping
// changes and native raw rows. This verifies the whole lazy result, not just
// the eight mounted rows used for the cost assertion.
const large=Array.from({length:20480},(_,i)=>item(i,2));
compare(large,large.map((_,i)=>i%17===0?{i,reference:{start:i,end:i+1,item:0}}:{i}));
const benchmark=(read,count)=>{const before=performance.now();for(let i=0;i<count;i++)read();return performance.now()-before;};
const legacyMs=benchmark(()=>timeline.map(row=>oracle(items,row,none,none,none)),20);
const mountedMs=benchmark(()=>{const read=actual(items,timeline,none,none,none);for(const row of timeline.slice(810,818))read(row);},20);
console.log(JSON.stringify({checks,mountedRecordReads,legacyRetainedRecords:1664*12,legacyMs,mountedMs}));

// TanStack getVirtualItems refreshes measurements before exposing held-offset
// rows. Copying every measured row is unnecessary to inspect the first mounted
// measured row. Keep the former takeSnapshot algorithm as a differential oracle.
const legacySettling=instance=>{
 const snapshot=instance.takeSnapshot();
 const drawn=instance.getVirtualItems().find(row=>snapshot.some(base=>base.key===row.key));
 const base=drawn&&snapshot.find(row=>row.key===drawn.key);
 return !!base&&base.start-drawn.start>1;
};
const settlingSource=fn('historyLayoutSettling');
const settling=settlingSource?Function(settlingSource+';return historyLayoutSettling;')():legacySettling;
let measurementReads=0;
const model=(count,hold,measured=new Set([810,811,812]))=>{
 const base=Array.from({length:count},(_,index)=>({key:String(index),index,start:index*70,size:70,end:(index+1)*70,lane:0}));
 const measurementsCache=new Proxy(base,{get(target,key){if(/^\d+$/.test(String(key)))measurementReads++;return target[key];}});
 return {measurementsCache,itemSizeCache:new Map([...measured].map(index=>[String(index),70])),
  getVirtualItems:()=>base.slice(808,816).map(row=>({...row,start:row.start-hold,end:row.end-hold})),
  takeSnapshot(){return Array.from(measurementsCache).filter(row=>this.itemSizeCache.has(row.key)).map(row=>({...row}));}};
};
for(const hold of [-3,0,.5,1,1.01,70])for(const measured of [new Set(),new Set([1,2]),new Set([810,811]),new Set([808,815])]){
 const instance=model(1664,hold,measured);
 assert.equal(settling(instance),legacySettling(instance),'measured/unmeasured rows, held and settled native offsets agree');
}
measurementReads=0;settling(model(1664,80));
assert(measurementReads<=8,'prefetch settling only reads mounted measurement bounds; actual='+measurementReads);
if(settlingSource)assert(source.includes('const settling=historyLayoutSettling(instance);'),'real prefetch location uses the bounded check');
console.log(JSON.stringify({settlingChecks:24,measurementReads,legacySnapshotRows:1664}));

// Moving the reading checkpoint on ordinary text cannot invalidate the
// virtualizer's item list. A checkpoint inside a foldable group still protects it.
{
 const begin=source.indexOf('\n',source.indexOf('  const [openedWork,'));
 const end=source.indexOf('  const rowFacts=',begin);
 const program=stripTypeScriptTypes(source.slice(begin,end),{mode:'strip'});
 const items=Array.from({length:1664},(_,i)=>({who:'agent',historyKey:'k'+i,historyEntries:['entry'+i]}));
 const make=Function('useMemo','completedHistoryWork','items',`
   const activity={owner:new Map()},attachments={owner:new Map()},activityRowKeys=new Map();
   const historyEpoch=0,sourceBinding="binding",id="demo",away=true,readingKey=()=>id;
   const readingPlaces=new Map(),open=new Set(),openedActivities=new Map(),openedWork=new Map();
   const recordSlots=Array.from({length:items.length+1},()=>[]);
   const paint={projection:{steps:[]},past:items};
   return (entry,matchedEntry)=>{
     readingPlaces.set(id,{entry});
     ${program}
     return {timeline,completed};
   };`);
 const slots=[];
 let step=0,scans=0;
 const memo=(factory,deps)=>{
   const i=step++;
   if(!slots[i]||deps.some((value,j)=>!Object.is(value,slots[i].deps[j])))slots[i]={deps,value:factory()};
   return slots[i].value;
 };
 const view=make(memo,()=>{scans++;return [{keys:['k3','k4'],elapsed:20}]},items);
 const move=(i,match)=>{step=0;return view('entry'+i,match)};
 const initial=move(99);
 assert.equal(initial.completed.owner.get(4),3);
 let changed=0;
 for(let i=100;i<130;i++)if(move(i).timeline!==initial.timeline)changed++;
 assert.equal(changed,0,'moving over ordinary messages must preserve the virtual timeline');
 assert.equal(move(4).completed.owner.has(4),false);
 assert.equal(move(4,'entry3').completed.owner.get(4),3);
 assert.equal(move(3).completed.owner.has(4),false);
 assert.equal(move(5).completed.owner.get(4),3);
 assert.equal(scans,1);
 console.log('PASS 30 ordinary scroll checkpoints retained the item list, group and match overrides preserved');
}
