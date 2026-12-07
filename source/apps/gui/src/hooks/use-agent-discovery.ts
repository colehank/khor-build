import {useEffect} from 'react';
import {agentFleet,fetchDevices,sessionImport} from '@/api';
import {agentPresentation} from '@/lib/acp-session';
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
              const reply=await sessionImport(machine.id,{kind:'read'});
              if(reply.kind!=='catalog'||reply.value.home!==machine.id)continue;
              const installed=new Set(fleet.agents.filter(agent=>agent.program&&['native-acp','registry-acp'].includes(agent.road??'')).flatMap(agent=>[agent.id,...agent.registry?[agent.registry]:[]]).map(id=>agentPresentation(id).name.toLowerCase()));
              for(const agent of reply.value.agents){
                if(stopped||document.hidden)break;
                if(!installed.has(agentPresentation(agent.agent).name.toLowerCase())||agent.at_ms!==null&&Date.now()-agent.at_ms<(agent.status==='cannot'?6*60*60_000:agent.status==='failed'?60_000:10*60_000))continue;
                try{
                  const fresh=await sessionImport(machine.id,{kind:'refresh',agent:agent.agent});
                  if(!stopped&&fresh.kind==='catalog')window.dispatchEvent(new CustomEvent('agent-catalog:updated',{detail:fresh.value}));
                }catch{
                  if(!stopped){const failed=await sessionImport(machine.id,{kind:'read'}).catch(()=>null);if(failed?.kind==='catalog')window.dispatchEvent(new CustomEvent('agent-catalog:updated',{detail:failed.value}));}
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
