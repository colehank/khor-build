import {useEffect,useRef,useState} from 'react';
import {fetchSubscriptionCandidates,type DeviceRow} from '@/api';
import type {SubscriptionCandidate} from '@/gen/bindings/SubscriptionCandidate';
import {importMachineAway} from '@/components/ImportPicker';

export type DiscoveredSubscription=SubscriptionCandidate&{device:DeviceRow};
type Source={rows:SubscriptionCandidate[]|null;error:string|null;loading:boolean};
export const subscriptionKey=(row:DiscoveredSubscription)=>`${row.device.id}/${row.provider}`;
export const subscriptionMachines=(devices:DeviceRow[])=>devices.filter(device=>device.hosts&&!device.sponsor).sort((a,b)=>Number(b.me)-Number(a.me)||a.shown.localeCompare(b.shown));

/** Provider-filtered login and the discovery page share one request lifetime.
 * Device polling does not repeat discovery; reachability and explicit refresh do. */
export function useSubscriptionDiscovery(machines:DeviceRow[]){
 const [sources,setSources]=useState<Record<string,Source>>({}),[revision,setRevision]=useState(0);
 const epoch=useRef(0);
 const key=machines.map(device=>`${device.id}:${importMachineAway(device)??''}`).sort().join(',');
 useEffect(()=>{
  const turn=++epoch.current;
  setSources(old=>Object.fromEntries(machines.map(device=>[device.id,importMachineAway(device)
   ?{rows:null,error:importMachineAway(device),loading:false}
   :{rows:old[device.id]?.rows??null,error:null,loading:true}])));
  for(const device of machines){
   if(importMachineAway(device))continue;
   void fetchSubscriptionCandidates(device.id).then(rows=>{
    if(epoch.current===turn)setSources(old=>({...old,[device.id]:{rows:[...new Map(rows.map(row=>[row.provider,row])).values()],error:null,loading:false}}));
   },error=>{
    if(epoch.current===turn)setSources(old=>({...old,[device.id]:{rows:null,error:String(error instanceof Error?error.message:error),loading:false}}));
   });
  }
  return()=>{epoch.current++;};
  // The stable identity/reachability key deliberately excludes periodic vitals.
  // eslint-disable-next-line react-hooks/exhaustive-deps
 },[key,revision]);
 const source=(device:DeviceRow):Source=>importMachineAway(device)
  ?{rows:null,error:importMachineAway(device),loading:false}:sources[device.id]??{rows:null,error:null,loading:true};
 const rows:DiscoveredSubscription[]=machines.flatMap(device=>(source(device).rows??[]).map(row=>({...row,device})));
 const pending=machines.some(device=>source(device).loading);
 const failed=machines.filter(device=>source(device).error).map(device=>({device,error:source(device).error!}));
 const ready=(home:string)=>{const device=machines.find(device=>device.id===home);return !!device&&!source(device).loading&&!source(device).error;};
 return {rows,pending,failed,ready,refresh:()=>setRevision(value=>value+1)};
}
