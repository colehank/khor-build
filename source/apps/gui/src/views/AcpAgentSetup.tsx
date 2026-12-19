import {useEffect,useRef,useState} from 'react';
import {managePi} from '@/lib/pi-accounts';
import {agentPresentation,agentSetupFailure,type AgentProtocol} from '@/lib/acp-session';
import {AgentInteraction,type InteractionRequest} from '@/components/AgentInteraction';
import {Button} from '@/components/ui/button';
import {Textarea} from '@/components/ui/textarea';
import {gui} from '@/gen/catalog';

export type SessionEnvironment={mcpServers:unknown[];additionalDirectories:string[]};
export const EMPTY_ENVIRONMENT:SessionEnvironment={mcpServers:[],additionalDirectories:[]};
/** ACP login and session context are executed on the selected computer. */
export function AcpAgentSetup({agent,machine,environment,onEnvironment,onValid}:{agent:string;machine:string;environment:SessionEnvironment;onEnvironment:(value:SessionEnvironment)=>void;onValid:(valid:boolean)=>void}){
  const presentation=agentPresentation(agent);
  const [facts,setFacts]=useState<AgentProtocol|null>(null),[busy,setBusy]=useState(false),[error,setError]=useState(''),[job,setJob]=useState<{id:string;ask:number;request:InteractionRequest}|null>(null),[mcp,setMcp]=useState('[]');
  const active=useRef<AbortController|null>(null),probe=useRef<(method?:string)=>Promise<void>>(async()=>{});
  useEffect(()=>{setFacts(null);setError('');setJob(null);setBusy(false);const timer=setTimeout(()=>void probe.current(),180);return()=>{clearTimeout(timer);active.current?.abort();};},[agent,machine]);
  const run=async(methodId?:string)=>{
    active.current?.abort();const abort=new AbortController();active.current=abort;setBusy(true);setError('');let id:string|undefined;let done=false;
    try{
      const start=await managePi(machine,{operation:methodId?'acp_authenticate':'acp_initialize',agent,...(methodId?{methodId}:{})});id=start.job;if(!id)throw new Error(start.error??'无法启动智能体设置');
      const cancel=()=>{void managePi(machine,{operation:'acp_cancel',job:id}).catch(()=>{});};abort.signal.addEventListener('abort',cancel,{once:true});
      if(abort.signal.aborted){cancel();return;}
      try{for(;;){
        abort.signal.throwIfAborted();
        const state=await managePi(machine,{operation:'acp_poll',job:id}) as unknown as {status:string;error?:string;reason?:string;ask?:number;request?:InteractionRequest;result?:AgentProtocol};
        if(abort.signal.aborted)return;
        if(state.status==='done'){done=true;setFacts(state.result??null);setJob(null);break;}
        if(state.status==='failed'||state.status==='cancelled'){done=true;throw new Error(agentSetupFailure(state.reason,state.error));}
        setJob(state.status==='waiting'&&state.ask!==undefined&&state.request?{id,ask:state.ask,request:state.request}:null);
        if(state.error)setError(state.error);
        await new Promise<void>(resolve=>setTimeout(resolve,250));
      }}finally{abort.signal.removeEventListener('abort',cancel);if(!done)cancel();}
    }catch(e){if(!abort.signal.aborted)setError(e instanceof Error?e.message:String(e));}finally{if(!abort.signal.aborted)setBusy(false);}
  };
  probe.current=run;
  return <div data-acp-setup className="text-callout" aria-busy={busy||undefined}>
    {job&&<AgentInteraction key={`${job.id}:${job.ask}`} request={job.request} onAnswer={response=>managePi(machine,{operation:'acp_reply',job:job.id,ask:job.ask,response})}/>}
    {error&&<div role="alert" className="flex items-center gap-in text-destructive"><span className="min-w-0 flex-1">{error}</span><Button size="sm" disabled={busy} onClick={()=>void run()}>{gui.region_retry}</Button></div>}
    <details data-new-session-advanced><summary className="min-h-touch py-in">{gui.advanced}</summary><div className="flex flex-col gap-row py-row">
      {presentation.name==='DeepSeek Harness'&&<p data-dsh-credentials className="text-muted-foreground">请先在所选电脑的 DeepSeek Harness 中配置模型凭据。此会话使用该电脑的凭据与工具。</p>}
      {facts&&<div className="flex flex-col gap-in"><p data-acp-setup-ready role="status">已连接 {agentPresentation(facts.agentInfo?.title??facts.agentInfo?.name??presentation.name).name}</p>
        {facts.authMethods?.map(method=>(!method.type||method.type==='agent')?<Button key={method.id} disabled={busy} onClick={()=>void run(method.id)}>{method.name}</Button>:<p key={method.id} className="text-muted-foreground">{method.name} · {method.description??'请在执行机器完成此登录方式'}</p>)}
        {!facts.authMethods?.length&&<p className="text-muted-foreground">{presentation.native?`登录由此机器上的 ${presentation.name} 管理`:'智能体未提供登录入口'}</p>}
      </div>}
      {busy&&<Button onClick={()=>{active.current?.abort();setBusy(false);setJob(null);}}>{gui.delete_keep}</Button>}
      {presentation.name!=='DeepSeek Harness'&&<label className="flex flex-col gap-in"><span>附加工作目录（每行一个，位于执行机器）</span><Textarea value={environment.additionalDirectories.join('\n')} onChange={event=>onEnvironment({...environment,additionalDirectories:event.target.value.split('\n').filter(Boolean)})}/></label>}
      <label className="flex flex-col gap-in"><span>此会话的 MCP servers</span><Textarea aria-label="MCP servers" className="font-mono" value={mcp} onChange={event=>{setMcp(event.target.value);try{const values=JSON.parse(event.target.value);if(!Array.isArray(values))throw new Error('MCP servers 应为数组');onEnvironment({...environment,mcpServers:values});onValid(true);setError('');}catch(error){onValid(false);setError(String(error));}}}/></label>
    </div></details>
  </div>;
}
