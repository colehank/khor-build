/** ACP v1 option shapes. IDs and choices are owned by the agent. */
export type SessionConfigValue={value:string;name:string;description?:string|null};
export type SessionConfigGroup={group:string;name:string;options:SessionConfigValue[]};
export type SessionConfigOption={id:string;name:string;description?:string|null;category?:string|null;type:string;currentValue?:string|boolean;options?:(SessionConfigValue|SessionConfigGroup)[]};
export type AgentProtocol={khor?:{inputDelivery?:boolean;steering?:boolean};_meta?:Record<string,unknown>;agentInfo?:{name:string;title?:string;version?:string};capabilities?:{sessionCapabilities?:Record<string,unknown>;auth?:{logout?:unknown}};authMethods?:{id:string;name:string;type?:string;description?:string}[]};

/** Protocol suffixes describe the connection, not the agent's identity.
 * The original registration remains the launch/routing identifier. */
export function agentPresentation(agent:string){
  const plain=agent.trim().replace(/(?:[-_\s]+acp|\s*[（(]ACP(?:\s*(?:扩展|adapter|extension))?[）)])$/i,'').trim()||agent;
  const key=plain.toLowerCase();
  const name=['codex','codex-cli','codex cli'].includes(key)?'Codex':
    ['claude','claude-agent','claude agent','claude-code','claude code'].includes(key)?'Claude':
    ['dsh','deepseek-harness','deepseek harness'].includes(key)?'DeepSeek Harness':plain;
  return {name,native:agent==='codex'||agent==='claude'};
}

/** One choice per agent. An already remembered connection stays selected;
 * new choices use the built-in connection where one exists. */
export function conversationAgents(registered:readonly string[],preferred?:string):string[]{
  const names=[...new Set(['claude','codex','dsh',...registered])];
  const groups=new Map<string,string>();
  for(const name of names){
    const key=agentPresentation(name).name.toLowerCase();
    if(!groups.has(key)||name===preferred)groups.set(key,name);
  }
  return [...groups.values()];
}

/** The caller supplies detected ACP roads. Installation rules qualify their
 * defaults; explicit registrations retain every exact routing identity. */
export function conversationLaunchAgents(
  known:readonly {name:string;registered?:boolean}[],
  detectedAgents:readonly {id:string;registry?:string|null}[],
  preferred?:string,
):string[]{
  const detected=(id:string)=>detectedAgents.some(agent=>agent.id===id||agent.registry===id);
  const automatic=conversationAgents([...known.filter(agent=>detected(agent.name)).map(agent=>agent.name),...detectedAgents.map(agent=>agent.id)],preferred).filter(detected);
  return [...new Set([...automatic,...known.filter(agent=>agent.registered).map(agent=>agent.name)])];
}

export function conversationRecents(recent:readonly string[],agents:readonly string[]):string[]{
  return [...new Set(recent.map(id=>{
    if(!id.startsWith('agent:'))return id;
    const label=agentPresentation(id.slice(6)).name.toLowerCase();
    const selected=agents.includes(id.slice(6))?id.slice(6):agents.find(name=>agentPresentation(name).name.toLowerCase()===label);
    return selected?'agent:'+selected:id;
  }))];
}

export function agentSetupFailure(reason:unknown,error:unknown):string{
  switch(reason){
    case 'npm_cache_unavailable':return '此机器的 npm 缓存不可用，修复后重试';
    case 'npm_package_unavailable':return '找不到此版本的智能体扩展';
    case 'npm_download_failed':return '智能体扩展下载失败，检查此机器的网络后重试';
    case 'node_unavailable':return '此机器未找到 Node.js，安装后重试';
  }
  if(typeof error==='string'&&/incoming[_ ]transport[_ ]closed/i.test(error))return '未能连接智能体，请重试';
  return typeof error==='string'&&error?error:'无法读取智能体能力';
}

export function configOptions(value:unknown):SessionConfigOption[]{
  return Array.isArray(value)?value.filter((v):v is SessionConfigOption=>v&&typeof v==='object'&&typeof v.id==='string'&&typeof v.name==='string'&&(v.type==='boolean'?typeof v.currentValue==='boolean':v.type==='select'&&typeof v.currentValue==='string'&&Array.isArray(v.options))):[];
}

/** Display advertised labels while preserving opaque values on the wire. */
export function configValueName(option:Pick<SessionConfigOption,'currentValue'|'options'>):string{
  const values=(option.options??[]).flatMap(item=>'options'in item?item.options:[item]);
  return values.find(item=>item.value===option.currentValue)?.name??String(option.currentValue??'');
}

export type ConfigurationSource='acp'|'recorded';
/** Configuration belongs to the parent's exact content binding. Accept only
 * known provenance keys; adapter-specific values remain opaque settings. */
export function sessionConfiguration(value:unknown):{settings:unknown;sources:Partial<Record<'model'|'mode'|'thought_level',ConfigurationSource>>}|null{
  if(!value||typeof value!=='object'||Array.isArray(value))return null;
  const v=value as {settings?:unknown;sources?:unknown};
  if(!v.settings||typeof v.settings!=='object'||Array.isArray(v.settings))return null;
  const sources:Partial<Record<'model'|'mode'|'thought_level',ConfigurationSource>>={};
  if(v.sources&&typeof v.sources==='object')for(const key of ['model','mode','thought_level'] as const){
    const source=(v.sources as Record<string,unknown>)[key];if(source==='acp'||source==='recorded')sources[key]=source;
  }
  return {settings:v.settings,sources};
}
