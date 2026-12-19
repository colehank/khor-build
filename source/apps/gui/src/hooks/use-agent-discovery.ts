import {useEffect} from 'react';
import {agentFleet} from '@/api';
import {discoveredImportAgents} from '@/lib/session-import';
import {readImportCatalog,refreshImportCatalog} from '@/lib/session-import-source';

/** Opening the picker already reads the selected catalog. Keep only that
 * source up to date while it stays open. A refresh may spawn an adapter. */
export function useAgentDiscovery(home:string|null){
  useEffect(()=>{
    if(!home)return;
    let stopped=false,timer:number;
    const active=()=>!stopped&&!document.hidden;
    const run=async()=>{
      try{
        if(!active())return;
        const fleet=await agentFleet(home);
        if(!active())return;
        const catalog=await readImportCatalog(home);
        const installed=discoveredImportAgents(fleet);
        for(const agent of catalog.agents){
          if(!active())return;
          if(!installed.has(agent.agent))continue;
          const interval=agent.status==='cannot'?6*60*60_000:agent.status==='failed'?60_000:10*60_000;
          if(agent.at_ms!==null&&Date.now()-agent.at_ms<interval)continue;
          try{
            await refreshImportCatalog(home,agent.agent);
          }catch{
            if(!active())return;
            const failed=await readImportCatalog(home).catch(()=>null);
            if(failed&&active())window.dispatchEvent(new CustomEvent('agent-catalog:updated',{detail:failed}));
          }
        }
      }catch{/* The picker owns connection and offline feedback. */}
      finally{if(!stopped)timer=window.setTimeout(run,3*60_000);}
    };
    timer=window.setTimeout(run,3*60_000);
    return()=>{stopped=true;window.clearTimeout(timer);};
  },[home]);
}
