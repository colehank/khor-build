/** Source-first history browsing. Discovery never loads or resumes a session. */
import {useEffect,useMemo,useRef,useState} from 'react';
import {agentFleet,fetchDevices,sessionImport,type DeviceRow,type AgentFleet,type ImportCatalog,type ImportRow,type SessionImportReply} from '@/api';
import {ImportCalm,ImportResult,ImportSearch,importMachineAway} from '@/components/ImportPicker';
import {MachineField} from '@/components/MachineField';
import {ObservedSession} from '@/views/DetailPane';
import {SessionLinkScope} from '@/views/SessionLinkScope';
import {MachineFace,SessionFace} from '@/components/SessionFace';
import {sessionMark} from '@/components/BrandIcons';
import {Button} from '@/components/ui/button';
import {PopupButton} from '@/components/ui/popup-button';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {ScrollArea} from '@/components/ScrollArea';
import {VirtualRows,useVirtualRows} from '@/components/VirtualRows';
import {RegionState} from '@/components/RegionState';
import {IconBack,IconChevronRight,IconFiles,IconEye} from '@/components/icons';
import {agentPresentation} from '@/lib/acp-session';
import {importAction,importAgentChoices,importRows,importRowKey,importWorkspaces} from '@/lib/session-import';
import {readImportCatalog,refreshImportCatalog} from '@/lib/session-import-source';
import {gui} from '@/gen/catalog';
import {imeKey} from '@/lib/ime';
import {ago,basename} from '@/words';
import {claimImportIntent,settleImportIntent} from '@/lib/session-import-intent';
import './session-import.css';

export function importCatalogFrom(home:string,reply:SessionImportReply):ImportCatalog{
  if(reply.kind!=='catalog'||reply.value.home!==home)throw new Error(gui.import_source_changed);
  return reply.value;
}
const why=(error:unknown)=>String(error instanceof Error?error.message:error);
function unavailable(reason:string|null):string{
  switch(reason){
    case 'stale':return gui.import_refresh_required;
    case 'archive_unknown':return gui.import_archive_unknown;
    case 'directory_unknown':return gui.import_directory_unknown;
    case 'running_elsewhere':return gui.import_read_unsupported;
    case 'restore_unsupported':return gui.import_restore_unsupported;
    default:return gui.import_owner_unknown;
  }
}
type Source={catalog:ImportCatalog;fleet:AgentFleet|null};

export function SessionImportPage({onCancel,onImported}:{
  onCancel:()=>void;onImported:(id:string)=>void;
}){
  const [devices,setDevices]=useState<DeviceRow[]>([]),[home,setHome]=useState<string|null>(null);
  const [sources,setSources]=useState<Record<string,Source>>({});
  const [reading,setReading]=useState(false),[refreshing,setRefreshing]=useState(false);
  const [query,setQuery]=useState(''),[agent,setAgent]=useState('');
  const [arrange,setArrange]=useState<'recent'|'workspace'>('recent'),[workspace,setWorkspace]=useState('');
  const [preview,setPreview]=useState<{row:ImportRow;id:string;locator:string;home:string}|null>(null);
  const [active,setActive]=useState(0),[busy,setBusy]=useState<string|null>(null),[error,setError]=useState<string|null>(null);
  const [problems,setProblems]=useState<Record<string,string>>({});
  const generation=useRef(0),field=useRef<HTMLInputElement>(null),pending=useRef(false);
  const deliveries=useRef(new Map<string,string>());
  const source=home?sources[home]:undefined;
  const catalog=source?.catalog;
  const agents=useMemo(()=>catalog?importAgentChoices(catalog,source?.fleet??null):[],[catalog,source?.fleet]);
  const rows=useMemo(()=>importRows(catalog?.rows??[],agent,workspace,query),[catalog,agent,workspace,query]);
  const workspaces=useMemo(()=>importWorkspaces(rows),[rows]);
  const grouped=arrange==='workspace'&&!workspace;
  const virtual=useVirtualRows(rows,row=>importRowKey(home??'',row),64,{enabled:rows.length>70,retainedKey:rows[active]&&importRowKey(home??'',rows[active])});

  useEffect(()=>{
    let alive=true;
    setDevices([]);setHome(null);setSources({});setQuery('');setAgent('');setWorkspace('');setArrange('recent');setError(null);setReading(true);setBusy(null);pending.current=false;
    void fetchDevices().then(machines=>{
      if(alive)setDevices(machines.filter(machine=>machine.hosts&&!machine.sponsor).sort((a,b)=>Number(importMachineAway(a)!==null)-Number(importMachineAway(b)!==null)||Number(b.me)-Number(a.me)||a.shown.localeCompare(b.shown)));
    }).catch(error=>{if(alive)setError(why(error));}).finally(()=>{if(alive)setReading(false);});
    return()=>{alive=false;generation.current++;};
  },[]);

  const refresh=async(selected:string,only='',force=false)=>{
    const epoch=generation.current;
    setRefreshing(true);setProblems({});setError(null);
    try{
      const [catalog,fleetResult]=await Promise.all([readImportCatalog(selected),agentFleet(selected).then(value=>({value,error:null}),error=>({value:null,error:why(error)}))]);
      if(epoch!==generation.current)return;
      setSources(was=>({...was,[selected]:{catalog,fleet:fleetResult.value}}));setReading(false);
      if(fleetResult.error)setProblems(was=>({...was,inventory:fleetResult.error!}));
      const choices=importAgentChoices(catalog,fleetResult.value).filter(item=>(!only||item.agent===only)&&
        (force||item.at_ms===null||Date.now()-item.at_ms>60_000));
      let index=0;
      const worker=async()=>{
        while(epoch===generation.current&&index<choices.length){
          const item=choices[index++];
          try{
            const fresh=await refreshImportCatalog(selected,item.agent);
            if(epoch===generation.current)setSources(was=>({...was,[selected]:{catalog:fresh,fleet:fleetResult.value}}));
          }catch(error){
            if(epoch!==generation.current)return;
            setProblems(was=>({...was,[item.agent]:why(error)}));
            const failed=await readImportCatalog(selected).catch(()=>null);
            if(epoch===generation.current&&failed)setSources(was=>({...was,[selected]:{catalog:failed,fleet:fleetResult.value}}));
          }
        }
      };
      await Promise.all([worker(),worker()]);
    }catch(error){if(epoch===generation.current)setError(why(error));}
    finally{if(epoch===generation.current){setReading(false);setRefreshing(false);}}
  };
  useEffect(()=>{
    generation.current++;
    if(!home)return;
    setError(null);setProblems({});setReading(!sources[home]);
    void refresh(home);
    return()=>{generation.current++;};
    // A publication updates this source, not its request lifetime.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  },[home]);
  useEffect(()=>{
    if(!home)return;
    const updated=(event:Event)=>{
      const catalog=(event as CustomEvent<ImportCatalog>).detail;
      if(catalog?.home===home)setSources(was=>was[home]&&was[home].catalog.at_ms<=catalog.at_ms?{...was,[home]:{...was[home],catalog}}:was);
    };
    window.addEventListener('agent-catalog:updated',updated);
    return()=>window.removeEventListener('agent-catalog:updated',updated);
  },[home]);
  useEffect(()=>setActive(0),[query,agent,workspace,arrange,home]);
  useEffect(()=>{
    if(rows.length>70&&!grouped)virtual.virtualizer.scrollToIndex(active,{align:'auto'});
  },[active]);
  const pickMachine=(id:string)=>{setQuery('');setAgent('');setWorkspace('');setHome(id);};

  const showPreview=async(row:ImportRow)=>{
    if(pending.current||!home)return;
    pending.current=true;const epoch=generation.current;setBusy(importRowKey(home,row));setError(null);
    try{
      const reply=await sessionImport(home,{kind:'preview',agent:row.agent,native_id:row.native_id});
      if(reply.kind!=='previewed'||reply.home!==home)throw new Error(gui.import_source_changed);
      if(epoch===generation.current)setPreview({row,id:reply.id,locator:reply.locator,home});
    }catch(error){if(epoch===generation.current)setError(why(error));}
    finally{if(epoch===generation.current){pending.current=false;setBusy(null);}}
  };
  const choose=async(row:ImportRow,fork=false)=>{
    if(pending.current||!home)return;
    const sourceAgent=catalog?.agents.find(agent=>agent.agent===row.agent),action=fork?'fork':importAction(row,sourceAgent);
    if(action==='open'){onImported(row.existing_id!);return;}
    if(action==='unavailable'){setError(sourceAgent?.read===false?gui.import_read_unsupported:unavailable(row.reason));return;}
    pending.current=true;
    const epoch=generation.current,key=importRowKey(home,row),intent=fork?'fork':'import';
    setBusy(key);setError(null);
    try{
      let id:string;
      if(action==='observe'){
        const reply=await sessionImport(home,{kind:'observe',agent:row.agent,native_id:row.native_id});
        if(reply.kind!=='observed'||reply.home!==home)throw new Error(gui.import_source_changed);
        id=reply.id;
      }else{
        const deliveryKey=JSON.stringify([key,intent]);
        const token=deliveries.current.get(deliveryKey)??await claimImportIntent(home,row.agent,row.native_id,intent);
        deliveries.current.set(deliveryKey,token);
        if(epoch!==generation.current)return;
        const reply=await sessionImport(home,{kind:'apply',agent:row.agent,native_id:row.native_id,intent,token});
        if(reply.kind!=='imported'||reply.home!==home||reply.intent!==intent)throw new Error(gui.import_source_changed);
        id=reply.id;
        // Admission is already committed. A local retry-storage failure must
        // never conceal success or leave the user clicking a completed import.
        await settleImportIntent(home,row.agent,row.native_id,intent,token).then(()=>deliveries.current.delete(deliveryKey),()=>undefined);
      }
      if(epoch===generation.current)onImported(id);
    }catch(error){if(epoch===generation.current)setError(why(error));}
    finally{if(epoch===generation.current){pending.current=false;setBusy(null);}}
  };
  const renderRow=(row:ImportRow,index:number)=>{
    const sourceAgent=catalog?.agents.find(agent=>agent.agent===row.agent),action=importAction(row,sourceAgent);
    const Glyph=sessionMark('observe',row.agent),key=importRowKey(home!,row);
    const state=action==='unavailable'?gui.import_read_unsupported:row.existing_id?gui.import_existing:row.execution==='live'||row.reason==='running_elsewhere'?gui.import_external_readonly:
      action==='import'?gui.session_continue:row.execution==='ended'?gui.chat_readonly:gui.import_unknown_readonly;
    const note=action==='unavailable'?unavailable(row.reason):undefined;
    return <div key={key} className="flex min-w-0 items-center gap-in" data-import-entry>
      <ImportResult className="flex-1" data-import-row={key} data-import-agent={row.agent} data-import-intent={action}
        glyph={<Glyph className="size-5"/>} title={row.title||basename(row.cwd)||agentPresentation(row.agent).name}
        detailTitle={row.cwd} detail={<>{agentPresentation(row.agent).name} · {row.cwd||gui.import_directory_unknown}</>}
        command={row.updated_at&&Number.isFinite(Date.parse(row.updated_at))?ago(Date.parse(row.updated_at)):undefined}
        note={<><span data-import-access>{state}</span>{note&&<> · {note}</>}</>}
        active={query!==''&&index===active} busy={busy===key} disabled={busy!==null} onClick={()=>void choose(row)}/>
      <Button size="icon" variant="ghost" data-import-preview-open={key} aria-label={gui.import_preview} title={gui.import_preview} disabled={busy!==null} onClick={()=>void showPreview(row)}><IconEye/></Button>
      {row.intent==='fork'&&<Button size="sm" variant="ghost" data-import-fork={key} disabled={busy!==null} onClick={()=>void choose(row,true)}>{gui.import_fork}</Button>}
    </div>;
  };

  return <section data-import-page className="mx-auto flex h-full w-full min-h-0 min-w-0 max-w-measure flex-col gap-group px-page pt-pane pb-in">
      <header className="flex flex-none items-center gap-row">
        <Button size="icon" variant="glass" aria-label={gui.back} disabled={busy!==null} onClick={()=>preview?setPreview(null):workspace?setWorkspace(''):home?setHome(null):onCancel()}><IconBack/></Button>
        {preview&&<SessionFace face={devices.find(device=>device.id===preview.home)?.face??null} word={null} kind="observe" category={preview.row.agent} size="head"/>}
        <h1 className="min-w-0 flex-1 truncate text-body font-title" title={preview?.row.title}>{preview?.row.title||gui.import_title}</h1>
        {preview&&<Button data-import-preview-confirm variant="primary" disabled={busy!==null} onClick={()=>void choose(preview.row)}>{gui.import_sessions}</Button>}
      </header>
      <div className="relative min-h-0 min-w-0 flex-1">
      <div data-import-body inert={!!preview||undefined} aria-hidden={!!preview||undefined} style={{visibility:preview?'hidden':undefined}} className="flex h-full min-h-0 min-w-0 flex-col gap-row">
        {!home?<>
          <p className="text-callout text-muted-foreground">{gui.import_choose_machine}</p>
          <ScrollArea data-import-machine-list className="min-h-0 flex-1" viewportClassName="flex flex-col pb-nav-room" bar={0}>
            {reading?<RegionState state="loading-never"/>:devices.length===0?<ImportCalm sentence={gui.import_no_machines} mark={{'data-import-empty':''}}/>:
              devices.map(machine=><ImportResult key={machine.id} data-import-machine={machine.id}
                glyph={<MachineFace face={machine.face} system={machine.vitals?.vitals.system??null} size="row"/>}
                title={machine.shown} detail={importMachineAway(machine)??(machine.me?gui.machine_here:machine.name)}
                command={<IconChevronRight/>} disabled={!!importMachineAway(machine)} onClick={()=>pickMachine(machine.id)}/>)}
          </ScrollArea>
        </>:<div data-session-import-browser className="flex min-h-0 min-w-0 flex-1 flex-col gap-row">
          <div className="flex min-w-0 items-center gap-in">
            <div className="min-w-0 flex-1"><MachineField devices={devices} value={home} onPick={value=>pickMachine(devices.find(machine=>machine.id===value||machine.name===value)!.id)} disabled={busy!==null}/></div>
            <Button size="sm" disabled={refreshing||busy!==null} aria-busy={refreshing||undefined} onClick={()=>void refresh(home,agent,true)}>{refreshing?gui.import_refreshing:gui.import_refresh}</Button>
          </div>
          <div className="flex min-w-0 flex-wrap items-center justify-between gap-in">
            <PopupButton label={gui.new_session_agent} value={agent} onPick={value=>{setAgent(value);setWorkspace('');}} disabled={busy!==null}
              choices={[{value:'',label:gui.import_all_agents},...agents.map(agent=>({value:agent.agent,label:agentPresentation(agent.agent).name}))]}/>
            <SegmentedControl label={gui.import_arrangement} value={arrange} onChange={value=>{setArrange(value);setWorkspace('');}}
              options={[{key:'recent',label:gui.import_recent},{key:'workspace',label:gui.workspaces_tab}]}/>
          </div>
          <ImportSearch inputRef={field} label={gui.import_search} value={query} onChange={setQuery} onKeyDown={event=>{
            if(imeKey(event)||grouped)return;
            if(event.key==='ArrowDown'){event.preventDefault();setActive(index=>Math.max(0,Math.min(rows.length-1,index+1)));}
            else if(event.key==='ArrowUp'){event.preventDefault();setActive(index=>Math.max(0,index-1));}
            else if(event.key==='Enter'&&rows[active]){event.preventDefault();void choose(rows[active]);}
          }}/>
          {workspace&&<Button variant="ghost" className="justify-start min-w-0" data-import-workspace-back onClick={()=>setWorkspace('')}><IconBack/><span className="truncate" title={workspace}>{workspace}</span></Button>}
          <ScrollArea key={JSON.stringify([home,agent,arrange,workspace,query])} data-import-scroll className="min-h-0 flex-1" viewportClassName="flex flex-col pb-nav-room" bar={0}>
            <div data-import-rows className="flex min-w-0 flex-col">
              {reading&&!catalog?<RegionState state="loading-never"/>:rows.length===0?<ImportCalm sentence={error??(query?gui.no_matches:refreshing?gui.import_reading:gui.import_empty)} mark={{'data-import-empty':''}}/>:
                grouped?workspaces.map(group=><ImportResult key={group.cwd} data-import-workspace={group.cwd} glyph={<IconFiles/>}
                  title={basename(group.cwd)||group.cwd||gui.import_directory_unknown} detail={group.cwd} command={gui.import_session_count(group.rows.length)}
                  onClick={()=>setWorkspace(group.cwd)}/>):rows.length>70?<VirtualRows items={rows} rows={virtual}>{renderRow}</VirtualRows>:rows.map(renderRow)}
            </div>
          </ScrollArea>
          {(Object.keys(problems).length>0||agents.some(item=>item.status==='cannot'||item.status==='failed'))&&<details data-import-problems className="text-callout text-muted-foreground">
            <summary>{gui.import_discovery_status}</summary>
            {Object.entries(problems).map(([agent,reason])=><p key={agent}>{agent==='inventory'?gui.new_session_agent:agentPresentation(agent).name} · {reason}</p>)}
            {agents.filter(item=>!problems[item.agent]&&(item.status==='cannot'||item.status==='failed')).map(item=><p key={item.agent}>{agentPresentation(item.agent).name} · {item.reason??gui.new_session_seen_cannot}</p>)}
          </details>}
        </div>}
        {busy&&<p data-import-opening role="status" className="text-callout text-muted-foreground">{gui.import_opening}</p>}
        {error&&<div data-import-error role="alert" className="text-callout text-destructive">{error}</div>}
      </div>
      {preview&&<div data-import-preview className="absolute inset-0 flex min-h-0 min-w-0 flex-col">
        <p className="flex-none text-caption text-muted-foreground">{gui.import_preview_note}</p>
        <SessionLinkScope row={{id:preview.id,home:preview.home,place:preview.row.cwd}}><ObservedSession key={preview.id} preview row={{id:preview.id,home:preview.home,content_locator:preview.locator,category:preview.row.agent,kind:'observe',word:null,can_control:false}}/></SessionLinkScope>
        {busy&&<p role="status" className="text-callout text-muted-foreground">{gui.import_opening}</p>}
        {error&&<p role="alert" className="text-callout text-destructive">{error}</p>}
      </div>}
      </div>
  </section>;
}
