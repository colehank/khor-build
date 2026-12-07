import type {AcpTool} from './acp-view';
import {retainHistoryRecord} from './history-record-budget';
import {HistoryReadError} from './history-record-error';

type Entry={promise:Promise<AcpTool>;stop:AbortController;users:number;bytes:number;release?:()=>void;idle?:ReturnType<typeof setTimeout>};
const entries=new Map<string,Entry>();
const CACHE_BYTES=24*1024*1024,CACHE_ENTRIES=8;
const size=(value:unknown):number=>typeof value==='string'?value.length*2:value&&typeof value==='object'?Object.values(value).reduce<number>((bytes,part)=>bytes+size(part),0):0;
const remove=(key:string,entry:Entry)=>{if(entries.get(key)!==entry)return;entries.delete(key);clearTimeout(entry.idle);entry.stop.abort();entry.release?.();entry.release=undefined};
function trim(){
 let bytes=0,count=0;for(const entry of entries.values())if(entry.release){bytes+=entry.bytes;count++}
 for(const [key,entry]of entries){if(bytes<=CACHE_BYTES&&count<=CACHE_ENTRIES)break;if(!entry.users&&entry.release){bytes-=entry.bytes;count--;remove(key,entry)}}
}
/** A viewport exit does not restart a large attachment. Shared reads survive
 * brief virtualization/visibility changes; unused work retires after 15s.
 * Decoded revisits use a bounded LRU within the shared 64MiB display budget. */
export function acquireHistoryMedia(key:string,load:(signal:AbortSignal)=>Promise<AcpTool>){
 let entry=entries.get(key);
 if(!entry){
  trim();const stop=new AbortController();
  entry={stop,users:0,bytes:0,promise:undefined!};const owner=entry;
  let deadline:ReturnType<typeof setTimeout>;
  const cancelled=new Promise<never>((_,reject)=>stop.signal.addEventListener('abort',()=>reject(new HistoryReadError('Attachment read cancelled')),{once:true}));
  const timeout=new Promise<never>((_,reject)=>{deadline=setTimeout(()=>{stop.abort();reject(new HistoryReadError('Attachment read timed out'))},60_000)});
  owner.promise=Promise.race([Promise.resolve().then(()=>load(stop.signal)),timeout,cancelled]).then(body=>{
   if(stop.signal.aborted)throw new HistoryReadError('Attachment read cancelled');
   owner.bytes=size(body);owner.release=retainHistoryRecord(body);clearTimeout(owner.idle);trim();return body;
  }).catch(error=>{remove(key,owner);throw error}).finally(()=>clearTimeout(deadline));
  entries.set(key,owner);
 }
 clearTimeout(entry.idle);entries.delete(key);entries.set(key,entry);entry.users++;
 const owner=entry;let released=false;
 return {promise:entry.promise,release(){
  if(released)return;released=true;owner.users--;
  if(!owner.users&&entries.get(key)===owner){if(owner.release)trim();else owner.idle=setTimeout(()=>remove(key,owner),15_000)}
 }};
}
