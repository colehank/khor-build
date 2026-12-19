import type {ImportAgent} from '@/gen/bindings/ImportAgent';
type Fact={key:'source'|'version'|'cli'|'cli_version'|'desktop'|'history'|'authenticated'|'create'|'read'|'restore'|'release';value:string|boolean};
/** Omitted evidence stays omitted. Discovery presence and ACP operations are
 * separate facts; none of these rows grants a session takeover. */
export function importAgentFacts(agent:ImportAgent):Fact[]{
 const facts:Fact[]=[];
 if(agent.source)facts.push({key:'source',value:agent.source});
 if(agent.version)facts.push({key:'version',value:agent.version});
 for(const key of ['cli','desktop','history','authenticated'] as const)if(typeof agent[key]==='boolean')facts.push({key,value:agent[key]});
 if(agent.cli_version)facts.push({key:'cli_version',value:agent.cli_version});
 if(agent.at_ms!==null&&agent.status!=='unasked'&&agent.status!=='failed'){
  if(typeof agent.create==='boolean')facts.push({key:'create',value:agent.create});
  facts.push({key:'read',value:agent.read},{key:'restore',value:agent.load||agent.resume});
  if(typeof agent.release==='boolean')facts.push({key:'release',value:agent.release});
 }
 return facts;
}
