// Production metadata helpers + the rail's actual derived render state. No DOM,
// timing surrogate or backend. --bench adds a small 20480-turn Node benchmark.
import assert from 'node:assert/strict';
import {readFileSync,writeFileSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {stripTypeScriptTypes} from 'node:module';
import {fileURLToPath} from 'node:url';
import {join,isAbsolute} from 'node:path';

const gui=fileURLToPath(new URL('..',import.meta.url));
const turnsSource=readFileSync(join(gui,'src/lib/history-turns.ts'),'utf8');
const moduleCode=stripTypeScriptTypes(turnsSource.replace(/^import[^\n]*\n/gm,''),{mode:'strip'}).replace(/^export /gm,'');
const library=new Function(moduleCode+';return {mergeHistoryTurns,enrichHistoryTurns:typeof enrichHistoryTurns==="function"?enrichHistoryTurns:undefined,historyTurnIndex:typeof historyTurnIndex==="function"?historyTurnIndex:undefined};')();
const railSource=readFileSync(join(gui,'src/components/history/HistoryTurnRail.tsx'),'utf8');
const virtualSource=readFileSync(join(gui,'src/components/VirtualRows.tsx'),'utf8');

function railRenderer(rail,virtual){
 const start=rail.indexOf('  const indexed = '),end=rail.indexOf('  useEffect(() => {\n    setRemote',start);assert(start>0&&end>start);
 const keepStart=virtual.indexOf('  const keep = '),keepEnd=virtual.indexOf('  const bufferedRange',keepStart);assert(keepStart>0&&keepEnd>keepStart);
 const definition=virtual.match(/function virtualKeyIndex[\s\S]*?^}/m)?.[0];
 const indexedKey=definition?new Function(stripTypeScriptTypes(definition)+';return virtualKeyIndex;')():undefined;
 const keep=new Function('items','itemKey','focusedKey','retainedKey','focus','keyIndex','virtualKeyIndex',stripTypeScriptTypes(virtual.slice(keepStart,keepEnd))+';return keep;');
 let slot=0,active;const slots=[];
 const useMemo=(make,deps)=>{const at=slot++,before=slots[at];if(!before||before.deps.length!==deps.length||deps.some((value,index)=>!Object.is(value,before.deps[index])))slots[at]={deps,value:make()};return slots[at].value;};
 const render=new Function('useMemo','useCallback','useHistoryReadingTurn','useVirtualRows','mergeHistoryTurns','enrichHistoryTurns','historyTurnIndex','directory','current','observed','favoritesOnly','favorites','open','pointerTurn','scroller','readingRows','window','TICK_HEIGHT','lookupKey',stripTypeScriptTypes(rail.slice(start,end))+';return {indexed,locations,activeIndex,highlightedIndex,previewTurn,keep:rows.keep,preview:typeof previewFor==="function"?previewFor(lookupKey):previews.get(lookupKey)};');
 return state=>{slot=0;active=state.active;return render(useMemo,(fn,deps)=>useMemo(()=>fn,deps),()=>active,(items,key,_height,options)=>({keep:keep(items,key,undefined,options.retainedKey,undefined,options.keyIndex,indexedKey)}),library.mergeHistoryTurns,library.enrichHistoryTurns,library.historyTurnIndex,state.directory,state.current,state.observed??EMPTY,state.favoritesOnly??false,state.favorites??EMPTY,state.open??null,state.pointerTurn??null,{},EMPTY,{latest:true},24,state.lookupKey??state.active);};
}
const EMPTY=Object.freeze([]),COUNT=20480,entry=index=>`${(index+1)*4096}:0`;
const plain=index=>({entry:entry(index),before:'source-'+index,atMs:index,prompt:'Question '+index,reply:'Reply '+index});
const current=(reply)=>Array.from({length:8},(_,offset)=>{const index=COUNT-8+offset;return{...plain(index),before:'window-'+index,...(reply?{reply}:{} )};});
const semantic=rows=>rows.map(({entry,before,atMs,prompt,reply})=>({entry,before,atMs,prompt,reply}));

let reads=0;
const directory=Object.freeze(Array.from({length:COUNT},(_,index)=>Object.freeze({...plain(index),get entry(){reads++;return entry(index);}})));
const render=railRenderer(railSource,virtualSource),base={directory,current:current(),active:entry(COUNT-2)};
const first=render(base);reads=0;let changed=0;
for(let i=0;i<30;i++)if(render({...base,current:current(),active:entry(COUNT-2-i)}).indexed!==first.indexed)changed++;
assert.equal(changed,0,'equivalent window previews rebuild the 20480-turn directory every render');
assert(reads<=60,'scroll/retained-key lookup still walks the full directory');
assert(library.enrichHistoryTurns&&library.historyTurnIndex&&virtualSource.includes('keyIndex'));

const edited=render({...base,current:current('New bounded reply')});
assert.equal(edited.preview.reply,'New bounded reply');assert.equal(edited.preview.before,'source-'+(COUNT-2));assert.equal(edited.preview.atMs,COUNT-2);
assert.equal(first.preview.reply,'Reply '+(COUNT-2),'enrichment must not mutate a previously published preview');
assert.equal(render({...base,current:current('New bounded reply')}).indexed,edited.indexed,'equivalent changed previews must also reuse their result');
assert.equal(render({...base,current:[]}).preview.reply,'Reply '+(COUNT-2),'a departed window cannot leave stale local preview text');
const snapshot=directory.map((turn,index)=>({...turn,prompt:'Reset '+index,before:'new-source-'+index,atMs:9000+index}));
const reset=render({...base,directory:snapshot,current:[]});assert.equal(reset.preview.prompt,'Reset '+(COUNT-2));assert.equal(reset.preview.before,'new-source-'+(COUNT-2));assert.equal(reset.preview.atMs,9000+COUNT-2);
const prepended=[{entry:'1:0',before:'first',prompt:'First'},...snapshot];
const moved=render({...base,directory:prepended,current:[]});assert.equal(moved.activeIndex,COUNT-1);assert.deepEqual(moved.keep,[COUNT-1]);
const empty=render({...base,directory:[],current:[]});assert.equal(empty.activeIndex,-1);assert.equal(empty.highlightedIndex,-1);assert.equal(empty.preview,undefined);assert.deepEqual(empty.keep,[]);
const partial=current(),cold=render({...base,directory:null,observed:partial});assert.equal(cold.locations.length,8);assert.equal(cold.preview.before,'window-'+(COUNT-2),'the first partial page must remain readable before directory completion');
assert.equal(render({...base,current:[]}).preview.before,'source-'+(COUNT-2),'the authoritative directory replaces the partial page cursor');

const favorites=[{entry:entry(8),before:'saved-8'},{entry:'missing:0',before:'saved-missing'},{entry:entry(8),before:'duplicate-saved-8'}];
const saved=render({...base,current:[],favoritesOnly:true,favorites,active:entry(8),open:'missing:0'});
assert.deepEqual(saved.locations.map(turn=>turn.before),['source-8','saved-missing','source-8']);assert.equal(saved.activeIndex,0,'favorite duplicates retain first-position semantics');assert.equal(saved.highlightedIndex,1);assert.equal(saved.previewTurn,favorites[1]);assert.deepEqual(saved.keep,[1]);
const savedReset=render({...base,directory:[],current:[],favoritesOnly:true,favorites,active:entry(8),open:entry(8)});assert.equal(savedReset.preview,undefined);assert.equal(savedReset.previewTurn,favorites[0]);assert.equal(savedReset.locations[0].before,'saved-8');
const removed=render({...base,current:[],favoritesOnly:true,favorites:[favorites[1]],active:entry(8),open:'missing:0'});assert.equal(removed.activeIndex,-1);assert.equal(removed.highlightedIndex,0);assert.deepEqual(removed.keep,[0]);assert.equal(removed.locations[0],favorites[1]);
const duplicates=[plain(1),plain(2),{...plain(1),before:'last-source',prompt:'Last directory value'}];
const overlay=[{...plain(1),before:'must-not-win',atMs:12345,prompt:'Enriched',reply:''},{...plain(1),prompt:'',reply:'Newest reply'},{...plain(3),prompt:'Cannot create a ghost'}];
assert.deepEqual(semantic(library.enrichHistoryTurns(duplicates,overlay)),semantic(library.mergeHistoryTurns(duplicates,overlay,true)));
const stable=library.enrichHistoryTurns(duplicates,overlay);assert.equal(library.enrichHistoryTurns(duplicates,overlay.map(turn=>({...turn}))),stable);
const unknown=library.enrichHistoryTurns(duplicates,[plain(3)]);assert.deepEqual(unknown.map(turn=>turn.entry),[entry(1),entry(2)]);
const firstReader=library.enrichHistoryTurns(duplicates,[{...plain(1),reply:'Reader A'}]);library.enrichHistoryTurns(duplicates,[{...plain(1),reply:'Reader B'}]);assert.equal(firstReader[0].reply,'Reader A');assert.equal(library.enrichHistoryTurns(duplicates,[{...plain(1),reply:'Reader A'}])[0].reply,'Reader A','interleaved windows must never accumulate each other’s overlay');
let seed=44;const random=limit=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed%limit;};
for(let sample=0;sample<120;sample++){
 const dir=Object.freeze(Array.from({length:random(40)},(_,index)=>Object.freeze({...plain(random(20)),before:'snapshot-'+sample+'-'+index})));
 for(let update=0;update<4;update++){
  const contributions=Array.from({length:random(24)},()=>({...plain(random(25)),prompt:random(2)?'Local '+random(8):'',reply:random(2)?'Answer '+random(8):undefined}));
  assert.deepEqual(semantic(library.enrichHistoryTurns(dir,contributions)),semantic(library.mergeHistoryTurns(dir,contributions,true)),'authoritative data/cursor/order semantics differ');
 }
 assert.deepEqual(semantic(library.enrichHistoryTurns(dir,[])),semantic(library.mergeHistoryTurns(dir,[],true)));
}

const definition=virtualSource.match(/function virtualKeyIndex[\s\S]*?^}/m)?.[0];assert(definition);
const keyIndex=new Function(stripTypeScriptTypes(definition)+';return virtualKeyIndex;')();
const before=[plain(0),plain(1)],after=[plain(2),...before],key=turn=>turn.entry,index={items:before,get:value=>value===entry(1)?1:undefined};
assert.equal(keyIndex(before,key,entry(1),index),1);assert.equal(keyIndex(after,key,entry(1),index),2,'a previous snapshot cannot lend its index after prepend');
assert.equal(keyIndex(after,key,entry(1),{items:after,get:()=>0}),2,'a wrong-key candidate must fall back to the current list');
assert.equal(keyIndex(before,key,entry(1),{items:before,get:()=>900}),1);assert.equal(keyIndex(before,key,'absent',index),-1);
const former=[plain(0),plain(2),plain(1)],replaced=[plain(1),plain(2),plain(1)];assert.equal(keyIndex(replaced,key,entry(1),{items:former,get:()=>2}),0,'same key at an old index cannot conceal a new first duplicate');
const keepStart=virtualSource.indexOf('  const keep = '),keepEnd=virtualSource.indexOf('  const bufferedRange',keepStart);
const keep=new Function('items','itemKey','focusedKey','retainedKey','focus','keyIndex','virtualKeyIndex',stripTypeScriptTypes(virtualSource.slice(keepStart,keepEnd))+';return keep;');
assert.deepEqual(keep(after,key,entry(1),entry(0),{index:0},{items:after,get:value=>new Map([[entry(2),0],[entry(0),1],[entry(1),2]]).get(value)},keyIndex),[2,1,0],'focused, retained and keyboard rows preserve their original keep contract');
assert.equal(library.historyTurnIndex(favorites).get(entry(8)),0);assert.equal(library.historyTurnIndex(favorites),library.historyTurnIndex(favorites));
console.log('PASS 20480-turn actual rail derivation: constant hot lookup, preview freshness, source reset/prepend, bookmarks/duplicates, key-index snapshot fallback');

if(process.argv.includes('--bench')){
 const root=join(gui,'../..'),ref=process.env.KHOR_TURN_BENCH_BASE??'7225a35ed';assert(/^[a-f0-9]{9,40}$/.test(ref));
 const oldRail=execFileSync('git',['show',ref+':apps/gui/src/components/history/HistoryTurnRail.tsx'],{cwd:root,encoding:'utf8'}),oldVirtual=execFileSync('git',['show',ref+':apps/gui/src/components/VirtualRows.tsx'],{cwd:root,encoding:'utf8'});
 const samples=[];
 for(const mode of [1,2,3])for(let batch=0;batch<5;batch++)for(const candidate of batch%2?[true,false]:[false,true]){
  const data=Array.from({length:COUNT},(_,index)=>plain(index));
  const view=railRenderer(candidate?railSource:oldRail,candidate?virtualSource:oldVirtual),state={directory:data,current:current(),active:entry(COUNT-2)};
  const start=performance.now();view(state);const firstMs=performance.now()-start,began=performance.now();
  for(let i=0;i<30;i++)view({...state,active:entry(COUNT-2-i),...(mode===2?{current:current()}:mode===3?{current:current('Chunk '+i)}:{})});
  samples.push({modeCode:mode,implementationCode:candidate?2:1,batch,firstMs,hot30Ms:performance.now()-began});
 }
 const sourceCommit=execFileSync('git',['rev-parse','HEAD'],{cwd:root,encoding:'utf8'}).trim();
 const sourceDirty=execFileSync('git',['status','--porcelain','--','apps/gui/src/components/VirtualRows.tsx','apps/gui/src/components/history/HistoryTurnRail.tsx','apps/gui/src/lib/history-turns.ts','apps/gui/scripts/check-history-turn-index.mjs'],{cwd:root,encoding:'utf8'}).trim().length>0;
 const report={schema:1,diagnosticOnly:true,baseline:ref,sourceCommit,sourceDirty,turns:COUNT,rounds:30,scope:'Node metadata/actual rail derivation microbenchmark; not installed frame acceptance',samples};
 const out=process.env.KHOR_TURN_BENCH_OUT;if(out){assert(isAbsolute(out));writeFileSync(out,JSON.stringify(report,null,2));}
 console.log(JSON.stringify(report));
}
