import {useAgentDiscovery} from '@/hooks/use-agent-discovery';
import {markImportApplying} from '@/lib/session-import-progress';
import {importAgentFacts} from '@/lib/import-agent-facts';
import {useFocusedPage} from "@/lib/focused-page";
/** Discovery stays in the sidebar. Reading owns one ephemeral content tab. */
import {useCallback,useContext,useEffect,useMemo,useRef,useState,type KeyboardEvent} from 'react';
import {useCommittedCallback} from '@/hooks/use-committed-callback';
import {ImportBackControl,ImportMachineControl,ImportAgentControl,ImportSearchControl,ImportQueryField,ImportArrangementControl,ImportActionControls} from '@/views/SessionImportControls';
import {agentFleet,sessionImport,type AgentFleet,type DeviceRow,type ImportCatalog,type ImportRow} from '@/api';
import {importMachineAway} from '@/components/ImportPicker';
import {ListPane} from '@/components/ListPane';
import {SideSeat} from '@/components/SideHead';
import {SideList,type SideRow} from '@/components/SideList';
import {sessionKind} from '@/components/SessionFace';
import {HeaderTitle} from '@/components/HeaderIdentity';
import {Button} from '@/components/ui/button';
import {IconCheck} from '@/components/icons';
import {ListReadingContext} from '@/hooks/use-list-reading';
import type {PaneWidth} from '@/hooks/use-list-width';
import {agentPresentation} from '@/lib/acp-session';
import {importAction,canPreviewImport,importAgentChoices,importRows,importRowKey,importWorkspaces,discoveredImportAgents} from '@/lib/session-import';
import {readImportCatalog,refreshImportCatalog,receiveImportCatalog} from '@/lib/session-import-source';
import {openImportPreview,readImportMessage,type ImportPreview} from '@/lib/session-import-preview';
import {claimImportIntent,settleImportIntent} from '@/lib/session-import-intent';
import {gui,speaking} from '@/gen/catalog';
import {ago} from '@/words';
import {imeKey} from '@/lib/ime';

const reasons:Record<string,string>={stale:gui.import_refresh_required,directory_unknown:gui.import_directory_unknown,directory_unavailable:gui.import_directory_unavailable,running_elsewhere:gui.import_external_readonly,restore_unsupported:gui.import_restore_unsupported,owner_unknown:gui.import_owner_unknown,auth_required:gui.import_auth_required,identity_conflict:gui.import_identity_conflict,already_managed:gui.import_existing};
function why(error:unknown){
  const message=String(error instanceof Error?error.message:error);
  const refusal=/^Session import (?:is unavailable|refused): ([a-z_-]+)$/.exec(message);
  if(!refusal)return message;
  const reason=refusal[1].replaceAll('-','_');
  return Object.hasOwn(reasons,reason)?reasons[reason]:gui.import_restore_failed;
}
type Source={catalog:ImportCatalog;fleet:AgentFleet|null};
type Choice={home:string;row:ImportRow};

function MessageExcerpt({load}:{load:(signal:AbortSignal)=>Promise<string>}){
  const viewport=useContext(ListReadingContext),element=useRef<HTMLSpanElement>(null);
  const [text,setText]=useState('');
  useEffect(()=>{
    const controller=new AbortController();let started=false;
    const observer=new IntersectionObserver(entries=>{
      if(started||!entries.some(entry=>entry.isIntersecting))return;started=true;observer.disconnect();
      void load(controller.signal).then(text=>{if(!controller.signal.aborted)setText(text);},()=>{});
    },{root:viewport});
    if(element.current)observer.observe(element.current);
    return()=>{observer.disconnect();controller.abort();};
  },[load,viewport]);
  return <span ref={element} data-import-message title={text}>{text||'\u00a0'}</span>;
}

export function SessionImportSidebar({devices,pane,narrow,watchCatalog,previewKey,onCancel,onPreview,onImported,onOpen}:{
  devices:DeviceRow[];pane:PaneWidth|null;narrow:boolean;watchCatalog:boolean;previewKey:string|null;
  onCancel:()=>void;onPreview:(preview:ImportPreview)=>void;onImported:(choice:Choice,id:string)=>void;onOpen:(id:string)=>void;
}){
  useFocusedPage();
  const machines=useMemo(()=>devices.filter(machine=>machine.hosts&&!machine.sponsor),[devices]);
  const [machine,setMachine]=useState<string|null>(null);
  const home=machine??machines.find(device=>device.me)?.id??machines[0]?.id??null;
  const device=machines.find(device=>device.id===home);
  const offline=!!home&&(!device||!!importMachineAway(device));
  const [sources,setSources]=useState<Record<string,Source>>({});
  const sourcesRef=useRef(sources);sourcesRef.current=sources;
  const [queriedHome,setQueriedHome]=useState<string|null>(null);
  const [query,setQuery]=useState(''),[agent,setAgent]=useState('');
  const [searching,setSearching]=useState(false),searchField=useRef<HTMLInputElement>(null);
  useEffect(()=>{if(searching)searchField.current?.focus({preventScroll:true});},[searching]);
  const [arrange,setArrange]=useState<'workspace'|'recent'>('workspace');
  const [refreshing,setRefreshing]=useState(false),[batch,setBatch]=useState(false);
  useAgentDiscovery(watchCatalog&&!offline&&!batch&&!refreshing?home:null);
  const [picked,setPicked]=useState(new Map<string,Choice>());
  const [error,setError]=useState<string|null>(null),[problems,setProblems]=useState<Record<string,string>>({});
  const [imported,setImported]=useState(0),[failures,setFailures]=useState<Record<string,string>>({});
  const epoch=useRef(0),previewEpoch=useRef(0),live=useRef(true),applying=useRef(false);
  const deliveries=useRef(new Map<string,string>());
  const admitted=useRef(new Map<string,string>());
  const previews=useRef(new Map<string,Promise<ImportPreview>>());
  const excerpts=useRef(new Map<string,{signal:AbortSignal;read:Promise<string>}>());
  const waiting=useRef<(()=>void)[]>([]),running=useRef(0);
  const source=!offline&&home===queriedHome&&home?sources[home]:undefined,catalog=source?.catalog;
  const agents=useMemo(()=>catalog?importAgentChoices(catalog,source?.fleet??null):[],[catalog,source?.fleet]);
  // A refreshed source may not yet include the completed read-only admission.
  // Sort with the same receipt that owns the row's displayed imported state.
  const rows=useMemo(()=>importRows(catalog?.rows.filter(row=>catalog.agents.some(item=>item.agent===row.agent&&item.status==='sessions')).map(row=>{
    const id=admitted.current.get(importRowKey(home!,row));
    return id?{...row,existing_id:id,legacy_readonly:false,takeover:false}:row;
  })??[],agent,'',query),[catalog,home,agent,query]);
  const workspaces=useMemo(()=>importWorkspaces(rows),[rows]);
  // The count, filter and disclosure must describe the very same discovered
  // source set. Installation paths remain source facts, not another count.
  const identified=catalog?agents.length:null;
  useEffect(()=>{live.current=true;return()=>{live.current=false;epoch.current++;previewEpoch.current++;};},[]);

  const refresh=async(selected:string,force=false)=>{
    const generation=epoch.current;setRefreshing(true);setError(null);setProblems({});
    try{
      const [catalog,inventory]=await Promise.all([readImportCatalog(selected),agentFleet(selected).then(value=>({value,error:null}),error=>({value:null,error:why(error)}))]);
      const fleet=inventory.value;
      if(generation!==epoch.current)return;
      setSources(was=>receiveImportCatalog(was,selected,catalog,fleet));
      setQueriedHome(selected);
      if(inventory.error)setProblems(was=>({...was,inventory:inventory.error!}));
      const installed=fleet?discoveredImportAgents(fleet):new Set<string>();
      const choices=importAgentChoices(catalog,fleet).filter(item=>(force||installed.has(item.agent))&&(force||item.at_ms===null||Date.now()-item.at_ms>60_000));
      let index=0;
      const worker=async()=>{while(generation===epoch.current&&index<choices.length){
        const item=choices[index++];
        try{const fresh=await refreshImportCatalog(selected,item.agent);if(generation===epoch.current)setSources(was=>receiveImportCatalog(was,selected,fresh,fleet));}
        catch(error){if(generation!==epoch.current)return;setProblems(was=>({...was,[item.agent]:why(error)}));
          const failed=await readImportCatalog(selected).catch(()=>null);
          if(generation===epoch.current&&failed)setSources(was=>receiveImportCatalog(was,selected,failed,fleet));}
      }};
      await Promise.all([worker(),worker()]);
    }catch(error){if(generation===epoch.current){setQueriedHome(null);setSources(was=>{const next={...was};delete next[selected];return next;});setError(why(error));}}
    finally{if(generation===epoch.current)setRefreshing(false);}
  };
  useEffect(()=>{
    epoch.current++;previewEpoch.current++;setQueriedHome(null);setRefreshing(false);setError(null);setProblems({});
    if(home&&!offline)void refresh(home);
    return()=>{epoch.current++;};
    // Reachability is part of the request lifetime: offline cached rows never render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  },[home,offline]);
  useEffect(()=>{
    if(!home||offline)return;
    const updated=(event:Event)=>{const catalog=(event as CustomEvent<ImportCatalog>).detail;
      if(catalog?.home===home)setSources(was=>receiveImportCatalog(was,home,catalog));};
    window.addEventListener('agent-catalog:updated',updated);
    return()=>window.removeEventListener('agent-catalog:updated',updated);
  },[home,offline]);

  const getPreview=useCallback((home:string,row:ImportRow)=>{
    const key=JSON.stringify([importRowKey(home,row),row.updated_at??sourcesRef.current[home]?.catalog.at_ms]);let read=previews.current.get(key);
    if(!read){read=openImportPreview(home,row);previews.current.set(key,read);void read.catch(()=>previews.current.delete(key));}
    while(previews.current.size>96)previews.current.delete(previews.current.keys().next().value!);
    return read;
  },[]);
  const message=useCallback(async(home:string,row:ImportRow,signal:AbortSignal)=>{
    const key=JSON.stringify([importRowKey(home,row),row.updated_at??sourcesRef.current[home]?.catalog.at_ms]);const cached=excerpts.current.get(key);if(cached&&!cached.signal.aborted)return cached.read;
    const read=(async()=>{
      await new Promise<void>(resolve=>{if(running.current<2){running.current++;resolve();}else waiting.current.push(resolve);});
      try{if(signal.aborted||!live.current)return '';return await readImportMessage(await getPreview(home,row),signal);}
      finally{const next=waiting.current.shift();if(next)next();else running.current--;}
    })();
    excerpts.current.set(key,{signal,read});
    const evict=()=>{if(excerpts.current.get(key)?.read===read)excerpts.current.delete(key);};
    void read.then(()=>{if(signal.aborted)evict();},evict);
    while(excerpts.current.size>96)excerpts.current.delete(excerpts.current.keys().next().value!);
    return read;
  },[getPreview]);
  const showPreview=async(row:ImportRow)=>{
    if(!home||offline)return;
    if(row.existing_id){previewEpoch.current++;onOpen(row.existing_id);return;}
    const request=++previewEpoch.current;setError(null);
    try{const preview=await getPreview(home,row);if(live.current&&request===previewEpoch.current)onPreview(preview);}
    catch(error){if(live.current&&request===previewEpoch.current)setError(why(error));}
  };
  const selected=[...picked.values()];
  const eligible=selected.filter(choice=>{
    const machine=devices.find(device=>device.id===choice.home),catalog=sources[choice.home]?.catalog;
    const row=catalog?.rows.find(row=>importRowKey(choice.home,row)===importRowKey(choice.home,choice.row));
    return machine&&!importMachineAway(machine)&&row&&!admitted.current.has(importRowKey(choice.home,row))&&importAction(row,catalog?.agents.find(agent=>agent.agent===row.agent))==='import';
  });
  const canImport=eligible.length>0;
  const apply=async()=>{
    if(!canImport||applying.current)return;
    applying.current=true;previewEpoch.current++;setBatch(true);setError(null);setImported(0);
    setFailures(was=>Object.fromEntries(Object.entries(was).filter(([key])=>!eligible.some(choice=>importRowKey(choice.home,choice.row)===key))));
    for(const choice of eligible){
      if(!live.current)break;
      const key=importRowKey(choice.home,choice.row),row=sources[choice.home]?.catalog.rows.find(row=>importRowKey(choice.home,row)===key);
      if(!row)continue;
      markImportApplying(choice.home,row.agent,row.native_id,true);
      try{
        const action=importAction(row,sources[choice.home]?.catalog.agents.find(agent=>agent.agent===row.agent));let id:string;
        if(action==='import'){
          const token=deliveries.current.get(key)??await claimImportIntent(choice.home,row.agent,row.native_id,'import');deliveries.current.set(key,token);
          const reply=await sessionImport(choice.home,{kind:'apply',agent:row.agent,native_id:row.native_id,intent:'import',token});
          if(reply.kind!=='imported'||reply.home!==choice.home||reply.intent!=='import')throw new Error(gui.import_source_changed);id=reply.id;
          await settleImportIntent(choice.home,row.agent,row.native_id,'import',token).then(()=>deliveries.current.delete(key),()=>undefined);
        }else throw new Error(gui.import_source_changed);
        if(!live.current)break;
        admitted.current.set(key,id);
        setPicked(was=>{const next=new Map(was);next.delete(key);return next;});setImported(count=>count+1);
        setSources(was=>{const old=was[choice.home];return old?{...was,[choice.home]:{...old,catalog:{...old.catalog,rows:old.catalog.rows.map(item=>importRowKey(choice.home,item)===key?{...item,existing_id:id,legacy_readonly:false,takeover:false}:item)}}}:was;});
        onImported(choice,id);
      }catch(error){if(live.current)setFailures(was=>({...was,[key]:why(error)}));}
      finally{markImportApplying(choice.home,row.agent,row.native_id,false);}
    }
    applying.current=false;if(live.current)setBatch(false);
  };

  const ordered=arrange==='workspace'?workspaces.flatMap(group=>group.rows.map(row=>({row,group:group.cwd||gui.import_directory_unknown}))):rows.map(row=>({row,group:''}));
  const sideRows:SideRow[]=ordered.map(({row,group})=>{
    const sourceAgent=catalog?.agents.find(item=>item.agent===row.agent);
    const key=importRowKey(home!,row),action=admitted.current.has(key)?'open':importAction(row,sourceAgent);
    const readable=canPreviewImport(row,sourceAgent),failure=failures[key];
    const state=row.legacy_readonly?gui.import_legacy_readonly:action==='import'?gui.import_ready:row.reason&&reasons[row.reason]||row.execution==='live'&&gui.import_external_readonly||row.execution==='offline'&&gui.import_status_offline||gui.import_unknown_readonly;
    return {id:key,group,pinned:false,face:{machine:device?.face??null},mark:sessionKind('observe',row.agent),title:row.title,
      name:row.title,find:`${row.title} ${row.cwd}`,selected:previewKey===key,
      sub:failure?<span role="alert" className="text-destructive">{failure}</span>:!readable?gui.import_read_unsupported:row.preview_on_demand?undefined:
        <ImportExcerpt key={JSON.stringify([key,row.updated_at])} row={row} home={home!} read={message}/>,
      corners:{top:admitted.current.has(key)||row.existing_id&&!row.legacy_readonly?gui.import_existing:state,bottom:row.updated_at&&Number.isFinite(Date.parse(row.updated_at))?<span title={gui.import_updated_at}>{ago(Date.parse(row.updated_at))}</span>:undefined},
      menu:[],onOpen:row.existing_id||readable?()=>void showPreview(row):undefined,rowData:{'data-import-row':key,'data-import-agent':row.agent,'data-import-intent':action},
      after:<button type="button" data-import-select={key} aria-label={`${picked.has(key)?gui.files_deselect:gui.files_select} ${row.title}`} aria-pressed={picked.has(key)} disabled={action!=='import'||batch}
        onClick={()=>{setImported(0);setPicked(was=>{const next=new Map(was);if(!next.delete(key))next.set(key,{home:home!,row});return next;});}}
        className="flex min-h-touch w-touch flex-none items-center justify-center rounded-md disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-ring">
        <span className={`grid size-4 place-items-center rounded-full border ${picked.has(key)?'border-brand-strong bg-brand-strong text-on-brand':''}`}>{picked.has(key)&&<IconCheck className="size-3"/>}</span>
      </button>};
  });
  const cancel=useCommittedCallback(onCancel),reload=useCommittedCallback(()=>{if(home)void refresh(home,true);}),submit=useCommittedCallback(()=>{void apply();});
  const pickMachine=useCallback((id:string)=>{setAgent('');setMachine(id);},[]);
  const toggleSearch=useCallback(()=>{setQuery('');setSearching(value=>!value);},[]);
  const searchKey=useCommittedCallback((event:KeyboardEvent<HTMLInputElement>)=>{if(!imeKey(event)&&event.key==='Escape'){event.preventDefault();if(query)setQuery('');else setSearching(false);}});
  const language=speaking();
  const head=<SideSeat><div data-import-header className="flex min-w-0 w-full flex-col gap-in py-in">
    <div className="flex min-w-0 items-center gap-in">
      <ImportBackControl language={language} disabled={batch} onCancel={cancel}/>
      <div className="min-w-0 flex-1"><HeaderTitle title={gui.import_title}>{gui.import_title}</HeaderTitle></div>
      <div className="min-w-0 max-w-1/2"><ImportMachineControl language={language} machines={machines} home={home??''} disabled={batch} onPick={pickMachine}/></div>
    </div>
    <div className="flex min-w-0 items-center gap-in">
      <div className="min-w-0 flex-1">{searching?<ImportQueryField ref={searchField} data-import-field aria-label={gui.import_search} placeholder={gui.import_search} value={query} onValueChange={setQuery} onKeyDown={searchKey}/>:<ImportAgentControl language={language} agents={agents} agent={agent} identified={identified} refreshing={refreshing} disabled={!home||offline||batch} onPick={setAgent}/>}</div>
      <ImportSearchControl language={language} searching={searching} onToggle={toggleSearch}/>
    </div>
    <div className="flex min-w-0 items-center justify-between gap-in">
      <ImportArrangementControl language={language} arrange={arrange} onChange={setArrange}/>
      <ImportActionControls language={language} refreshing={refreshing} batch={batch} refreshDisabled={!home||offline||batch} canImport={canImport} imported={imported} showCompleted={imported>0&&picked.size===0} eligible={eligible.length} onRefresh={reload} onApply={submit}/>
    </div>
    {picked.size>eligible.length&&!batch&&<div className="flex items-center gap-in text-caption text-muted-foreground"><span className="min-w-0 flex-1">{gui.import_selection_unavailable}</span><Button size="sm" variant="ghost" onClick={()=>setPicked(new Map())}>{gui.import_clear_selection}</Button></div>}
    {error&&<p role="alert" className="text-callout text-destructive">{error}</p>}
    {agents.length>0&&<details data-import-capabilities className="text-caption text-muted-foreground">
      <summary>{gui.import_source_capabilities}</summary>
      <div className="space-y-in py-in">{agents.map(item=>{
        const labels:Record<string,string>={source:gui.import_source_label,version:gui.import_adapter_version,cli:gui.import_cli,cli_version:gui.import_cli_version,desktop:gui.import_desktop,history:gui.import_history_store,authenticated:gui.import_authenticated,create:gui.import_capability_create,read:gui.import_preview,restore:gui.import_capability_restore,release:gui.import_capability_release};
        const sources:Record<string,string>={builtin:gui.import_source_builtin,registry:gui.import_source_registry,custom:gui.import_source_custom,legacy:gui.import_source_legacy};
        return <div key={item.agent} data-import-agent-facts={item.agent}>
          <p className="font-label">{agentPresentation(item.agent).name}</p>
          <dl>{importAgentFacts(item).map(fact=><div key={fact.key} className="flex min-w-0 gap-in">
            <dt className="flex-none">{labels[fact.key]}</dt>
            <dd className="min-w-0 break-words">{fact.key==='source'?sources[String(fact.value)]??gui.filter_unknown:typeof fact.value==='boolean'?fact.value?gui.import_fact_yes:gui.import_fact_no:fact.value}</dd>
          </div>)}</dl>
        </div>;
      })}</div>
    </details>}
    {(Object.keys(problems).length>0||agents.some(item=>item.status==='cannot'||item.status==='failed'))&&<details className="text-caption text-muted-foreground"><summary>{gui.import_discovery_status}</summary>
      {Object.entries(problems).map(([agent,reason])=><p key={agent}>{agent==='inventory'?gui.agent_recognition:agentPresentation(agent).name} · {reason}</p>)}
      {agents.filter(item=>!problems[item.agent]&&(item.status==='cannot'||item.status==='failed')).map(item=><p key={item.agent}>{agentPresentation(item.agent).name} · {item.reason??gui.import_read_unsupported}</p>)}
    </details>}
  </div></SideSeat>;
  return <ListPane mark="data-import-sidebar" name={gui.import_title} pane={pane} narrow={narrow} seat="side" head={head}
    onRefresh={home&&!offline?()=>refresh(home,true):undefined} seam={{'data-list-seam':''}}>
    <SideList rows={sideRows} loading={!!home&&!offline&&!error&&(!catalog||refreshing&&rows.length===0)} query="" filtered={!!query||!!agent} virtual
      label={group=>group} empty={offline?gui.import_status_offline:!home?gui.import_no_machines:query?gui.no_matches:gui.import_empty} none={gui.no_matches} mark={{'data-import-list':''}}/>
  </ListPane>;
}

function ImportExcerpt({home,row,read}:{home:string;row:ImportRow;read:(home:string,row:ImportRow,signal:AbortSignal)=>Promise<string>}){
  const load=useCallback((signal:AbortSignal)=>read(home,row,signal),[home,row,read]);
  return <MessageExcerpt load={load}/>;
}
