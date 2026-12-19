import {useEffect,useId,useRef,useState} from 'react';
import {fetchQuotaBoard,importSubscription,previewAccount,said,type AccountRing,type DeviceRow} from '@/api';
import {SideSeat} from '@/components/SideHead';
import {SideList,type SideRow} from '@/components/SideList';
import {HeaderTitle} from '@/components/HeaderIdentity';
import {MachineFace} from '@/components/SessionFace';
import {importMachineAway} from '@/components/ImportPicker';
import {GlassCircle} from '@/components/Glass';
import {RegionState} from '@/components/RegionState';
import {IconBack,IconCheck,IconClose,IconReload,IconSearch} from '@/components/icons';
import {PopupButton} from '@/components/ui/popup-button';
import {SearchField} from '@/components/ui/input';
import {Button} from '@/components/ui/button';
import {imeKey} from '@/lib/ime';
import {InlineTask} from '@/components/ui/dialog';
import {PiAccountForm} from './PiAccount';
import {subscriptionMachines,subscriptionKey,useSubscriptionDiscovery,type DiscoveredSubscription} from '@/hooks/use-subscription-discovery';
import {draftPreviewRequest,type AccountDraft,type AccountPreview,type StagedAccount} from '@/lib/account-draft';
import {gui,msg,state} from '@/gen/catalog';

type Choice={key:string;subscription:DiscoveredSubscription}|{key:string;draft:string};
const temporaryRing=(device:DeviceRow,key:string,name:string,provider:string,kind:string):AccountRing=>({
 home_name:device.shown,mine:device.me,strain:null,age_ms:0,base_url:null,budget:null,unit:null,pinned:false,kind,
 reading:{account:key,home:device.id,name,provider,fill:null,spent:null,limit:null,currency:null,unlimited:false,resets_at:null,trouble:'usage-not-configured',at_ms:Date.now(),remaining:null,expires_at:null,models:[],days:[],spent_this_month:null,spent_all_time:null,model_days:[],log_capped:null,windows:[],plan:null,credits:null,model_tokens:[],zone:null},
});

/** One sidebar, one viewport. Page-owned drafts are never persisted. */
export function SubscriptionDiscovery({devices,accounts,machine,onMachineChange,query,onQueryChange,onBack,presentAccount,onPreview,onImported}:{
 devices:DeviceRow[];accounts:AccountRing[];machine:string;onMachineChange:(machine:string)=>void;
 query:string;onQueryChange:(query:string)=>void;onBack:()=>void;
 presentAccount:(account:AccountRing)=>SideRow;onPreview:(preview:AccountPreview|null)=>void;onImported:(id:string,board:AccountRing[])=>void;
}){
 const machines=subscriptionMachines(devices),scoped=machines.filter(device=>device.id===machine);
 const {rows,pending,failed,refresh,ready}=useSubscriptionDiscovery(scoped);
 const [searching,setSearching]=useState(!!query),searchField=useRef<HTMLInputElement>(null),searchId=useId();
 const [staged,setStaged]=useState<Map<string,StagedAccount>>(new Map()),stagedRef=useRef(staged);stagedRef.current=staged;
 const [selected,setSelected]=useState<Map<string,Choice>>(new Map()),[editing,setEditing]=useState<string|null>(null),[formVersion,setFormVersion]=useState(0);
 const [batch,setBatch]=useState(false),[active,setActive]=useState<string|null>(null),[error,setError]=useState<string|null>(null),[previewKey,setPreviewKey]=useState<string|null>(null);
 const [working,setWorking]=useState<string|null>(null),[problems,setProblems]=useState<Map<string,string>>(new Map());
 const previewKeyRef=useRef(previewKey);previewKeyRef.current=previewKey;
 const applying=useRef(false),queue=useRef<Choice[]>([]),live=useRef(true),previewEpoch=useRef(0);
 const admitted=useRef(new Map<string,string>()),previews=useRef(new Map<string,AccountRing>());
 useEffect(()=>{live.current=true;return()=>{live.current=false;previewEpoch.current++;};},[]);
 useEffect(()=>{if(searching)searchField.current?.focus({preventScroll:true});},[searching]);
 useEffect(()=>{setError(null);setEditing(null);setPreviewKey(null);previewKeyRef.current=null;previewEpoch.current++;onPreview(null);},[machine,onPreview]);
 const isAdded=(row:DiscoveredSubscription)=>admitted.current.has(subscriptionKey(row))||!!row.account&&accounts.some(account=>account.reading.account===row.account);
 const words=query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
 const matches=(...values:string[])=>words.every(word=>values.some(value=>value.toLocaleLowerCase().includes(word)));
 const available=(choice:Choice)=>{
  const home='subscription'in choice?choice.subscription.device.id:staged.get(choice.draft)?.draft.home;
  const device=machines.find(device=>device.id===home);
  return !!device&&!importMachineAway(device)&&!admitted.current.has(choice.key)&&('subscription'in choice?!isAdded(choice.subscription):!!staged.get(choice.draft)&&!staged.get(choice.draft)?.imported);
 };
 const canImport=selected.size>0&&[...selected.values()].every(available);
 const toggle=(choice:Choice)=>setSelected(old=>{const next=new Map(old);if(!next.delete(choice.key))next.set(choice.key,choice);return next;});
 const selector=(choice:Choice,name:string,disabled=false)=><button type="button" data-account-select={choice.key} aria-label={`${selected.has(choice.key)?gui.files_deselect:gui.files_select} ${name}`} aria-pressed={selected.has(choice.key)} disabled={disabled||batch||!available(choice)} onClick={()=>toggle(choice)}
  className="flex min-h-touch w-touch flex-none items-center justify-center rounded-md disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-ring">
  <span className={`grid size-4 place-items-center rounded-full border ${selected.has(choice.key)?'border-brand-strong bg-brand-strong text-on-brand':''}`}>{selected.has(choice.key)&&<IconCheck className="size-3"/>}</span>
 </button>;
 const showPreview=async(choice:Choice)=>{
  const generation=++previewEpoch.current;
  const item='draft'in choice?stagedRef.current.get(choice.draft):null;
  const device='subscription'in choice?choice.subscription.device:machines.find(device=>device.id===item?.draft.home);
  if(!device)return;
  const name='subscription'in choice?accounts.find(account=>account.reading.account===choice.subscription.account)?.reading.name??msg.sub_auto_name(choice.subscription.vendor):item!.draft.name;
  const request='subscription'in choice?{provider:choice.subscription.provider,name,kind:'sub' as const}:draftPreviewRequest(item!.draft);
  const base={key:choice.key,name,home:device.id,provider:request.provider};setPreviewKey(choice.key);previewKeyRef.current=choice.key;onPreview({...base,status:'loading',ring:null});
  try{
   const id='subscription'in choice?admitted.current.get(choice.key)??choice.subscription.account:item?.imported;
   const saved=accounts.find(account=>account.reading.account===id);
   const ring=saved??previews.current.get(choice.key)??await previewAccount(device.id,request);
   if(!live.current||generation!==previewEpoch.current)return;previews.current.set(choice.key,ring);onPreview({...base,status:'ready',ring});
  }catch(reason){if(live.current&&generation===previewEpoch.current)onPreview({...base,status:'error',ring:null,error:said(reason)});}
 };
 const stage=(draft:AccountDraft)=>{
  setStaged(old=>new Map(old).set(draft.id,{draft}));setSelected(old=>new Map(old).set(draft.id,{key:draft.id,draft:draft.id}));
  previews.current.delete(draft.id);setEditing(null);setFormVersion(value=>value+1);setError(null);
  if(previewKey===draft.id){setPreviewKey(null);onPreview(null);previewEpoch.current++;}
 };
 const completed=async(choice:Choice,id:string)=>{
  // Record delivery before requesting the board: a later read failure cannot
  // re-enable a completed account and create another one on retry.
  admitted.current.set(choice.key,id);setSelected(old=>{const next=new Map(old);next.delete(choice.key);return next;});
  if('draft'in choice)setStaged(old=>{const next=new Map(old),item=next.get(choice.draft);if(item)next.set(choice.draft,{...item,imported:id,draft:{...item.draft,queryKey:''}});return next;});
  try{const board=await fetchQuotaBoard();if(live.current){onImported(id,board);const ring=board.find(row=>row.reading.account===id);if(ring){previews.current.set(choice.key,ring);if(previewKeyRef.current===choice.key)onPreview({key:choice.key,name:ring.reading.name,home:ring.reading.home,provider:ring.reading.provider,status:'ready',ring});}}}
  catch(reason){if(live.current)setError(said(reason));}
 };
 const advance=async()=>{
  while(live.current&&queue.current.length){
   const choice=queue.current.shift()!;setWorking(choice.key);
   if('draft'in choice){setActive(choice.draft);return;}
   try{const id=await importSubscription(choice.subscription.device.id,choice.subscription.provider);if(!live.current)return;await completed(choice,id);}
   catch(reason){if(live.current){setError(`${choice.subscription.vendor}: ${said(reason)}`);setProblems(old=>new Map(old).set(choice.key,said(reason)));}queue.current=[];break;}
  }
  applying.current=false;if(live.current){setBatch(false);setActive(null);setWorking(null);}
 };
 const apply=()=>{if(!canImport||applying.current)return;applying.current=true;queue.current=[...selected.values()];setError(null);setProblems(old=>{const next=new Map(old);selected.forEach((_,key)=>next.delete(key));return next;});setBatch(true);void advance();};
 const detected:SideRow[]=rows.filter(row=>matches(msg.sub_auto_name(row.vendor),row.vendor,row.device.shown))
 .sort((a,b)=>Number(isAdded(a))-Number(isAdded(b))).map(row=>{
  const key=subscriptionKey(row),choice:Choice={key,subscription:row},saved=accounts.find(account=>account.reading.account===(admitted.current.get(key)??row.account));
  const name=saved?.reading.name??msg.sub_auto_name(row.vendor),ring=saved??previews.current.get(key)??temporaryRing(row.device,key,name,row.provider,'sub'),added=isAdded(row);
  return {...presentAccount(ring),id:key,group:'detected',pinned:false,title:name,selected:previewKey===key,dim:!ready(row.device.id),menu:[],onOpen:()=>void showPreview(choice),
   corners:{...presentAccount(ring).corners,top:added?gui.subscriptions_added:problems.has(key)?state.failed:working===key?gui.subscriptions_importing:ring.reading.trouble==='usage-not-configured'?gui.account_draft_status:presentAccount(ring).corners?.top,bottom:saved||previews.current.has(key)?presentAccount(ring).corners?.bottom:undefined},
   after:selector(choice,name,!ready(row.device.id)),rowData:{'data-subscription-row':key},openData:{'data-subscription-machine':row.device.id,'data-subscription-provider':row.provider}};
 });
 const registered:SideRow[]=[...staged.values()].filter(({draft})=>draft.home===machine&&matches(draft.name,draft.providerName,scoped[0]?.shown??'')).map((item):SideRow|null=>{
  const {draft}=item,device=machines.find(device=>device.id===draft.home);if(!device)return null;
  const request=draftPreviewRequest(draft),choice:Choice={key:draft.id,draft:draft.id},saved=accounts.find(account=>account.reading.account===item.imported),ring=saved??previews.current.get(draft.id)??temporaryRing(device,draft.id,draft.name,request.provider,request.kind);
  return {...presentAccount(ring),id:draft.id,group:'staged',pinned:false,title:draft.name,selected:previewKey===draft.id,
   corners:{...presentAccount(ring).corners,top:item.imported?gui.subscriptions_added:problems.has(draft.id)?item.receipt?gui.account_partial:state.failed:working===draft.id?gui.subscriptions_importing:item.receipt?gui.account_partial:gui.account_draft_status,bottom:saved||previews.current.has(draft.id)?presentAccount(ring).corners?.bottom:undefined},
   onOpen:()=>void showPreview(choice),after:selector(choice,draft.name),rowData:{'data-account-staged-row':draft.id},
   menu:item.imported?[]:[...(!item.receipt?[{key:'edit',label:gui.account_draft_edit,run:()=>{if(!batch){setEditing(draft.id);setFormVersion(value=>value+1);}}}]:[]),{key:'remove',label:gui.delete,destructive:true,ask:gui.accounts_remove_confirm,run:()=>{if(batch)return;setStaged(old=>{const next=new Map(old);next.delete(draft.id);return next;});setSelected(old=>{const next=new Map(old);next.delete(draft.id);return next;});previews.current.delete(draft.id);if(editing===draft.id)setEditing(null);if(previewKey===draft.id){onPreview(null);setPreviewKey(null);previewEpoch.current++;}}}],
  };
 }).filter((row):row is SideRow=>row!==null);
 const activeItem=active?staged.get(active):null;
 return <InlineTask data-quota-register-page data-subscription-discovery className="pb-nav-room" header={()=>
  <SideSeat><div data-quota-register-header data-subscription-header className="flex min-w-0 w-full flex-col gap-in py-in">
   <div className="flex min-w-0 items-center gap-in">
    <GlassCircle aria-label={gui.back} disabled={batch} onClick={onBack}><IconBack/></GlassCircle>
    <div className="min-w-0 flex-1"><HeaderTitle>{gui.account_import_title}</HeaderTitle></div>
    <div className="min-w-0 max-w-1/2"><PopupButton look="glass" className="max-w-full" label={gui.devices_tab} value={machine} onPick={onMachineChange} disabled={batch} mark={{'data-subscription-home':true}}
     choices={machines.map(device=>({value:device.id,label:device.shown,preview:<MachineFace face={device.face} system={device.vitals?.vitals.system??null} size="tab"/>,note:importMachineAway(device)?gui.import_status_offline:device.me?gui.machine_here:undefined}))}/></div>
   </div>
   <div className="flex min-w-0 items-center justify-between gap-in">
    <p data-subscription-count className="min-w-0 flex-1 truncate text-caption text-muted-foreground">{pending?gui.import_refreshing:failed.length&&rows.length===0?gui.import_discovery_status:gui.subscriptions_detected(rows.length)}</p>
    <div data-subscription-actions className="flex flex-none items-center gap-in">
     <GlassCircle data-subscription-refresh aria-label={gui.subscriptions_refresh} loading={pending} disabled={batch||scoped.length===0} onClick={refresh}><IconReload/></GlassCircle>
     <GlassCircle data-subscription-search-toggle aria-label={searching?gui.search_close:gui.subscriptions_search} aria-expanded={searching} aria-controls={searchId} onClick={()=>{onQueryChange('');setSearching(value=>!value);}}>{searching?<IconClose/>:<IconSearch/>}</GlassCircle>
     <Button data-account-import variant="primary" size="auto" disabled={!canImport||batch} loading={batch} onClick={apply}>{gui.import_selected_count(selected.size)}</Button>
    </div>
   </div>
   {searching&&<SearchField id={searchId} ref={searchField} data-subscription-search aria-label={gui.subscriptions_search} placeholder={gui.subscriptions_search} value={query} onValueChange={onQueryChange}
    onKeyDown={event=>{if(!imeKey(event)&&event.key==='Escape'){event.preventDefault();if(query)onQueryChange('');else setSearching(false);}}}/>}
   {selected.size>0&&!canImport&&!batch&&<p className="text-caption text-muted-foreground">{gui.import_selection_unavailable}</p>}
   {error&&<p role="alert" data-subscription-error className="text-callout text-state-failed">{error}</p>}
  </div></SideSeat>}>
  <div className="px-group" data-account-registration>
   {activeItem?<PiAccountForm key={`submit:${active}`} account={activeItem.receipt} draft={activeItem.draft} submission home={activeItem.draft.home} hideHome allowUsage
    onFailure={reason=>setProblems(old=>{const next=new Map(old);if(reason)next.set(active!,reason);else next.delete(active!);return next;})}
    onConnected={receipt=>setStaged(old=>{const next=new Map(old),item=next.get(active!);if(item)next.set(active!,{...item,receipt});return next;})}
    onCancel={()=>{queue.current=[];applying.current=false;setActive(null);setWorking(null);setBatch(false);}}
    onDone={(_view,id)=>{const choice:Choice={key:active!,draft:active!};setActive(null);void completed(choice,id).then(advance);}}/>:
    <PiAccountForm key={`${machine}:${editing??'new'}:${formVersion}`} draft={editing?staged.get(editing)?.draft:undefined} home={machine} hideHome allowUsage externalBusy={batch} onStage={stage} onCancel={()=>setEditing(null)} onDone={()=>{}}/>}
  </div>
  <SideList rows={[...detected,...registered]} loading={pending&&rows.length===0&&registered.length===0} query="" filtered={!!query} virtual
   mark={{'data-subscription-list':''}} label={group=>group==='detected'?gui.account_detected_group:gui.account_draft_group}
   empty={<span data-subscription-empty>{machines.length===0?gui.subscriptions_no_computers:query?gui.no_matches:failed.length?gui.import_discovery_status:gui.subscriptions_empty}</span>} none={gui.no_matches}/>
  {failed.map(({device,error})=><div key={device.id} data-subscription-status={device.id} className="px-group [&>[data-empty-state]]:h-auto [&>[data-empty-state]]:p-in"><RegionState state="error" message={`${device.shown} · ${error}`} onRetry={refresh}/></div>)}
 </InlineTask>;
}
