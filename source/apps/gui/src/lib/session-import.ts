import type {AgentFleet,ImportCatalog,ImportRow} from '@/api';
import type {ImportAgent} from '@/gen/bindings/ImportAgent';

export const importRowKey=(home:string,row:ImportRow)=>JSON.stringify([home,row.agent,row.native_id]);

/** The source's explicit import offer may resume a history. Reading capability
 * alone never grants control, and a fork is always a separate explicit act. */
export function importAction(row:ImportRow,agent:ImportAgent|undefined){
  if(row.existing_id)return 'open';
  if(row.intent==='import'&&row.execution!=='live')return 'import';
  if(agent?.read)return 'observe';
  return 'unavailable';
}
const time=(row:ImportRow)=>{const value=Date.parse(row.updated_at??'');return Number.isFinite(value)?value:0;};
export function importRows(rows:readonly ImportRow[],agent:string,cwd:string,query=''){
  const words=query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return rows.filter(row=>(!agent||row.agent===agent)&&(!cwd||row.cwd===cwd)&&
    words.every(word=>[row.title,row.cwd,row.agent,row.native_id].some(text=>text.toLocaleLowerCase().includes(word))))
    .sort((a,b)=>time(b)-time(a)||a.agent.localeCompare(b.agent)||a.native_id.localeCompare(b.native_id));
}
export function importWorkspaces(rows:readonly ImportRow[]){
  const groups=new Map<string,{cwd:string;rows:ImportRow[]}>();
  for(const row of rows){const group=groups.get(row.cwd)??{cwd:row.cwd,rows:[]};group.rows.push(row);groups.set(row.cwd,group);}
  return [...groups.values()].sort((a,b)=>Math.max(...b.rows.map(time))-Math.max(...a.rows.map(time))||a.cwd.localeCompare(b.cwd));
}

/** Exact inventory/registry IDs qualify installed defaults. Custom registered
 * launches remain visible; human-readable provider names never select routes. */
export function importAgentChoices(catalog:Pick<ImportCatalog,'agents'>,fleet:AgentFleet|null){
  if(!fleet)return catalog.agents;
  const known=new Set(fleet.agents.flatMap(agent=>[agent.id,...agent.registry?[agent.registry]:[]]));
  const installed=installedImportAgents(fleet);
  return catalog.agents.filter(agent=>agent.at_ms!==null||installed.has(agent.agent)||!known.has(agent.agent));
}

export function installedImportAgents(fleet:AgentFleet){
  return new Set(fleet.agents.filter(agent=>agent.program&&['native-acp','registry-acp'].includes(agent.road??''))
    .flatMap(agent=>[agent.id,...agent.registry?[agent.registry]:[]]));
}
