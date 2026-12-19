import {readFileSync} from 'node:fs';
import {stripTypeScriptTypes} from 'node:module';
import assert from 'node:assert/strict';

const load=(path,name)=>new Function(stripTypeScriptTypes(readFileSync(path,'utf8'),{mode:'strip'}).replace(/^export /gm,'')+'\nreturn '+name+';')();
const Feedback=load('src/lib/navigation-feedback.ts','NavigationFeedback'),Shell=load('src/lib/shell-navigation.ts','ShellNavigation');
const feedback=new Feedback();let guard,approved;const navigation=new Shell(()=>guard??null);
let commits=0;feedback.subscribe(()=>commits++);
const go=next=>navigation.request(()=>{feedback.confirm('sessions',next);approved=next;});
go('devices');assert.equal(feedback.snapshot().next,'devices');assert.equal(approved,'devices');
feedback.settle('sessions');assert.equal(feedback.snapshot().next,'devices','old content commits cannot bounce confirmed feedback');
feedback.settle('devices');assert.equal(feedback.snapshot(),null);
let release;guard=proceed=>{release=proceed};go('files');assert.equal(feedback.snapshot(),null,'blocked routes never move the confirmed selection');
go('workspaces');release();assert.equal(feedback.snapshot().next,'workspaces');
feedback.settle('other');assert.equal(feedback.snapshot(),null,'independent programmatic routes retire stale feedback');
assert(commits>=4);navigation.dispose();
// Execute the production wide onGo and goLanding callbacks, not a second
// version of their same-seat rule. Content is still A while approval shows B.
const app=readFileSync('src/App.tsx','utf8');
const floating=app.match(/<FloatNav\b[^]*?\/>/)?.[0];
for(const prop of ['onGo={narrowNavigation}','onMore={navigationMore}','onMe={navigationMe}']){
 assert(floating?.includes(prop),'Unrelated shell updates must keep the narrow navigation event stable: '+prop);
}
const wide=app.match(/const wideNavigation=useCommittedCallback\(\(key:string\)=>\{([\s\S]*?)\n\s*\}\);/)?.[1];assert(wide);
assert(app.includes('onGo={wideNavigation}')&&app.includes('onMore={navigationMore}')&&app.includes('onMe={navigationMe}'),'the stable events must be the real navigation props');
const goStart=app.indexOf('  const goLanding = '),goEnd=app.indexOf('\n  const me = ',goStart);assert(goStart>0&&goEnd>goStart);
const goSource=stripTypeScriptTypes(app.slice(goStart,goEnd),{mode:'strip'});
const pending=new Feedback();pending.confirm('sessions','devices');let folded=0,moved;
const wideGo=new Function('navigationFeedback','morePage','landing','listPane','goLanding','return key=>{'+stripTypeScriptTypes(wide)+'};')(pending,null,'sessions',{toggle(){folded++;}},key=>moved=key);
wideGo('sessions');assert.equal(folded,0,'Clicking old content A while B is visibly selected must not collapse the wide pane');assert.equal(moved,'sessions');
let transitions=0,forgot=0,screen;
const narrowGo=new Function('requestNavigation','readPerformance','navigationFeedback','morePage','landing','narrow','setSwitchingTabs','screen','forgetScroll','openRow','setScreen','startTransition','setMorePage','setLanding','seatScreen','listPane',goSource+';return goLanding;')(
 run=>run(),()=>{},pending,null,'sessions',true,()=>{},'detail',()=>forgot++,'isolated-row',value=>screen=value,run=>{transitions++;run();},()=>{},()=>{},{current:{sessions:'detail'}},{expand(){}});
narrowGo('sessions');assert.equal(forgot,0,'The old actual seat is not a repeat of the visible pending choice');assert.equal(transitions,1);assert.equal(screen,'detail');
pending.settle('sessions');wideGo('sessions');assert.equal(folded,1,'A genuinely current wide choice still toggles its pane');
narrowGo('sessions');assert.equal(forgot,1,'A genuinely current narrow choice still returns to its root');assert.equal(screen,'list');assert.equal(transitions,1);
console.log('PASS navigation feedback: approved light selection precedes content, stale/blocked destinations cannot overwrite it');

// Run the production wide callback through a frame and the following task.
// Confirming an icon must not force destination layout into its first frame.
{
 const admitted=new Shell(()=>null),indicator=new Feedback(),landed=[];
 const frames=new Map(),tasks=new Map();let serial=0;
 const enqueue=map=>fn=>{const id=++serial;map.set(id,fn);return id};
 const tick=map=>{const batch=[...map.values()];map.clear();batch.forEach(fn=>fn())};
 const timers={requestAnimationFrame:enqueue(frames),cancelAnimationFrame:id=>frames.delete(id),setTimeout:enqueue(tasks),clearTimeout:id=>tasks.delete(id)};
 const scope={requestNavigation:admitted.request,readPerformance:()=>{},navigationFeedback:indicator,morePage:null,landing:'sessions',narrow:false,setSwitchingTabs:()=>{},setScreen:()=>{},startTransition:run=>run(),setMorePage:()=>{},setLanding:key=>landed.push(key),listPane:{expand(){}},seatScreen:{current:{}}};
 const go=new Function(...Object.keys(scope),goSource+';return goLanding;')(...Object.values(scope));
 const saved=new Map(Object.keys(timers).map(key=>[key,globalThis[key]]));
 try{
  Object.assign(globalThis,timers);
  go('devices');assert.equal(indicator.snapshot().next,'devices');
  assert.deepEqual(landed,[],'an accepted desktop click must leave the next frame for its selection');
  tick(frames);assert.deepEqual(landed,[],'heavy content cannot start in the leading animation frame');
  go('workspaces');tick(frames);tick(tasks);
  assert.deepEqual(landed,['workspaces'],'latest rapid choice wins');
  go('devices');admitted.request(()=>landed.push('settings'));tick(frames);tick(tasks);
  assert.deepEqual(landed,['workspaces','settings']);assert.equal(indicator.snapshot(),null);
  go('devices');admitted.dispose();tick(frames);tick(tasks);assert.equal(landed.length,2);
  admitted.activate();go('devices');indicator.settle('other');tick(frames);tick(tasks);assert.equal(landed.length,2);
  go('devices');tick(tasks);tick(frames);tick(tasks);assert.equal(landed.length,3,'hidden windows still commit once');
 }finally{for(const [key,fn] of saved){if(fn===undefined)delete globalThis[key];else globalThis[key]=fn}}
}
