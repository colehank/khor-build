import {useEffect} from 'react';
import {agentFleet,fetchDevices} from '@/api';
import {installedImportAgents} from '@/lib/session-import';
import {readImportCatalog,refreshImportCatalog} from '@/lib/session-import-source';
import {importMachineAway} from '@/components/ImportPicker';

/** A cached directory refresh, separate from the frequent session-list poll.
 * Two sources at most; a hidden/locked app starts no further work. Bodies are
 * read only when a person opens a session. */
export function useAgentDiscovery(enabled:boolean){
  useEffect(()=>{
    if(!enabled)return;
    let stopped=false,timer:ReturnType<typeof setTimeout>|undefined;
    const run=async()=>{
      try{
        if(document.hidden)return;
        const machines=(await fetchDevices()).filter(machine=>machine.hosts&&!machine.sponsor&&(machine.me||importMachineAway(machine)===null));
        let index=0;
        const machineWorker=async()=>{
          while(!stopped&&!document.hidden&&index<machines.length){
            const machine=machines[index++];
            try{
              const fleet=await agentFleet(machine.id);
              const catalog=await readImportCatalog(machine.id);
              const installed=installedImportAgents(fleet);
              for(const agent of catalog.agents){
                if(stopped||document.hidden)break;
                if(!installed.has(agent.agent))continue;
                if(agent.at_ms!==null&&Date.now()-agent.at_ms<(agent.status==='cannot'?6*60*60_000:agent.status==='failed'?60_000:10*60_000))continue;
                try{
                  await refreshImportCatalog(machine.id,agent.agent);
                }catch{
                  if(!stopped){const failed=await readImportCatalog(machine.id).catch(()=>null);if(failed)window.dispatchEvent(new CustomEvent('agent-catalog:updated',{detail:failed}));}
                }
              }
            }catch{/* An unavailable machine does not block other sources. */}
          }
        };
        await Promise.all([machineWorker(),machineWorker()]);
      }catch{/* The shell owns connection/offline feedback. */}
      finally{if(!stopped)timer=setTimeout(run,3*60_000);}
    };
    timer=setTimeout(run,1800);
    return()=>{stopped=true;if(timer)clearTimeout(timer);};
  },[enabled]);
}
