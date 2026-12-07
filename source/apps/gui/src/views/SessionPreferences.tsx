import {KhorAgentSettings} from '@/views/KhorAgent';
import {gui} from '@/gen/catalog';
import {useSessionSettingsSeat} from '@/components/SessionFrame';
/** Shared model, permissions, context and attachment controls for GUI sessions. */
import {useEffect,useLayoutEffect,useRef,useState,isValidElement,type ReactNode,type ComponentProps} from 'react';
import {createPortal} from 'react-dom';
import {BarSeat,useComposeNavigation,useInBar} from '@/components/SessionBar';
import {ActionMenu,type ActionMenuEntry,type ActionMenuItem} from '@/components/ui/action-menu';
import {IconBack,IconChevronDown} from '@/components/icons';
import {Button} from '@/components/ui/button';
import {Dialog,DialogContent,DialogTitle,DialogBody,DialogFooter} from '@/components/ui/dialog';
import {PlusSeat,SendSeat,StopSeat,ModeSeat,PermissionLabel,type AddOption,type Who} from '@/views/Composer';
import {piJob} from '@/lib/pi-accounts';
import type {AgentProtocol,SessionConfigOption,ConfigurationSource} from '@/lib/acp-session';
import {khorAgent,type KhorAgentView} from '@/api';
import type {CommandRecord} from '@/gen/bindings/CommandRecord';
import '@/styles/session-preferences.css';

export const unifiedSession=true;
const shortModel=(model:string|null)=>{
  if(!model)return '模型设置';
  return model.replace(/^claude-sonnet-(\d+)-(\d+).*$/,'Sonnet $1.$2').replace(/^claude-opus-(\d+)-(\d+).*$/,'Opus $1.$2').replace(/^grok-(\d+)\.(\d+)$/,'Grok $1.$2').replace(/^gpt-/,'GPT-');
};
export function HeaderSeat({children}:{children:ReactNode}){
  const inBar=useInBar(),scope=useSessionSettingsSeat(),[wide,setWide]=useState<Element|null>(null);
  useLayoutEffect(()=>{
    if(inBar||scope!==undefined)return;
    const find=()=>setWide(document.querySelector('[data-lab-session-settings-slot]'));
    find();const observer=new MutationObserver(find);observer.observe(document.body,{childList:true,subtree:true});
    return()=>observer.disconnect();
  },[inBar,scope]);
  const target=scope===undefined?wide:scope;
  return inBar?<BarSeat at="trail">{children}</BarSeat>:target?createPortal(children,target):null;
}
type ValueOption = Extract<AddOption, {kind:'values'}>;
const effortLabels: Record<string,string> = {off:'关闭',minimal:'最低',low:'低',medium:'中',high:'高',xhigh:'极高',max:'最高',ultra:'超高',standard:'标准',deep:'深入',default:'默认',auto:'自动'};

function preferenceValues(model:string|null,options:AddOption[]){
  const selects=options.filter((option):option is ValueOption=>option.kind==='values');
  const models=selects.find(o=>o.category==='model')??selects.find(o=>!o.category&&o.id==='model');
  const thought=selects.find(o=>o.category==='thought_level')??selects.find(o=>!o.category&&['thought_level','reasoning_effort'].includes(o.id));
  const effort=thought&&(effortLabels[thought.current]??thought.values.find(v=>v.value===thought.current)?.name??thought.current);
  return {selects,models,thought,effort,summary:shortModel(models?.values.find(v=>v.value===models.current)?.name??model??models?.current??null)};
}

/** Read permission controls as facts; observation never inherits write handlers. */
export function AcpReadonlyPermission({mode,source}:{mode:ReactNode;source?:ConfigurationSource}){
  const reported=isValidElement(mode)?mode.props as ComponentProps<typeof ModeSeat>:null;
  return <span data-session-readonly-permission data-known={!!reported} className="composer-inline-trigger min-w-0 px-in text-muted-foreground"
    title={reported?[reported.currentNote,source==='recorded'?'来自会话记录':source==='acp'?'ACP 上报':undefined].filter(Boolean).join(' · '):'当前连接未提供权限信息'}>
    {reported?<PermissionLabel mode={reported.current} compact>{reported.word}</PermissionLabel>:'权限未知'}
    {reported&&source==='recorded'&&<small data-configuration-source="recorded" className="ml-xxs text-caption">记录</small>}
  </span>;
}

export function AcpReadonlyModel({model,options,source,effortSource}:{model:string|null;options:AddOption[];source?:ConfigurationSource;effortSource?:ConfigurationSource}){
  const {models,summary,effort}=preferenceValues(model,options),known=!!(models?.current||model);
  return <span data-session-readonly-model data-known={known} className="composer-inline-trigger min-w-0 px-in text-muted-foreground"
    title={known?models?.current??model??undefined:'当前连接未提供模型信息'}>
    <span className="lab-model-summary"><span>{known?summary:'模型未知'}{known&&source==='recorded'&&<small data-configuration-source="recorded" className="ml-xxs text-caption">记录</small>}</span>{effort&&<span data-lab-effort>{effort}{effortSource==='recorded'&&<small data-configuration-source="recorded" className="ml-xxs text-caption">记录</small>}</span>}</span>
  </span>;
}

function optionRows({option,disabled,agent,effort=false}:{option:ValueOption;disabled:boolean;agent?:string;effort?:boolean}):ActionMenuEntry[]{
  return option.values.flatMap((value,index):ActionMenuEntry[]=>{
    const label=effort?effortLabels[value.value]??value.name:value.name,note=value.note||agent;
    return [
      ...(value.heading&&value.heading!==option.values[index-1]?.heading?[{label:value.heading,heading:true}]:[]),
      {label:option.category==='mode'?<PermissionLabel mode={value.value} note={note}>{label}</PermissionLabel>:<><span>{label}</span>{note&&<small>{note}</small>}</>,
        disabled,checked:value.value===option.current,role:'menuitemradio',description:value.note??undefined,className:note?'composer-lab-choice':undefined,
        mark:{'data-option-value':value.value,'data-session-choice':option.id},onSelect:()=>{if(!disabled&&value.value!==option.current)option.onPick(value.value);}},
    ];
  });
}

function Preferences({model,agent,mode,options,disabled=false,children,danger,open,onOpen,composer=false}:{model:string|null;agent:string;mode?:ReactNode;options:AddOption[];disabled?:boolean;children:ActionMenuEntry[];danger?:ActionMenuItem;open:boolean;onOpen:(open:boolean)=>void;composer?:boolean}){
  const conversation=useComposeNavigation(),inBar=useInBar();
  const docked=composer || conversation,modelBar=inBar && !docked;
  const {selects,models,thought,effort,summary}=preferenceValues(model,options);
  const otherOptions=options.filter(o=>o!==models && o!==thought);
  const [page,setPage]=useState<string|null>(null),panel=useRef<HTMLDivElement>(null);
  const restore=useRef<string|null>(null);
  const choice=page?.startsWith('option:') ? selects.find(o=>o.id===page.slice(7)) : undefined;
  const back=()=>{
    if(page==='settings'){restore.current='[data-session-more-settings]';setPage(null);}
    else if(choice && choice===thought){restore.current='[data-session-effort]';setPage(null);}
    else {restore.current=choice?`[data-lab-option="${CSS.escape(choice.id)}"]`:'[data-session-model-details]';setPage('settings');}
  };
  useLayoutEffect(()=>{
    if(!open || (!page && !restore.current))return;
    const frame=requestAnimationFrame(()=>{
      const menu=panel.current;
      const target=restore.current?menu?.querySelector<HTMLElement>(restore.current):
        menu?.querySelector<HTMLElement>('[role="menuitemradio"][data-state="checked"]:not([data-disabled])')??menu?.querySelector<HTMLElement>('[data-session-menu-back]');
      target?.focus();restore.current=null;
    });
    return()=>cancelAnimationFrame(frame);
  },[page,open]);
  const entries:ActionMenuEntry[]=[
    ...(page?[{label:'返回',icon:<IconBack/>,back:true,mark:{'data-session-menu-back':true},keepOpen:true,onSelect:back},'separator' as const]:[]),
    ...(page===null?[
      ...(models?.values.length?optionRows({option:models,disabled,agent}):model?[{label:summary,heading:true}]:[]),
      ...((models?.values.length||model)?['separator' as const]:[]),
      {label:<span className="flex-1">会话设置</span>,mark:{'data-session-more-settings':true},disclosure:true,keepOpen:true,onSelect:()=>setPage('settings')},
      ...(thought?[{label:<><span className="flex-1">推理强度</span><span className="composer-lab-menu-value">{effort}</span></>,mark:{'data-session-effort':true,'data-lab-option':thought.id},disabled,disclosure:true,keepOpen:true,onSelect:()=>setPage(`option:${thought.id}`)}]:[]),
    ]:page==='settings'?[
      {label:`${agent} · 会话设置`,heading:true},
      ...otherOptions.map((option):ActionMenuEntry=>option.kind==='switch'
        ?{label:option.name,disabled,checked:option.on,role:'menuitemcheckbox',mark:{'data-lab-option':option.id},keepOpen:true,onSelect:option.onToggle}
        :{label:<><span className="min-w-0 flex-1">{option.name}</span><span className="composer-lab-menu-value">{option.values.find(v=>v.value===option.current)?.name??option.current}</span></>,disabled,mark:{'data-lab-option':option.id},disclosure:true,keepOpen:true,onSelect:()=>setPage(`option:${option.id}`)}),
      ...children,'separator' as const,
      {label:'模型详情',mark:{'data-session-model-details':true},disclosure:true,keepOpen:true,onSelect:()=>setPage('model-details')},
      ...(danger?['separator' as const,danger]:[]),
    ]:choice?[
      {label:choice===thought?'推理强度':choice.name,heading:true},
      ...(choice.note?[{label:choice.note,note:true,className:'composer-lab-menu-note'}]:[]),
      ...optionRows({option:choice,disabled,effort:choice===thought}),
    ]:page==='model-details'?[
      {label:`模型详情 · ${agent}`,heading:true},
      {label:<code data-lab-model-id className="composer-lab-model-id">{models?.current??model??'宿主未报告模型'}</code>,note:true},
    ]:[{label:'此设置已由智能体移除',note:true}]),
  ];
  const menu=<ActionMenu label={`选择模型：${summary}${effort?' · '+effort:''}`} open={open}
    onOpenChange={value=>{if(value){restore.current=null;setPage(null);}onOpen(value);}}
    trigger={<Button variant="ghost" data-lab-session-settings data-lab-dock-settings={docked||undefined} data-lab-model-trigger={modelBar||undefined}
      aria-label={`选择模型：${summary}${effort?' · '+effort:''}`} className={`composer-lab-trigger${docked?' composer-inline-trigger':''}`} icon={!docked?<IconChevronDown/>:undefined}>
      <span className="lab-model-summary"><span>{summary}</span>{effort&&<span data-lab-effort className="text-muted-foreground">{effort}</span>}{!effort&&!modelBar&&!docked&&mode&&<span data-lab-execution-badge>{mode}</span>}</span>
    </Button>}
    contentRef={panel} side={docked?'top':'bottom'} align="end" items={entries}
    contentProps={{'data-lab-preferences':true,className:'min-w-nav-menu composer-lab-menu',onKeyDown:event=>{if(event.key==='ArrowLeft'&&page){event.preventDefault();back();}}}}/>;
  return docked?menu:<HeaderSeat>{menu}</HeaderSeat>;
}
function fact(name:string,value:ReactNode):ActionMenuItem{
  return {label:<><span>{name}</span><span>{value}</span></>,note:true,className:name==='执行权限'?'composer-lab-fact text-body':'composer-lab-fact'};
}

export function AcpHeader({who,mode,options,protocol,onControl,disabled=false,pending=false,composer=false}:{who:Who;mode:ReactNode;options:AddOption[];protocol?:AgentProtocol|null;onControl?:(operation:string,payload?:Record<string,unknown>)=>unknown;disabled?:boolean;pending?:boolean;composer?:boolean}){
  const [open,setOpen]=useState(false),[deleting,setDeleting]=useState(false);
  const m=isValidElement(mode)?mode.props as ComponentProps<typeof ModeSeat>:null;
  const automatic=m&&['workspace','workspace-write','agent','auto','acceptEdits','bypassPermissions','full-access','agent-full-access'].includes(m.current);
  let permissionId='execution-permission';while(options.some(o=>o.id===permissionId))permissionId+='-';
  const permissions:AddOption[]=!composer && m?.choices?.some(v=>!v.fixed)&&m.onPick?[{kind:'values',id:permissionId,category:'mode',name:'执行权限',note:null,current:m.current,values:m.choices.filter(v=>!v.fixed).map(v=>({value:v.id,name:v.name,note:v.note??null,heading:null})),onPick:value=>m.onPick?.(value)}]:[];
  return <><Preferences model={who.model} agent={who.name??'智能体'} mode={automatic?<PermissionLabel mode={m.current} compact>{m.word}</PermissionLabel>:undefined} options={[...options,...permissions]} disabled={disabled} open={open} onOpen={setOpen} composer={composer}
    danger={protocol?.capabilities?.sessionCapabilities?.delete!=null?{label:'删除会话记录',destructive:true,disabled,onSelect:()=>{setOpen(false);setDeleting(true);}}:undefined}>
    {[
      ...(disabled&&options.length>0?[{label:pending?'正在应用设置':'本轮结束后可修改模型设置',note:true,className:'composer-lab-menu-note'}]:[]),
      ...(!composer&&m&&!permissions.length?[fact('执行权限',<PermissionLabel mode={m.current} compact>{m.word}</PermissionLabel>)]:[]),
      ...(who.usage?[fact('上下文',`${Math.round(who.usage.used/who.usage.size*100)}%`)]:[]),
      ...(protocol?.authMethods?.filter(method=>!method.type||method.type==='agent').map(method=>({label:method.name,disabled,onSelect:()=>onControl?.('authenticate',{methodId:method.id})}))??[]),
      ...(protocol?.capabilities?.auth?.logout!=null?[{label:'退出登录',disabled,onSelect:()=>onControl?.('logout')}]:[]),
      ...(protocol?.capabilities?.sessionCapabilities?.close!=null?[{label:'结束会话',disabled,onSelect:()=>onControl?.('close')}]:[]),
      ...(!options.length&&!m?[{label:'此会话由宿主管理模型与执行权限',note:true,className:'composer-lab-menu-note'}]:[]),
    ]}
  </Preferences><Dialog open={deleting} onOpenChange={setDeleting}><DialogContent purpose="confirmation"><DialogTitle>删除会话记录？</DialogTitle><DialogBody>由智能体删除这段会话的记录。删除后无法从这里恢复。</DialogBody><DialogFooter><Button onClick={()=>setDeleting(false)}>取消</Button><Button variant="destructive" onClick={()=>{setDeleting(false);onControl?.('delete');}}>删除记录</Button></DialogFooter></DialogContent></Dialog></>;
}
export function KhorHeader({view,onChanged,disabled,updates=[],session="wide/all"}:{session?:string;view:KhorAgentView|null;onChanged:(view:KhorAgentView)=>void;disabled:boolean;updates?:readonly string[]}){
  const [configure,setConfigure]=useState(0);
  const [open,setOpen]=useState(false),[saving,setSaving]=useState(false),[error,setError]=useState(''),[options,setOptions]=useState<SessionConfigOption[]>([]);
  const request=useRef<AbortController|null>(null);
  const account=view?.accounts.find(a=>a.id===view.config?.account),model=view?.config?.model??'';
  useEffect(()=>{if(!account||saving)return;const abort=new AbortController();setError('');
    void piJob(account.home,{operation:'session_settings',account:account.id,session},abort.signal).then(result=>{if(!abort.signal.aborted)setOptions(result.result?.configOptions??[]);},e=>{if(!abort.signal.aborted)setError(String(e));});
    return()=>abort.abort();
  },[open,account?.id,account?.home,model,saving]);
  useEffect(()=>()=>request.current?.abort(),[]);
  const pick=async(configId:string,value:string|boolean)=>{
    if(!account||saving)return;request.current?.abort();const abort=new AbortController();request.current=abort;setSaving(true);setError('');
    try{const result=await piJob(account.home,{operation:'session_set_option',account:account.id,configId,value,session},abort.signal);
      if(!abort.signal.aborted){setOptions(result.result?.configOptions??[]);onChanged(await khorAgent('read',account.home,{session}));}
    }catch(e){if(!abort.signal.aborted)setError(String(e));}finally{if(!abort.signal.aborted)setSaving(false);}
  };
  const ui=options.flatMap((o):AddOption[]=>o.type==='boolean'?[{kind:'switch',id:o.id,name:o.name,note:o.description??null,on:o.currentValue===true,onToggle:()=>void pick(o.id,o.currentValue!==true)}]:o.type==='select'?[{kind:'values',id:o.id,name:o.name,note:o.description??null,current:String(o.currentValue??''),values:(o.options??[]).flatMap(v=>'group' in v?v.options.map(x=>({...x,heading:v.name,note:x.description??null})):[{...v,heading:"",note:v.description??null}]),onPick:v=>void pick(o.id,v)}]:[]).map(o=>({...o,category:options.find(source=>source.id===o.id)?.category}));
  const usage=updates.reduce<{used:number;size:number}|null>((last,encoded)=>{try{const u=JSON.parse(encoded);if(u.sessionUpdate==='compaction_update')return null;return u.sessionUpdate==='usage_update'&&Number.isFinite(u.used)&&u.size>0?u:last;}catch{return last;}},null);
  return <><Preferences composer model={model} agent="khor" options={ui} disabled={saving} open={open} onOpen={setOpen}>
    {[
      ...(!options.length&&account&&!error?[{label:'读取会话设置…',note:true}]:[]),'separator',
      ...(usage?[fact('上下文',`${Math.round(usage.used/usage.size*100)}% · ${usage.used.toLocaleString()} / ${usage.size.toLocaleString()}`)]:[]),
      {label:gui.agent_model_session,disabled:!view,onSelect:()=>{setOpen(false);setConfigure(n=>n+1);}},
      fact('账户',account?.name??'未配置'),fact('运行于',account?.home_name??'—'),
      ...(disabled?[{label:'设置从下一轮生效',note:true,className:'composer-lab-menu-note'}]:[]),
      ...(error?[{label:error,note:true,className:'composer-lab-menu-note text-state-failed'}]:[]),
    ]}
  </Preferences><KhorAgentSettings session={session} view={view} onChanged={onChanged} disabled={disabled} openRequest={configure} hideTrigger/></>;
}
/** The composer plus has one job: enter the shared attachment draft. */
export function SessionAdd({onAttach,onClose,open=false,controls}:{onAttach?:()=>void;onClose?:()=>void;open?:boolean;controls?:string}){
  return onAttach||open?<PlusSeat data-lab-add expanded={open} aria-expanded={open} aria-controls={controls} aria-label={open?'关闭附件':'添加附件'}
    onMouseDown={event=>event.preventDefault()} onClick={()=>open?onClose?.():onAttach?.()}/>:null;
}
export function KhorSend({record,onStopped,ready,sending,onSend,blocked=false,session="wide/all"}:{session?:string;record:CommandRecord|null;onStopped:()=>void;ready:boolean;sending:boolean;onSend:()=>void;blocked?:boolean}){
  if(record)return <StopSeat tip={false} onStop={()=>{void khorAgent('stop',record.owner,{run:record.id,session}).then(onStopped);}}/>;
  return ready?<SendSeat onSend={onSend} disabled={sending||blocked} busy={sending} keepFocus/>:null;
}
