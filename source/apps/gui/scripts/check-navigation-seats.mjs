// Evaluate the actual App seat derivation, with React's memo boundary controlled.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
const app=readFileSync(new URL('../src/App.tsx',import.meta.url),'utf8');
const start=app.indexOf('  const navOrder = useNavOrder();'),end=app.indexOf('  // **Each seat keeps its place**',start);
assert(start>0&&end>start);
const strip=app.slice(app.indexOf('  const strip = ('),app.indexOf('  /** The SDK trigger'));
const seats=strip.match(/seats=\{([^\n]+)\}/)?.[1],more=strip.match(/more=\{([^\n]+)\}/)?.[1];assert(seats&&more);
const source=stripTypeScriptTypes(app.slice(start,end),{mode:'strip'});
let order=['devices','sessions','quota','workspaces','browser'],language='en',unread=0,index=0;
const slots=[],useMemo=(make,deps)=>{const at=index++,old=slots[at];if(!old||old.deps.length!==deps.length||deps.some((value,i)=>!Object.is(old.deps[i],value)))slots[at]={deps,value:make()};return slots[at].value;};
const make=new Function('useNavOrder','landings','blockedOrUnread','NAV_SHOWN','speaking','useMemo',source+';return {seats:'+seats+',more:'+more+'};');
const render=()=>{index=0;return make(()=>order,()=>['sessions','devices','quota','workspaces','browser'].map(key=>({key,name:language+':'+key,glyph:{key}})),unread,4,()=>language,useMemo);};
const initial=render();
for(let i=0;i<30;i++){const next=render();assert.equal(next.seats,initial.seats,'unrelated App updates recreate the wide navigation items');assert.equal(next.more,initial.more);}
assert.deepEqual(initial.seats.map(row=>row.key),order.slice(0,4));assert.equal(initial.seats.find(row=>row.key==='sessions').badge,0);
unread=3;const badge=render();assert.equal(badge.seats.find(row=>row.key==='sessions').badge,3);assert.notEqual(badge.seats,initial.seats);
language='zh';const translated=render();assert(translated.seats.every(row=>row.name.startsWith('zh:')));assert(translated.more.every(row=>row.name.startsWith('zh:')));
order=['browser','quota','devices','workspaces','sessions'];const reordered=render();assert.deepEqual(reordered.seats.map(row=>row.key),order.slice(0,4));assert.equal(reordered.more[0].key,'sessions');assert.equal(reordered.more[0].badge,3);
unread=0;assert.equal(render().more[0].badge,0,'a cleared overflow badge must reach zero');
console.log('PASS actual navigation seats: stable unrelated commits, current order, translated labels, visible/overflow badge updates');
