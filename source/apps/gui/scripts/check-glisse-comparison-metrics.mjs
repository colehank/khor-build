// Comparison validation only; no SDK build or native acceptance is run here.
import assert from 'node:assert/strict';
import {compareGlisseSurfaces,GLISSE_GROUPS} from './installed-gui/glisse-comparison.mjs';
import {summarizeInstalledControl} from './installed-gui/metrics.mjs';
const samples=[{stage:'frame',at:0,duration:16},{stage:'frame',at:16,duration:16},{stage:'input.key',at:50},{stage:'selection.commit',at:52},{stage:'frame',at:64,duration:16}];
const keyboard=summarizeInstalledControl({samples});const dom=summarizeInstalledControl({samples:samples.map(sample=>sample.stage==='selection.commit'?{...sample,stage:'selection.dom'}:sample)});assert.equal(dom.firstFeedbackMs.n,1);assert.equal(keyboard.firstFeedbackMs.n,1);assert.equal(keyboard.firstFeedbackMs.p95,14);
const make=group=>({group,name:group,caseName:'wide-main',controlKind:'tab-bar',status:'measured',actions:Array.from({length:30},(_,iteration)=>({iteration})),build:{sha:'candidate',version:'rc44',installer:'artifact',platform:'windows',refreshHz:60},native:{runtime:'WebView2',targetProof:'same-actual-target'},context:{width:1200,height:900,dpr:1,theme:'dark',coarse:false,reducedMotion:false,refraction:'off',implementation:'glisse',controlWidth:320,controlHeight:56},manifest:{sdk:'1.0.2',lockIntegrity:'frozen-lock',sdkEntrySha256:'sdk',appCssSha256:'css'},metrics:{baselineFrameMs:16,frames:{n:100,p50:16,p95:16,max:16},firstFeedbackMs:{n:30,p50:16,p95:16,max:16},gapsOver3T:0}});
const records=GLISSE_GROUPS.map(make);assert.equal(compareGlisseSurfaces(records).passedNumeric,true);
assert.throws(()=>compareGlisseSurfaces(records.slice(1)),/3/);
const changed=structuredClone(records);changed[1].context.width=390;assert.throws(()=>compareGlisseSurfaces(changed),/environment/);
const other=structuredClone(records);other[1].native.targetProof='another-WebView';assert.throws(()=>compareGlisseSurfaces(other),/same installed/);
const probes=structuredClone(records);probes[1].instrumentation='production';assert.throws(()=>compareGlisseSurfaces(probes),/instrumentation differs/);
const native=structuredClone(records);native[2].context.implementation='native-navigation';assert.equal(compareGlisseSurfaces(native).passedNumeric,false);assert.equal(compareGlisseSurfaces(native).status,'different-native-navigation-implementation');
const empty=structuredClone(records);empty[2].metrics.firstFeedbackMs={n:0,p95:null};assert.equal(compareGlisseSurfaces(empty).passedNumeric,false);
const slow=structuredClone(records);slow[2].metrics.frames.p95=40;assert.equal(compareGlisseSurfaces(slow).passedNumeric,false);
const busyIdle=structuredClone(records);busyIdle[2].metrics.baselineFrameMs=32;busyIdle[2].metrics.frames.p95=32;busyIdle[2].metrics.frames.max=32;assert.equal(compareGlisseSurfaces(busyIdle).passedNumeric,false,'a slow app idle must not inflate its own acceptance threshold');
console.log('PASS three-group comparison: keyboard feedback, native/environment/source pairing, empty-sample refusal and per-group numeric targets');
