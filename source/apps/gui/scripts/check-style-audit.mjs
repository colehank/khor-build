// Aggregator/cleanup protocol only. No renderer performance is fabricated.
import assert from 'node:assert/strict';
import {installStyleAudit,styleAuditSnapshot} from './installed-gui/style-audit.mjs';
const saved=Object.fromEntries(['window','document','Element','MutationObserver'].map(key=>[key,globalThis[key]]));
let propertyReads=0;
class NodeElement{
 constructor(classes,attributes={}){this.classes=new Set(classes);this.attributes=attributes;this.id='';this.isConnected=true;this.classList={contains:value=>this.classes.has(value)};this.style={getPropertyValue:key=>{propertyReads++;return key==='transform'?'translateX(0px)':''}}}
 hasAttribute(key){return Object.hasOwn(this.attributes,key)}getAttribute(key){return this.attributes[key]??null}closest(){return null}
}
let observer;
try{
 const lens=new NodeElement(['lg-tab-lens'],{style:'private source string'}),pill=new NodeElement([],{ 'data-pill-signal':'rejoin'}),root=new NodeElement([]);
 const copy=new NodeElement(['lg-tab-bar']);copy.parentElement=new NodeElement(['lg-tab-bar']);lens.tagName='SPAN';lens.closest=selector=>selector==='[inert][aria-hidden=true]'?copy:selector==='[data-landing-strip],[data-float-nav]'?copy:null;
 globalThis.Element=NodeElement;globalThis.window={};globalThis.document={documentElement:root,getAnimations:()=>[
  {animationName:'pill-signal-breathe',playState:'running',effect:{target:pill,getKeyframes:()=>[{boxShadow:'private colour'}]}},
  {animationName:'private unrecognized name',playState:'paused',effect:{target:lens,getKeyframes:()=>[{unknownPrivateProperty:'private value',opacity:1}]}}
 ]};
 globalThis.MutationObserver=class{constructor(callback){this.callback=callback;this.records=[];observer=this}observe(target,options){assert.equal(target,root);assert.equal(options.attributeOldValue,true)}takeRecords(){return this.records.splice(0)}disconnect(){this.disconnected=true}};
 const initial=installStyleAudit();assert.equal(initial.animations.rows[0].animationCode,2);assert.deepEqual(initial.animations.rows[0].propertyCodes,[5]);assert.equal(initial.animations.rows[1].animationCode,0);assert.deepEqual(initial.animations.rows[1].propertyCodes,[0,1]);
 observer.records.push({target:lens,attributeName:'style',oldValue:'private source string'},{target:lens,attributeName:'style',oldValue:'different private string'});
 const page={evaluate:async(run,arg)=>run(arg)},first=await styleAuditSnapshot(page,{reset:true});assert.equal(first.records,2);assert.equal(first.mutations[0].equalFinal,1);assert.equal(first.mutations[0].differentFinal,1);assert.equal(first.mutations[0].targetCode,2);assert.equal(first.mutations[0].partCode,1);assert.equal(first.mutations[0].ownerCode,6);assert.equal(first.mutations[0].tagCode,2);assert.equal(first.mutations[0].inertCopy,true);assert.equal(first.inlineProperties[0].propertyCode,2);assert(!JSON.stringify(first).includes('private'));assert(first.observerDurationMs>=0&&first.animationReadMs>=0);
 const batchReads=propertyReads;observer.records.push({target:lens,attributeName:'style',oldValue:'private source string'});await styleAuditSnapshot(page,{reset:true});assert.equal(propertyReads-batchReads,batchReads,'batch-final inline properties are inspected once per target, not per mutation record');
 const final=await styleAuditSnapshot(page,{stop:true});assert.equal(final.records,0,'phase reset does not retain old counters');assert(observer.disconnected);assert.equal(window.__rc44StyleAudit,undefined);await assert.rejects(styleAuditSnapshot(page),/not active/);
 console.log('PASS bounded numeric style/animation classification, unknown-name redaction, phase reset and observer cleanup (not native performance)');
}finally{for(const [key,value]of Object.entries(saved))if(value===undefined)delete globalThis[key];else globalThis[key]=value;}
