import {sessionImport,type ImportCatalog} from '@/api';
import {gui} from '@/gen/catalog';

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
