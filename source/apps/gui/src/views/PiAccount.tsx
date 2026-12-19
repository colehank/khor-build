import { useEffect, useRef, useState } from "react";
import { fetchDevices, importSubscription, khorAgent, openLink, renameAccount, said, type KhorAgentView } from "@/api";
import type { DeviceRow } from "@/gen/bindings/DeviceRow";
import type { KhorAgentAccount } from "@/gen/bindings/KhorAgentAccount";
import { gui,msg } from "@/gen/catalog";
import { ChoiceField } from "@/components/ui/choice-field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { Button } from "@/components/ui/button";
import { PopupButton } from "@/components/ui/popup-button";
import { Dialog, TaskOverlay, TaskActions, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { MachineAvatar } from "@/components/Avatar";
import { managePi, piJob, type PiJob, type PiModel, type PiProvider } from "@/lib/pi-accounts";
import {Checkbox} from "@/components/ui/checkbox";
import {AccountUsageSetup} from './AccountUsageSetup';
import {SubscriptionImport} from './SubscriptionImport';
import type {DiscoveredSubscription} from '@/hooks/use-subscription-discovery';
import {canReuseModelKey,queryKeySupported,queryNeedsAdmin,subscriptionProvider} from '@/lib/account-capabilities';

import type {AccountDraft} from '@/lib/account-draft';

const modelCache = new Map<string, PiModel[]>();
export function PiModelField({ account, value, onChange, enabled = true, disabled = false, label = gui.agent_model_session }: { account: KhorAgentAccount | undefined; value: string; onChange: (value: string) => void; enabled?: boolean; disabled?: boolean; label?: string }) {
  const [models, setModels] = useState<PiModel[]>([]), [error, setError] = useState<string | null>(null), [busy, setBusy] = useState(false), [revision, setRevision] = useState(0);
  useEffect(() => {
    if (!enabled || !account) return;
    const controller = new AbortController();
    setModels(modelCache.get(account.id) ?? []); setBusy(true); setError(null);
    void piJob(account.home, { operation: "models", account: account.id }, controller.signal).then((state) => {
      if (controller.signal.aborted) return;
      const models = state.result?.models ?? []; if (models.length || !state.result?.trouble) { modelCache.set(account.id, models); setModels(models); } setError(state.result?.trouble ?? null);
    }, (error) => { if (!controller.signal.aborted) setError(said(error)); }).finally(() => { if (!controller.signal.aborted) setBusy(false); });
    return () => controller.abort();
  }, [account?.id, account?.home, enabled, revision]);
  return <div className="space-y-in" data-pi-model-field>
    <div data-khor-agent-model><ChoiceField label={label} value={value} selected={value} onInput={onChange} onPick={onChange} placeholder={gui.agent_model_search}
      options={models.map((m) => ({ id: m.id, label: m.name, terms: m.id, aside: [m.reasoning ? gui.agent_reasoning_capability : "", m.image ? gui.agent_image_capability : ""].filter(Boolean).join(" · ") }))} disabled={disabled || !account} /></div>
    <div className="flex items-baseline gap-in text-caption text-secondary-foreground"><span className="min-w-0 flex-1">{busy ? gui.agent_model_loading : error ?? gui.agent_model_manual}</span><Button size="sm" variant="ghost" onClick={() => setRevision((n) => n + 1)} disabled={disabled || busy || !account}>{gui.agent_model_refresh}</Button></div>
  </div>;
}

export function PiAccountForm({ account, subscription:initialSubscription, home: initialHome = "", onDone, onCancel, allowUsage=false, hideHome=false, onConnected, onSourceLockChange, draft, onStage, submission=false, externalBusy=false, onFailure }: { account?: KhorAgentAccount; subscription?:DiscoveredSubscription; home?: string; onDone: (view: KhorAgentView, id: string) => void; onCancel: () => void; allowUsage?:boolean;hideHome?:boolean;onConnected?:(account:KhorAgentAccount)=>void;onSourceLockChange?:(locked:boolean)=>void;draft?:AccountDraft;onStage?:(draft:AccountDraft)=>void;submission?:boolean;externalBusy?:boolean;onFailure?:(error:string|null)=>void }) {
  const [providers,setProviders]=useState<PiProvider[]>([]),[machines,setMachines]=useState<DeviceRow[]>([]);
  const [home,setHome]=useState(draft?.home??account?.home??initialSubscription?.device.id??initialHome),[providerId,setProviderId]=useState(draft?.provider??account?.provider??"");
  const [name,setName]=useState(draft?.name??account?.name??(initialSubscription?msg.sub_auto_name(initialSubscription.vendor):""));
  const [base,setBase]=useState(draft?.baseUrl??account?.base_url??""),[custom,setCustom]=useState(!!(draft?.baseUrl??account?.base_url)),[method,setMethod]=useState(draft?.authType??account?.auth_type??"api_key");
  const [wantModel,setWantModel]=useState(draft?.wantModel??!initialSubscription),[wantUsage,setWantUsage]=useState(draft?.wantUsage??!!initialSubscription),[reuseKey,setReuseKey]=useState(draft?.reuseKey??true);
  const [usageSource,setUsageSource]=useState<'key'|'existing'>(draft?.usageSource??(initialSubscription?'existing':'key'));
  const [subscription,setSubscription]=useState<DiscoveredSubscription|null>(draft?.subscription??initialSubscription??null);
  const [queryKey,setQueryKey]=useState(draft?.queryKey??''),[usageBusy,setUsageBusy]=useState(false);
  const [ready,setReady]=useState<KhorAgentAccount|undefined>(submission?undefined:allowUsage||account?.configured?account:undefined),[model,setModel]=useState(account?.default_model??'');
  const [state,setState]=useState<PiJob|null>(null),[job,setJob]=useState(''),[answer,setAnswer]=useState('');
  const [error,setError]=useState<string|null>(null),[busy,setBusy]=useState(false),[responding,setResponding]=useState(false);
  const operation=useRef<AbortController|null>(null),target=useRef(account),credentialReady=useRef(!!account?.configured),submitting=useRef(false),alive=useRef(true);
  useEffect(()=>{if(!target.current&&!draft&&initialHome)setHome(initialHome);},[initialHome,draft]);
  useEffect(()=>{
    let live=true;alive.current=true;
    void Promise.all([khorAgent('catalog'),fetchDevices()]).then(([catalog,devices])=>{
      if(!live)return;const choices=(catalog.data as PiProvider[]).filter(provider=>provider.chat&&provider.methods.length);setProviders(choices);
      if(initialSubscription)setProviderId(choices.find(provider=>subscriptionProvider(provider.id)===initialSubscription.provider)?.id??'');
      const computers=devices.filter(device=>device.hosts&&device.sponsor===null);setMachines(computers);setHome(old=>old||computers.find(device=>device.me)?.id||computers[0]?.id||'');
    },reason=>{if(live)setError(said(reason));});
    return()=>{live=false;alive.current=false;operation.current?.abort();};
  },[]);
  useEffect(()=>setAnswer(''),[state?.ask]);
  const provider=providers.find(provider=>provider.id===providerId),machine=machines.find(device=>device.id===home);
  const providerName=provider?.id==='newapi'?gui.accounts_provider_newapi:provider?.name??'';
  const methods=provider?.methods??[],nativeProvider=subscriptionProvider(providerId);
  const supportsQuery=queryKeySupported(providerId),supportsUsage=supportsQuery||!!nativeProvider;
  const native=allowUsage&&wantUsage&&usageSource==='existing';
  const reuse=allowUsage&&wantUsage&&!native&&wantModel&&method==='api_key'&&canReuseModelKey(providerId)&&reuseKey;
  const clearSubscription=()=>{if(subscription){setSubscription(null);if(!target.current)onSourceLockChange?.(false);}};
  useEffect(()=>{if(provider&&!methods.some(item=>item.id===method))setMethod(provider.methods[0]?.id??'api_key');},[provider,method]);
  const selectProvider=(id:string)=>{
    if(id===providerId)return;if(subscription&&name===msg.sub_auto_name(subscription.vendor))setName('');clearSubscription();
    setProviderId(id);setMethod(providers.find(provider=>provider.id===id)?.methods[0]?.id??'api_key');setBase('');setCustom(id==='newapi');
    setWantModel(true);setWantUsage(allowUsage&&canReuseModelKey(id));setUsageSource(queryKeySupported(id)?'key':'existing');setReuseKey(true);setQueryKey('');setError(null);
  };
  // A second capability may fail after login has committed. Retain that ID
  // and credential state so retry resumes rather than creating a new account.
  const remember=(found:KhorAgentAccount)=>{target.current=found;credentialReady.current=found.configured;onConnected?.(found);};
  const connected=(found:KhorAgentAccount)=>{remember(found);setReady(found);setModel(found.default_model);setName(found.name);setProviderId(found.provider);setHome(found.home);};
  const selectSubscription=(row:DiscoveredSubscription)=>{setSubscription(row);if(!name.trim())setName(msg.sub_auto_name(row.vendor));onSourceLockChange?.(true);};
  const connect=async()=>{
    if(submitting.current||externalBusy)return;
    if(!home||!provider){setError(gui.agent_provider_missing);return;}
    if(!wantModel&&!wantUsage){setError(gui.account_choose_capability);return;}
    if(providerId==='newapi'&&!base.trim()){setError(msg.account_needs_address);return;}
    if(native&&!subscription)return;
    if(wantUsage&&!native&&!reuse&&!queryKey.trim()){setError(gui.need_key);return;}
    if(onStage){
      onStage({id:draft?.id??crypto.randomUUID(),home,provider:providerId,providerName,name:name.trim()||providerName,baseUrl:custom?base.trim():'',authType:method,
        wantModel,wantUsage,reuseKey:reuse,usageSource,queryKey:reuse?'':queryKey.trim(),subscription});
      return;
    }
    const controller=new AbortController();operation.current=controller;submitting.current=true;setBusy(true);setState(null);setError(null);onFailure?.(null);
    try{
      let found=target.current;
      if(native&&subscription){
        const id=await importSubscription(subscription.device.id,subscription.provider);controller.signal.throwIfAborted();
        const view=await khorAgent('read');controller.signal.throwIfAborted();
        found=view.accounts.find(account=>account.id===id);if(!found)throw new Error(gui.agent_auth_failed);remember(found);
      }
      if(wantModel&&(!found?.configured||!credentialReady.current)){
        const result=await piJob(home,{operation:'login',account:found?.id,provider:providerId,name:name.trim()||providerName,baseUrl:custom?base.trim():'',authType:method},controller.signal,(next,id)=>{setState(next);setJob(id);});
        controller.signal.throwIfAborted();
        // A confirmed login receipt survives a later board read or capability
        // failure, so retry keeps this account instead of starting another login.
        if(result.accountInfo)found=result.accountInfo;
        else{const view=await khorAgent('read');controller.signal.throwIfAborted();found=view.accounts.find(account=>account.id===result.account);}
        if(!found)throw new Error(gui.agent_auth_failed);remember(found);setState(null);
      }
      controller.signal.throwIfAborted();
      if(wantUsage&&!native){
        const result=await managePi(home,{operation:'usage_configure',...(found?{account:found.id}:{provider:providerId}),name:name.trim()||found?.name||providerName,
          base_url:base.trim()||null,...(reuse?{reuse:true}:{key:queryKey.trim()})});
        controller.signal.throwIfAborted();
        if(!result.accountInfo)throw new Error(gui.agent_auth_failed);found=result.accountInfo;remember(found);setQueryKey('');
      }
      if(!found)throw new Error(gui.agent_auth_failed);
      if(native&&name.trim()&&name.trim()!==found.name){await renameAccount(found.id,name.trim());controller.signal.throwIfAborted();found={...found,name:name.trim()};}
      if(!alive.current)return;
      if(submission||native&&!wantModel){const view=await khorAgent('read');controller.signal.throwIfAborted();if(alive.current)onDone({...view,accounts:[...view.accounts.filter(account=>account.id!==found.id),found]},found.id);}
      else connected(found);
    }catch(reason){if(alive.current&&!controller.signal.aborted){setError(said(reason));onFailure?.(said(reason));setState(null);}}
    finally{submitting.current=false;if(alive.current){setBusy(false);setState(null);}}
  };
  const started=useRef(false);
  useEffect(()=>{
    if(submission&&provider&&!started.current){started.current=true;void connect();}
  },[submission,provider]);
  const reply=async()=>{
    if(!job||!state?.prompt||responding||(state.prompt.type!=='text'&&!answer.trim()))return;
    setResponding(true);setError(null);
    try{await managePi(home,{operation:'reply',job,ask:state.ask,value:answer});setState(old=>old?{...old,status:'running',prompt:undefined}:old);setAnswer('');}
    catch(reason){setError(said(reason));}finally{setResponding(false);}
  };
  const finish=async()=>{
    if(!ready||(!allowUsage&&!model.trim())||busy||usageBusy||submitting.current)return;
    const controller=new AbortController();operation.current=controller;submitting.current=true;setBusy(true);setState(null);setError(null);
    try{
      let saved=ready;
      if(ready.configured&&model.trim()){const result=await managePi(ready.home,{operation:'default',account:ready.id,model:model.trim()});controller.signal.throwIfAborted();saved=result.accountInfo??{...ready,default_model:model.trim()};remember(saved);setReady(saved);}
      controller.signal.throwIfAborted();
      if(allowUsage&&name.trim()&&name.trim()!==saved.name){const result=await managePi(ready.home,{operation:'usage_configure',account:ready.id,name:name.trim()});controller.signal.throwIfAborted();saved=result.accountInfo??{...saved,name:name.trim()};remember(saved);setReady(saved);}
      controller.signal.throwIfAborted();
      const view=await khorAgent('read');controller.signal.throwIfAborted();if(alive.current)onDone({...view,accounts:[...view.accounts.filter(account=>account.id!==saved.id),saved]},saved.id);
    }catch(reason){if(alive.current&&!controller.signal.aborted)setError(said(reason));}
    finally{submitting.current=false;if(alive.current)setBusy(false);}
  };
  const authField=<div className="space-y-in"><span className="text-callout text-muted-foreground">{gui.add_auth}</span><PopupButton look="field" label={gui.add_auth} value={ready?.auth_type??method} disabled={busy||!!ready} mark={{'data-account-auth':true}}
    onPick={value=>{setMethod(value);credentialReady.current=false;setError(null);}} choices={methods.map(item=>({value:item.id,label:item.label,mark:{'data-account-method':item.id}}))}/></div>;
  return <div data-pi-account-form data-account-stage-form={onStage?true:undefined} data-account-submission={submission?true:undefined} inert={externalBusy||undefined} data-subscription-draft={!ready&&subscription?true:undefined} className="space-y-group">
    {((!ready&&(!busy||!state))||(allowUsage&&ready))&&<div className="space-y-row">
      {!hideHome&&<div className="space-y-in"><label className="block text-callout text-muted-foreground">{gui.agent_credential_home}</label><ChoiceField label={gui.agent_credential_home} value={machine?.name??''} selected={home} disabled={!!target.current||!!initialHome||busy} options={machines.map(device=>({id:device.id,label:device.name,icon:<MachineAvatar face={device.face} className="h-ctl-sm w-ctl-sm shrink-0"/>}))} onPick={setHome}/></div>}
      <div className="space-y-in"><label className="block text-callout text-muted-foreground">{gui.accounts_provider}</label><ChoiceField presentation="plain" label={gui.accounts_provider} value={providerName} selected={providerId} placeholder={gui.choice_placeholder} disabled={!!target.current||busy}
        options={providers.map(provider=>({id:provider.id,label:provider.id==='newapi'?gui.accounts_provider_newapi:provider.name,terms:provider.id==='newapi'?`newapi new-api New API ${provider.name} ${gui.agent_compatible_provider}`:provider.id}))} onPick={selectProvider}/></div>
      <label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.agent_account_name}<Input data-account-name disabled={busy} value={name} onChange={event=>setName(event.target.value)} placeholder={providerName}/></label>
      {!ready&&provider&&(!native||wantModel)&&(providerId==='newapi'||custom)&&<label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.agent_base_url}<Input data-account-base disabled={busy} value={base} onChange={event=>{setBase(event.target.value);setError(null);}} placeholder="https://" autoCapitalize="off" autoCorrect="off" spellCheck={false}/></label>}
      {!ready&&provider&&(!native||wantModel)&&providerId!=='newapi'&&!custom&&<Button variant="ghost" size="sm" disabled={busy} onClick={()=>setCustom(true)}>{gui.agent_base_override}</Button>}
      {!ready&&provider&&<div data-account-setup-capabilities className="space-y-group">
        <section data-account-model-setup className="space-y-row">
          {allowUsage?<label className="flex items-center gap-in text-callout font-label"><Checkbox data-account-enable-model checked={wantModel} disabled={busy} onCheckedChange={setWantModel}/>{gui.agent_account_inference}</label>:null}
          {wantModel&&<>{authField}<p className="text-caption text-secondary-foreground">{gui.account_model_access_note}</p></>}
        </section>
        {allowUsage&&<section data-account-usage-setup className="space-y-row">
          <label className="flex items-center gap-in text-callout font-label"><Checkbox data-account-enable-usage checked={wantUsage} disabled={busy||!supportsUsage} onCheckedChange={value=>{setWantUsage(value);if(!value)clearSubscription();}}/>{gui.account_usage}</label>
          {wantUsage&&supportsUsage&&<>
            {nativeProvider&&<div className="space-y-in"><span className="text-callout text-muted-foreground">{gui.account_query_source}</span><PopupButton look="field" label={gui.account_query_source} value={usageSource} disabled={busy||!!target.current} mark={{'data-account-usage-source':true}} onPick={value=>{clearSubscription();setUsageSource(value as 'key'|'existing');setError(null);}}
              choices={[...(supportsQuery?[{value:'key',label:gui.account_api_key}]:[]),{value:'existing',label:gui.account_existing_login}].map(item=>({...item,mark:{'data-account-query-source':item.value}}))}/></div>}
            {native?<>{!subscription&&<SubscriptionImport devices={machines} registered={[]} machine={home} provider={nativeProvider??undefined} actions={false} onCancel={onCancel} onSelect={selectSubscription}/>}</>:<>
              {wantModel&&method==='api_key'&&canReuseModelKey(providerId)&&<label className="flex items-center gap-in text-callout"><Checkbox data-account-use-model-key checked={reuseKey} disabled={busy} onCheckedChange={setReuseKey}/>{gui.account_usage_reuse}</label>}
              {!reuse&&<label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.account_api_key}<Input type="password" data-account-initial-query disabled={busy} autoComplete="off" value={queryKey} onChange={event=>{setQueryKey(event.target.value);setError(null);}}/></label>}
              <p className="text-caption text-secondary-foreground">{queryNeedsAdmin(providerId)?gui.accounts_needs_admin:gui.account_query_key_note}</p>
            </>}
          </>}
          {!supportsUsage&&<p className="text-caption text-secondary-foreground">{gui.account_usage_unsupported}</p>}
        </section>}
        {allowUsage&&!wantModel&&!wantUsage&&<p className="text-callout text-secondary-foreground">{gui.account_choose_capability}</p>}
      </div>}
      {ready?.auth_type&&authField}
      {!ready&&<p className="text-callout text-secondary-foreground">{onStage?gui.account_draft_note:native?gui.subscriptions_save_note:gui.agent_auth_local}</p>}
    </div>}
    {!ready&&busy&&state&&<div className="space-y-row" aria-busy={state.status==='running'}>
      <p className="text-callout text-secondary-foreground">{gui.agent_auth_wait}</p>
      {(state.events??[]).map((event,index)=><div key={index} className="space-y-in text-callout">
        {(event.message||event.instructions)&&<p className="whitespace-pre-wrap break-words">{event.message??event.instructions}</p>}
        {event.links?.map(link=><Button key={link.url} variant="ghost" onClick={()=>void openLink(link.url).catch(reason=>setError(said(reason)))}>{link.label??gui.agent_auth_open}</Button>)}
        {event.userCode&&<p className="select-text font-mono text-read" data-selectable>{event.userCode}</p>}
        {(event.url||event.verificationUri)&&<Button variant="secondary" onClick={()=>void openLink(event.url??event.verificationUri!).catch(reason=>setError(said(reason)))}>{gui.agent_auth_open}</Button>}
      </div>)}
      {state.prompt&&<div className="space-y-in" key={state.ask}>
        <label className="block text-callout text-muted-foreground" htmlFor="pi-auth-answer">{state.prompt.message}</label>
        {state.prompt.type==='select'?<Select id="pi-auth-answer" aria-label={state.prompt.message} value={answer} items={[{value:'',label:gui.choice_placeholder,disabled:true},...(state.prompt.options??[]).map(option=>({value:option.id,label:option.label}))]} onValueChange={setAnswer}/>:<Input id="pi-auth-answer" data-pi-auth-answer type={state.prompt.type==='secret'?'password':'text'} autoComplete="off" autoCapitalize="off" autoCorrect="off" spellCheck={false} value={answer} placeholder={state.prompt.placeholder} onChange={event=>setAnswer(event.target.value)} onKeyDown={event=>{if(event.key==='Enter'&&!event.nativeEvent.isComposing){event.preventDefault();void reply();}}}/>}
        <Button data-pi-auth-continue disabled={responding||(state.prompt.type!=='text'&&!answer.trim())} onClick={()=>void reply()}>{gui.agent_auth_continue}</Button>
      </div>}
    </div>}
    {ready&&<div data-account-capabilities className="space-y-group">
      {allowUsage&&<p className="text-callout text-secondary-foreground">{gui.account_ready}</p>}
      <section data-account-model className="space-y-row">
        {allowUsage&&<h3 className="text-callout font-label">{gui.agent_account_inference}</h3>}
        {ready.configured?<><label className="block text-callout text-muted-foreground">{gui.agent_default_model}</label><PiModelField account={ready} value={model} onChange={setModel} label={gui.agent_default_model} disabled={busy||usageBusy}/></>:<p className="text-callout text-secondary-foreground">{gui.account_model_unavailable}</p>}
        <Button variant="ghost" size="sm" data-account-model-connect disabled={busy||usageBusy} onClick={()=>{clearSubscription();setReady(undefined);setWantModel(true);setWantUsage(false);credentialReady.current=false;setState(null);setMethod(ready.auth_type??provider?.methods[0]?.id??'api_key');}}>{ready.configured?gui.agent_auth_retry:gui.agent_account_auth}</Button>
      </section>
      {allowUsage&&<AccountUsageSetup account={ready} onAccount={updated=>{target.current=updated;setReady(updated);}} onBusy={setUsageBusy}/>}
    </div>}
    {error&&<p role="alert" className="whitespace-pre-wrap break-words text-callout text-state-failed">{error}</p>}
    {onStage?<div className="flex justify-end"><Button data-account-stage variant="glass" size="auto" disabled={externalBusy||!provider||!home||(!wantModel&&!wantUsage)||(native&&!subscription)} onClick={()=>void connect()}>{draft?gui.account_draft_update:gui.accounts_register}</Button></div>:
    submission?<div className="flex items-center justify-end gap-in">
      <Button data-account-import-cancel variant="ghost" disabled={busy&&!state} onClick={()=>{operation.current?.abort();onCancel();}}>{gui.close}</Button>
      {!busy&&error&&<Button data-account-import-retry variant="primary" onClick={()=>void connect()}>{gui.region_retry}</Button>}
    </div>:<TaskActions busy={usageBusy||(busy&&!['waiting','running'].includes(state?.status??''))} close={<Button variant="ghost" disabled={usageBusy} onClick={()=>{operation.current?.abort();onCancel();}}>{gui.close}</Button>}
      primary={ready?<Button variant="primary" size="auto" data-pi-save-default disabled={busy||usageBusy||(!allowUsage&&!model.trim())} onClick={()=>void finish()}>{allowUsage?gui.watch_save:gui.agent_model_save_default}</Button>:
        <Button variant="primary" size="auto" data-pi-connect={!native||undefined} data-subscription-save={native||undefined} disabled={busy||!provider||!home||(!wantModel&&!wantUsage)||(native&&!subscription)} loading={busy&&!state} onClick={()=>void connect()}>{native?gui.watch_save:gui.agent_connect}</Button>}/>}

  </div>;
}
export function PiAccountDialog({ open, onOpenChange, account, home, onDone, restoreFocus = true }: { open: boolean; onOpenChange: (open: boolean) => void; account?: KhorAgentAccount; home?: string; onDone: (view: KhorAgentView, id: string) => void; restoreFocus?: boolean }) {
  const title = useRef<HTMLHeadingElement>(null);
  return <Dialog open={open} onOpenChange={onOpenChange}><TaskOverlay purpose="edit" scrollable data-pi-account-dialog onOpenAutoFocus={(e) => { e.preventDefault(); title.current?.focus(); }} onCloseAutoFocus={(e) => { if (!restoreFocus) e.preventDefault(); }}><DialogHeader><DialogTitle ref={title} tabIndex={-1}>{account ? gui.agent_model_account : gui.agent_account_add}</DialogTitle></DialogHeader>{open && <PiAccountForm key={account?.id ?? home ?? "new"} account={account} home={home} onCancel={() => onOpenChange(false)} onDone={(view, id) => { onDone(view, id); onOpenChange(false); }} />}</TaskOverlay></Dialog>;
}
