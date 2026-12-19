import {useLayoutEffect,useMemo,useRef,useState} from 'react';
import type {AcpItem,AcpTool} from '@/lib/acp-view';
import type {HistoryRecordRef} from '@/gen/bindings/HistoryRecordRef';
export const recordToolKey=(reference:HistoryRecordRef)=>`${reference.start}:${reference.end}:${reference.item??'record'}`;
type Patch=Partial<AcpTool>&{id:string};
/** Large result records settle the original tool widget. Only small status
 * facts remain when the media/body owner goes offscreen; no second body cache. */
export function useRecordTools(owner:string,references:HistoryRecordRef[],opened:ReadonlySet<string>){
 const keys=useMemo(()=>new Set(references.map(recordToolKey)),[references]);
 const current=useRef({owner,keys});
 // The async record reader belongs to the committed viewport. A suspended
 // render for a different conversation must not advance its admission check.
 useLayoutEffect(()=>{current.current={owner,keys};},[owner,keys]);
 const [state,setState]=useState<{owner:string;records:Map<string,Patch[]>}>({owner,records:new Map()});
 const offer=(source:string,reference:HistoryRecordRef,items:AcpItem[],full:boolean)=>{
  const key=recordToolKey(reference);
  if(current.current.owner!==source||!current.current.keys.has(key))return;
  const tools=items.filter((item):item is AcpTool&{who:'tool'}=>item.who==='tool').map(item=>full?item:{id:item.id,status:item.status});
  if(!tools.length)return;
  setState(previous=>{
   if(current.current.owner!==source||!current.current.keys.has(key))return previous;
   const records=new Map(previous.owner===source?[...previous.records].filter(([key])=>current.current.keys.has(key)):[]);
   records.set(key,tools);return{owner:source,records};
  });
 };
 const patches=useMemo(()=>{
  const result=new Map<string,Patch>();
  if(state.owner===owner)for(const reference of references){
   for(const patch of state.records.get(recordToolKey(reference))??[])result.set(patch.id,patch);
  }
  return result;
 },[owner,references,state]);
 useLayoutEffect(()=>{
  setState(previous=>{
   if(previous.owner!==owner)return{owner,records:new Map()};
   const records=new Map([...previous.records].filter(([key])=>keys.has(key)));
   return records.size===previous.records.size?previous:{owner,records};
  });
 },[owner,keys]);
 const requested=useMemo(()=>{
  const result=new Set<string>();
  if(state.owner===owner)for(const [key,tools] of state.records){
   if(keys.has(key)&&tools.some(tool=>opened.has(tool.id)))result.add(key);
  }
  return result;
 },[owner,state,keys,opened]);
 return {offer,patches,requested};
}
