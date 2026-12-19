// Exercise the chat's real range policy without a DOM or a timing surrogate.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';

const source=readFileSync('src/components/VirtualRows.tsx','utf8');
const definition=source.match(/function chatMountRange\([\s\S]*?^}/m)?.[0];
assert.match(source,/defaultRangeExtractor\(bufferedRange \? bufferedRange\(range\) : range\), \.\.\.keep/);
assert(definition);
const makeRange=Function(stripTypeScriptTypes(definition)+';return chatMountRange')();
const extract=makeRange();
const initial={startIndex:300,endIndex:311,count:800,overscan:5};
const policy=(range)=>{
  const next=extract(range);
  const first=Math.max(0,next.startIndex-next.overscan),last=Math.min(next.count-1,next.endIndex+next.overscan);
  assert.equal(next.count,range.count);
  assert(first<=Math.max(0,range.startIndex-2)&&last>=Math.min(range.count-1,range.endIndex+2),'lost visible or adjacent rows');
  assert(last-first<=range.endIndex-range.startIndex+range.overscan*2,'mounted more than the original budget');
  return [first,last];
};
let previous=policy(initial),changes=0;
for(let i=0;i<30;i++){
  const offset=[1,2,1,0,-1,-2,-1,0][i%8];
  const current=policy({...initial,startIndex:300+offset,endIndex:311+offset});
  if(current[0]!==previous[0]||current[1]!==previous[1])changes++;
  previous=current;
}
assert.equal(changes,0,'small wheel reversals churn the overscan rows');
for(const count of [1,4,50,800,71,800]){
  for(const startIndex of [0,1,2,count-1,Math.floor(count/2),0].filter(n=>n<count)){
    for(const length of [8,1,80,12]){
      const range={...initial,count,startIndex,endIndex:Math.min(count-1,startIndex+length-1)};
      const snapshot={...range};
      policy(range);assert.deepEqual(range,snapshot);
    }
  }
}
console.log('PASS chat mount range: 30 reversals, jumps, resize and shrink within the original row budget');
