import {sessionImport,type AgentFleet,type ImportCatalog} from '@/api';
import {gui} from '@/gen/catalog';

export type ImportSource={catalog:ImportCatalog;fleet:AgentFleet|null};
/** Every full-catalog reply uses the same timestamp guard, including failed
 * refresh reads and update events. Equal timestamps have no source revision:
 * their order cannot be established, so they retain arrival-order semantics. */
export function receiveImportCatalog(sources:Record<string,ImportSource>,home:string,catalog:ImportCatalog,fleet?:AgentFleet|null):Record<string,ImportSource>{
  const previous=sources[home];
  if(catalog.home!==home||(previous&&catalog.at_ms<previous.catalog.at_ms)||(!previous&&fleet===undefined))return sources;
  return {...sources,[home]:{catalog,fleet:fleet===undefined?previous?.fleet??null:fleet}};
}

const refreshing=new Map<string,Promise<ImportCatalog>>();
export async function readImportCatalog(home:string){
  const reply=await sessionImport(home,{kind:'read'});
  if(reply.kind!=='catalog'||reply.value.home!==home)throw new Error(gui.import_source_changed);
  return reply.value;
}
/** Discovery and an open browser share one request per exact home/launch.
 * No source response can leak into another machine's catalog. */
export function refreshImportCatalog(home:string,agent:string):Promise<ImportCatalog>{
  const key=JSON.stringify([home,agent]),held=refreshing.get(key);if(held)return held;
  const request=sessionImport(home,{kind:'refresh',agent}).then(reply=>{
    if(reply.kind!=='catalog'||reply.value.home!==home)throw new Error(gui.import_source_changed);
    window.dispatchEvent(new CustomEvent('agent-catalog:updated',{detail:reply.value}));
    return reply.value;
  }).finally(()=>{if(refreshing.get(key)===request)refreshing.delete(key);});
  refreshing.set(key,request);return request;
}
