import type {AgentFleet,ImportCatalog,ImportRow} from '@/api';
import type {ImportAgent} from '@/gen/bindings/ImportAgent';
import {pathKey} from '@/lib/session-cwd';

export const importRowKey=(home:string,row:ImportRow)=>JSON.stringify([home,row.agent,row.native_id]);

/** Only the execution machine's positive takeover verdict grants a write.
 * Preview capability and legacy saved observations never imply admission. */
export const canPreviewImport=(row:ImportRow,agent:ImportAgent|undefined)=>row.preview??agent?.read??false;
export function importAction(row:ImportRow,agent:ImportAgent|undefined){
  if(row.existing_id&&!row.legacy_readonly)return 'open';
  if(row.takeover===true&&row.intent==='import'&&row.execution!=='live')return 'import';
  if(row.existing_id)return 'open';
  if(canPreviewImport(row,agent))return 'preview';
  return 'unavailable';
}
const time=(row:ImportRow)=>{const value=Date.parse(row.updated_at??'');return Number.isFinite(value)?value:0;};
const rowOrder=(a:ImportRow,b:ImportRow)=>Number(!!a.existing_id)-Number(!!b.existing_id)||
  time(b)-time(a)||a.agent.localeCompare(b.agent)||a.native_id.localeCompare(b.native_id);
export function importRows(rows:readonly ImportRow[],agent:string,cwd:string,query=''){
  const words=query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return rows.filter(row=>(!agent||row.agent===agent)&&(!cwd||pathKey(row.cwd)===pathKey(cwd))&&
    words.every(word=>[row.title,row.cwd].some(text=>text.toLocaleLowerCase().includes(word))))
    .sort(rowOrder);
}
export function importWorkspaces(rows:readonly ImportRow[]){
  const groups=new Map<string,{cwd:string;rows:ImportRow[]}>();
  for(const row of rows){const key=pathKey(row.cwd),group=groups.get(key)??{cwd:row.cwd,rows:[]};group.rows.push(row);groups.set(key,group);}
  for(const group of groups.values())group.rows.sort(rowOrder);
  return [...groups.values()].sort((a,b)=>Number(a.rows.every(row=>!!row.existing_id))-Number(b.rows.every(row=>!!row.existing_id))||
    Math.max(...b.rows.map(time))-Math.max(...a.rows.map(time))||a.cwd.localeCompare(b.cwd));
}

/** Exact inventory/registry IDs qualify installed defaults. Custom registered
 * launches remain visible; human-readable provider names never select routes. */
export function importAgentChoices(catalog:Pick<ImportCatalog,'agents'>,fleet:AgentFleet|null){
  if(!fleet)return catalog.agents;
  const known=new Set(fleet.agents.flatMap(agent=>[agent.id,...agent.registry?[agent.registry]:[]]));
  const installed=discoveredImportAgents(fleet);
  return catalog.agents.filter(agent=>agent.at_ms!==null||installed.has(agent.agent)||!known.has(agent.agent));
}

export function discoveredImportAgents(fleet:AgentFleet){
  return new Set(fleet.agents.filter(agent=>(agent.program&&['native-acp','registry-acp','builtin'].includes(agent.road??''))||
    (agent.config&&agent.capabilities.includes('read')))
    .flatMap(agent=>[agent.id,...agent.registry?[agent.registry]:[]]));
}
