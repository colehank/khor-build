import {useFocusedPage} from "@/lib/focused-page";
import {ScrollArea} from '@/components/ScrollArea';
import {AcpAgentSetup,EMPTY_ENVIRONMENT,type SessionEnvironment} from "@/views/AcpAgentSetup";
import {agentPresentation,conversationLaunchAgents,conversationRecents} from '@/lib/acp-session';
import {managePi} from "@/lib/pi-accounts";
import {KhorSessionSetup, type KhorModelSelection} from '@/views/KhorSessionSetup';
// New session: the target, its current directory, and what to run. The same
// sidebar configures it; only a successful creation opens a content tab.
import { useCallback,useEffect,useMemo,useRef,useState } from 'react';
import {useCommittedCallback} from '@/hooks/use-committed-callback';
import {SessionCreationHeader,SessionDirectoryField,SessionMachineField,SessionNameField} from '@/views/NewSessionFields';
import { agentAsk, agentFleet, fetchLs, makeDir, agents as fetchAgents, agentsKnown, agentsKnownTaken, fetchDevices, launchPresets, saveLaunchPreset, deleteLaunchPreset, openShell, openSession, khorAgent, registerKnownAgent, type AgentFleet, type AgentRow, type DeviceRow, type KnownAgent, type LaunchPreset } from '@/api';
import {ListPane} from '@/components/ListPane';
import {SideSeat} from '@/components/SideHead';
import type {PaneWidth} from '@/hooks/use-list-width';
import { settledPath } from '@/components/PathField';
import { sessionKind } from '@/components/SessionFace';
import { Button } from '@/components/ui/button';
import { ChoiceField, type ChoiceOption } from '@/components/ui/choice-field';
import { Input } from '@/components/ui/input';
import { FormGrid, FormLabel } from '@/components/ui/form-grid';
import { Dialog, DialogContent, TaskOverlay, TaskActions, DialogBody, DialogTitle, DialogFooter } from '@/components/ui/dialog';
import { IconClose, IconSearch, IconGear, IconPencil, IconPlus } from '@/components/icons';
import { gui,speaking } from '@/gen/catalog';
import { dropHandOff, peekHandOff } from '@/lib/composer-handoff';
import {launchId, preferredLaunch, readNewSessionChoices, recentLaunchChoices, rememberNewSessionChoice, supportsConversation, windowsShells, type SessionLaunch as Launch} from '@/lib/new-session-choices';
import { useHereHosts } from '@/lib/here';
import { useSetting } from '@/settings';
import {inspectSessionDirectory,ensureSessionDirectory,type SessionDirectory} from '@/lib/session-directory';
import {connectionWord} from '@/words';
type LaunchOption = ChoiceOption & {
  launch: Launch;
};
const creationTarget = (devices: DeviceRow[], machine: string) => devices.find(d => d.name === machine || d.id === machine) ?? (machine === '' ? devices.find(d => d.me && d.hosts) ?? devices.find(d => d.hosts && d.sponsor === null) ?? devices.find(d => d.me) : undefined);

/** The installed agents, in the order the roster prefers them — which is
    the shipped table's order, builtin roads first. `preferredLaunch` reads
    this and nothing else, so the choice is testable without a machine. */
const readyAgents = (fleet: AgentFleet | null): {id: string; road: string | null;program?:string|null}[] =>
  (fleet?.agents ?? []).filter(agent => agent.program).map(agent => ({id: agent.id, road: agent.road,program:agent.program}));

const kindIcon = (kind: string, agent: string | null) => sessionKind(kind, agent).glyph('size-kind-mark');
const directoryIcon=<IconSearch/>;
function returnedSession(value: unknown): string {
  const session = (value as {session?: unknown} | null)?.session;
  if (typeof session !== 'string' || !session) throw new Error(gui.new_session_create_missing);
  return session;
}
async function createSession({launch, target, cwd, title, token, environment, selection}: {
  launch: Launch; target: DeviceRow; cwd: string; title: string; token: string;
  environment: SessionEnvironment; selection: Pick<KhorModelSelection, 'account' | 'model'> | null;
}): Promise<string> {
  if (launch.kind === 'khor') return returnedSession((await khorAgent('create', target.id, {token, title, cwd, selection})).data);
  if (launch.kind === 'shell') return openShell(target.name, cwd, launch.argv?'':launch.command, title, token, launch.shell,launch.argv);
  if (environment.mcpServers.length || environment.additionalDirectories.length)
    return returnedSession(await managePi(target.name, {operation: 'acp_open', agent: launch.agent, cwd, title, environment, token}));
  return openSession(cwd, title, 'chat', launch.agent, target.name, token);
}
export function NewSessionPage({
  onCancel,
  onOpened,
  machine: picked = '',
  dir: at = '',
  sidebar,
}: {
  onCancel: () => void;
  onOpened: (id: string) => void;
  machine?: string;
  dir?: string;
  sidebar?:{pane:PaneWidth|null;narrow:boolean};
}) {
  useFocusedPage();
  const here = useHereHosts(),
    wantsTerm = useSetting('session-form') === 'term';
  const [preferences, setPreferences] = useState(readNewSessionChoices);
  const [devices, setDevices] = useState<DeviceRow[]>([]),
    [machine, setMachine] = useState(picked || preferences.machine),
    [paths, setPaths] = useState<Record<string, string>>({});
  const [known, setKnown] = useState<AgentRow[]>([]),
    [presets, setPresets] = useState<LaunchPreset[]>([]);
  /** Installed agents from the roster — the ACP registry does not list all
      of them (DeepSeek Harness has never been a registry entry). */
  const [installed, setInstalled] = useState<{id: string; name: string; road: string | null; program:string;registry:string|null}[]>([]);
  const [launchesLoaded, setLaunchesLoaded] = useState(false);
  const [launch, setLaunch] = useState<Launch>(() => preferredLaunch(wantsTerm, []));
  const [name, setName] = useState('');
  const [contextValid,setContextValid]=useState(true);
  const [environment,setEnvironment]=useState<SessionEnvironment>(EMPTY_ENVIRONMENT);
  const [khorSelection, setKhorSelection] = useState<KhorModelSelection | null>(null);
  const [pending, setPending] = useState(false),
    [opening, setOpening] = useState(false),
    [error, setError] = useState<string | null>(null);
  const [manage, setManage] = useState(false),
    [edit, setEdit] = useState<LaunchPreset | null>(null),
    [saving, setSaving] = useState(false),
    [editError, setEditError] = useState<string | null>(null);
  const editStart=useRef("");
  const beginEdit=(value:LaunchPreset)=>{editStart.current=JSON.stringify(value);setEdit(value);};
  const [removing, setRemoving] = useState<LaunchPreset | null>(null);
  const [snapshot, setSnapshot] = useState<KnownAgent[] | null>(null),
    [taken, setTaken] = useState<[string, number, number] | null>(null),
    [browsing, setBrowsing] = useState(false),
    [query, setQuery] = useState(''),
    [attaching, setAttaching] = useState<string | null>(null);
  const [handed, setHanded] = useState<string | null>(peekHandOff);
  const contextMachine = useRef<string | null>(null),
    startedAgent = useRef(false),
    generation = useRef(0),
    launchTouched = useRef(false),
    roster = useRef<{id: string; road: string | null;program?:string|null}[]>([]),
    creation = useRef<{key: string; token: string} | null>(null);
  const why = (e: unknown) => setError(String(e instanceof Error ? e.message : e));
  // Inventory may replace an untouched fallback, but not the form a person
  // is already editing. A machine change starts its own discovery below.
  const keepLaunchIntent = useCallback(() => {launchTouched.current=true;},[]);
  useEffect(() => {
    let live = true;
    generation.current++;
    launchTouched.current=false;
    const inventoryEpoch=generation.current;
    creation.current = null;
    const restored = readNewSessionChoices();
    setPreferences(restored);
    setDevices([]);
    setInstalled([]);
    setLaunchesLoaded(false);
    setMachine(picked || restored.machine);
    setPaths({});
    setName('');
    setEnvironment(EMPTY_ENVIRONMENT);
    setContextValid(true);
    contextMachine.current = null;
    setOpening(false);
    setError(null);
    setHanded(peekHandOff());
    startedAgent.current = false;
    // **The default follows what this machine has**, so the roster is
    // asked for in the same breath as the machine list: a wizard that
    // opened on an agent nobody installed offers a button whose only
    // outcome is a failure the person cannot act on (issue: the default
    // was `claude`, absent here, so "new conversation" opened nothing).
    void fetchDevices().then(async rows => {
      const target = creationTarget(rows, picked || restored.machine);
      if(!live||inventoryEpoch!==generation.current)return;
      contextMachine.current=target?.id??null;
      setDevices(rows);
      if(!launchTouched.current)setLaunch(target&&restored.machines[target.id]?.launch||preferredLaunch(wantsTerm,[]));
      const fleet=target?await agentFleet(target.id).catch(()=>null):null;
      if(!live||inventoryEpoch!==generation.current)return;
      roster.current=readyAgents(fleet);
      setInstalled((fleet?.agents??[]).flatMap(agent=>agent.program?[{id:agent.id,name:agent.name,road:agent.road,program:agent.program,registry:agent.registry}]:[]));
      if(!launchTouched.current)setLaunch(target && restored.machines[target.id]?.launch || preferredLaunch(wantsTerm, roster.current));
    }, e => {
      if (live) why(e);
    });
    void Promise.allSettled([fetchAgents(), launchPresets()]).then(([agents, presets]) => {
      if (!live) return;
      if (agents.status === 'fulfilled') setKnown(agents.value); else why(agents.reason);
      if (presets.status === 'fulfilled') setPresets(presets.value); else why(presets.reason);
      setLaunchesLoaded(true);
    });
    return () => {
      live = false;
      generation.current++;
      creation.current = null;
    };
  }, [picked, at]);
  const target = creationTarget(devices, machine);
  const channel = target?.name || '';
  const machineId = target?.id ?? '';
  const dir = paths[machineId] ?? (machineId === contextMachine.current && at ? at : preferences.machines[machineId]?.dir ?? '');
  const [directory,setDirectory]=useState<{key:string;facts:SessionDirectory}|null>(null);
  const directoryKey=JSON.stringify([machineId,dir]);
  useEffect(()=>{
    if(!target?.hosts||!settledPath(dir))return;
    let live=true;
    const key=directoryKey;
    const wait=window.setTimeout(()=>{
      void inspectSessionDirectory(dir,{list:path=>fetchLs(channel,path),mkdir:path=>makeDir(channel,path)},()=>live).then(facts=>{
        if(live)setDirectory({key,facts});
      }).catch(()=>{});
    },250);
    return()=>{live=false;window.clearTimeout(wait);};
  },[directoryKey,target?.hosts,channel]);
  const directoryFacts=directory?.key===directoryKey?directory.facts:null;
  const agents = conversationLaunchAgents(known,installed.filter(agent=>supportsConversation(agent.road)),launch.kind==='agent'?launch.agent:undefined);
  const allChoices: LaunchOption[] = [{id:'khor',label:'khor',icon:kindIcon('gui','khor'),launch:{kind:'khor'}}, {
    id: 'shell',
    label: 'Shell',
    icon: kindIcon('shell', null),
    launch: {
      kind: 'shell',
      command: ''
    }
  }, ...windowsShells(target?.vitals?.vitals.system).map(({shell, label, terms}) => ({
    id: launchId({kind: 'shell', command: '', shell}),
    label,
    terms,
    icon: kindIcon('shell', null),
    launch: {kind: 'shell' as const, command: '', shell},
  })), ...['claude', 'codex'].filter(id=>installed.some(agent=>agent.id===id)).map(name => ({
    id: 'term:' + name,
    label: name === 'claude' ? 'Claude' : 'Codex',
    terms: name,
    aside: name,
    icon: kindIcon('tui', name),
    launch: {
      kind: 'shell' as const,
      command: name,
      ...(installed.find(agent=>agent.id===name)?.program?{argv:[installed.find(agent=>agent.id===name)!.program]}:{})
    }
  })), ...agents.map(name => ({
    id: 'agent:' + name,
    label: agentPresentation(name).name,
    aside: agents.some(other=>other!==name&&agentPresentation(other).name===agentPresentation(name).name)?name:undefined,
    terms: name,
    icon: kindIcon('agent', name),
    launch: {
      kind: 'agent' as const,
      agent: name
    }
  })), ...installed
    // **Installed tools the ACP registry does not list.** DeepSeek Harness
    // is on this machine and has never been a registry entry, so it was
    // missing from the one place a person picks what to start. Its own
    // road is the terminal floor (a TUI), so that is the form offered —
    // the honest one, not a 对话 that nothing would answer.
    .filter(a => !['claude','codex'].includes(a.id))
    .map(a => ({
      id: 'term:' + a.id,
      label: a.name,
      terms: a.id,
      aside: a.name,
      icon: kindIcon('tui', a.id),
      launch: {
        kind: 'shell' as const,
        command:a.id,argv:[a.program]
      }
    })), ...presets.map(p => ({
    id: 'custom:' + p.id,
    label: p.name,
    terms: p.command,
    aside: p.command,
    icon: kindIcon('shell', null),
    launch: {
      kind: 'shell' as const,
      command: p.command,
      preset: p.id
    }
  }))];
  const choices = recentLaunchChoices(allChoices, conversationRecents(preferences.machines[machineId]?.recent ?? [],agents));
  const terminal=launch.kind==='shell';
  const visibleChoices=sidebar?choices.filter(choice=>(choice.launch.kind==='shell')===terminal):choices;
  const selected = visibleChoices.find(c => c.id === launchId(launch));
  const launchReady = !!selected && !(launch.kind === 'shell' && launch.preset && (selected.launch.kind !== 'shell' || selected.launch.command !== launch.command));
  const command = launch.kind === 'shell' ? launch.command : '';
  const explicitShell = launch.kind === 'shell' && (launch.shell !== undefined||launch.argv!==undefined);
  const contextReady = launch.kind === 'khor' ? khorSelection?.home === target?.id && !!khorSelection : launch.kind !== 'agent' || contextValid;
  const remember = (id: string, change: Parameters<typeof rememberNewSessionChoice>[2] = {}) => {
    const next = rememberNewSessionChoice(preferences, id, change);
    setPreferences(next);
    return next;
  };
  const pickMachine = (name: string) => {
    const target = creationTarget(devices, name);
    if (!target) return;
    const next = remember(target.id);
    setMachine(target.id);
    setInstalled([]);
    launchTouched.current=false;
    setLaunch(next.machines[target.id]?.launch??preferredLaunch(wantsTerm,[]));
    const epoch=++generation.current;
    void agentFleet(target.id).then(fleet=>{
      if(epoch!==generation.current)return;
      roster.current=readyAgents(fleet);
      setInstalled(fleet.agents.flatMap(agent=>agent.program?[{id:agent.id,name:agent.name,road:agent.road,program:agent.program,registry:agent.registry}]:[]));
      if(!launchTouched.current&&!next.machines[target.id]?.launch)setLaunch(preferredLaunch(wantsTerm,roster.current));
    },error=>{if(epoch===generation.current)why(error);});
    setEnvironment(EMPTY_ENVIRONMENT); setContextValid(true);
  };
  const pickLaunch = (launch: Launch, used = true) => {
    launchTouched.current=true;
    setLaunch(launch);
    if (machineId) remember(machineId, {launch, used});
    setEnvironment(EMPTY_ENVIRONMENT); setContextValid(true);
  };
  const create = () => {
    if (opening || pending || !target?.hosts || !launchReady || !contextReady) return;
    // Remember the choice, but resolve an installed program from this target's
    // current inventory. An upgrade may have moved its executable since use.
    const runLaunch = launch.kind === 'shell' && selected?.launch.kind === 'shell' && selected.launch.argv ? selected.launch : launch;
    const cwd = settledPath(dir);
    if (!cwd) {
      setError(gui.need_path);
      return;
    }
    const title = name.trim() || (launch.kind === 'shell' && launch.preset ? presets.find(p => p.id === launch.preset)?.name || '' : '');
    const selection = launch.kind === 'khor' && khorSelection ? {account: khorSelection.account, model: khorSelection.model} : null;
    const key = JSON.stringify([channel, cwd, runLaunch, title,environment,selection]);
    if (creation.current?.key !== key) creation.current = {key, token: crypto.randomUUID()};
    const {token} = creation.current;
    const version = generation.current;
    const ownsRequest = () => generation.current === version && creation.current?.token === token;
    setOpening(true);
    setError(null);
    ensureSessionDirectory(cwd,{list:path=>fetchLs(channel,path),mkdir:path=>makeDir(channel,path)},ownsRequest)
      .then(resolved=>{if(!ownsRequest())throw new DOMException('Cancelled','AbortError');return createSession({launch:runLaunch,target,cwd:resolved,title,token,environment,selection});}).then(id => {
      if (!ownsRequest()) return;
      creation.current = null;
      remember(target.id, {dir: cwd, launch:runLaunch});
      startedAgent.current = launch.kind === 'agent';
      onOpened(id);
    }).catch(error => {
      if (ownsRequest()) why(error);
    }).finally(() => {
      if (generation.current === version && (!creation.current || creation.current.token === token)) setOpening(false);
    });
  };
  const cancel = () => {
    generation.current++;
    creation.current = null;
    if (!startedAgent.current) dropHandOff();
    onCancel();
  };
  const add = () => {
    setEditError(null);
    beginEdit({
      id: crypto.randomUUID(),
      name: '',
      command
    });
  };
  const save = () => {
    if (!edit || saving) return;
    setSaving(true);
    setEditError(null);
    saveLaunchPreset(edit).then(rows => {
      setPresets(rows);
      pickLaunch({
        kind: 'shell',
        command: edit.command,
        preset: edit.id
      });
      setEdit(null);
    }).catch(e => setEditError(String(e instanceof Error ? e.message : e))).finally(() => setSaving(false));
  };
  const remove = () => {
    if (!removing || saving) return;
    setSaving(true);
    deleteLaunchPreset(removing.id).then(rows => {
      setPresets(rows);
      setRemoving(null);
    }).catch(e => setEditError(String(e instanceof Error ? e.message : e))).finally(() => setSaving(false));
  };
  const browse = () => {
    setError(null);
    setBrowsing(true);
    if (snapshot) return;
    Promise.all([agentsKnown(), agentsKnownTaken()]).then(([rows, when]) => {
      setSnapshot(rows);
      setTaken(when);
    }).catch(why);
  };
  const attach = (id: string) => {
    if (attaching) return;
    setAttaching(id);
    setError(null);
    registerKnownAgent(id).then(fetchAgents).then(rows => {
      setKnown(rows);
      pickLaunch({
        kind: 'agent',
        agent: id
      });
      setBrowsing(false);
      setManage(false);
      if (here) agentAsk(id).catch(() => {});
    }).catch(why).finally(() => setAttaching(null));
  };
  const submit=useCommittedCallback(create),cancelForm=useCommittedCallback(cancel),chooseMachine=useCommittedCallback(pickMachine);
  const changeDirectory=useCommittedCallback((value:string)=>{setPaths(was=>({...was,[machineId]:value}));remember(machineId,{dir:value});});
  const chooseForm=useCommittedCallback((form:'terminal'|'gui')=>{const next=preferredLaunch(form==='terminal',roster.current);pickLaunch(form==='gui'&&next.kind==='shell'?{kind:'khor'}:next);});
  const sidebarMachines=useMemo(()=>devices.filter(device=>device.sponsor===null&&device.hosts),[devices]);
  const pageMachines=useMemo(()=>devices.filter(device=>device.sponsor===null),[devices]);
  const directoryField=<SessionDirectoryField key={channel} language={speaking()} data-new-session-dir aria-label={gui.new_session_dir} machine={channel} value={dir} icon={sidebar?directoryIcon:undefined}
    menuLayout={sidebar?'overlay':'adaptive'} disabled={opening||!target} onValueChange={changeDirectory} onSubmit={submit}/>;
  const directoryNote=<>
    {directoryFacts?.state==='missing'&&<p data-new-session-directory-missing className="text-callout text-muted-foreground">{gui.new_session_directory_create}</p>}
    {directoryFacts?.state==='unavailable'&&<p data-new-session-directory-error role="status" className="text-callout text-muted-foreground">{String(directoryFacts.error instanceof Error?directoryFacts.error.message:directoryFacts.error)}</p>}
  </>;
  const startup=<div data-new-session-launch data-kind={launch.kind} data-selected={selected?.id} data-installed-agents={installed.length} className="min-w-0 flex-1">
    <ChoiceField label={gui.launch_method} value={launch.kind==='shell'?(explicitShell?selected?.label||launch.shell||'':command):selected?.label||(launch.kind==='agent'?launch.agent:'khor')}
      selected={selected?.id} options={visibleChoices} disabled={opening||!target} multiline={!sidebar} leadingIcon={selected?.icon} placeholder={gui.launch_shell_hint}
      onPendingChange={setPending} onInput={explicitShell||sidebar&&!terminal?undefined:text=>pickLaunch({kind:'shell',command:text},false)}
      onPick={id=>{const choice=visibleChoices.find(choice=>choice.id===id);if(choice)pickLaunch(choice.launch);}} onSubmit={create}
      actions={terminal?[...(command.trim()?[{id:'save-command',label:gui.launch_add,icon:<IconPlus/>,run:add}]:[]),{id:'manage',label:gui.launch_manage,icon:<IconGear/>,run:()=>setManage(true)}]:[]}/>
  </div>;
  const nameField=<SessionNameField value={name} disabled={opening} placeholder={gui.new_session_name_hint} onValueChange={setName} onSubmit={submit}/>;
  const createButton=<Button variant="primary" size="auto" data-new-session-create disabled={opening||pending||!target?.hosts||!launchReady||!contextReady||!dir.trim()}
    loading={opening} onMouseDown={event=>event.preventDefault()} onClick={create}>{gui.create}</Button>;
  const context=<>
    {launch.kind==='khor'&&target?.hosts&&<FormGrid stacked={!!sidebar} data-new-khor-setup><KhorSessionSetup key={target.id} machine={target.id} disabled={opening} onChange={setKhorSelection}/></FormGrid>}
    {handed&&launch.kind==='agent'&&<p data-new-session-handed className="min-w-0 truncate text-callout text-muted-foreground" title={handed}>{gui.new_session_handed} · {handed}</p>}
    {launch.kind==='agent'&&launchReady&&<AcpAgentSetup key={`${channel}:${launch.agent}`} agent={launch.agent} machine={channel} environment={environment} onEnvironment={setEnvironment} onValid={setContextValid}/>}
    {devices.length>0&&(!target||!target.hosts||launchesLoaded&&!launchReady)&&<p data-new-session-unavailable role="status" className="text-callout text-secondary-foreground">{!target?gui.new_session_machine_missing:!target.hosts?gui.new_session_host_required:gui.new_session_launch_missing}</p>}
    {error&&<p data-new-session-error role="alert" className="text-callout text-destructive">{error}</p>}
  </>;
  const machineField=<div data-new-session-machines data-machine={channel}><SessionMachineField language={speaking()} reading={sidebarMachines.map(connectionWord).join('\0')} devices={sidebarMachines} value={channel||machine} disabled={opening} onPick={chooseMachine} onPendingChange={setPending}/></div>;
  const header=<SideSeat><SessionCreationHeader terminal={terminal} opening={opening} title={gui.new_session} backLabel={gui.back} kindLabel={gui.new_session_kind} terminalLabel={gui.view_terminal} chatLabel={gui.view_chat}
    onCancel={cancelForm} onFormChange={chooseForm} onIntent={keepLaunchIntent}/></SideSeat>;
  return <>
  {sidebar?<ListPane mark="data-new-session-sidebar" name={gui.new_session} pane={sidebar.pane} narrow={sidebar.narrow} seat="side" head={header} seam={{'data-list-seam':''}}>
    <div data-new-session-form onPointerDownCapture={keepLaunchIntent} onFocusCapture={keepLaunchIntent} className="flex min-w-0 flex-col gap-group px-group pt-in pb-nav-room">
      <div className="flex min-w-0 flex-col gap-in"><span className="text-callout text-muted-foreground">{gui.new_session_machine}</span>{machineField}</div>
      <div className="flex min-w-0 flex-col gap-in"><span className="text-callout text-muted-foreground">{gui.new_session_dir}</span>{directoryField}{directoryNote}</div>
      <div className="flex min-w-0 flex-col gap-in"><span className="text-callout text-muted-foreground">{gui.launch_method}</span>{startup}</div>
      <label htmlFor="new-session-name" className="flex min-w-0 flex-col gap-in"><span className="text-callout text-muted-foreground">{gui.new_session_name}</span>{nameField}</label>
      {context}
      <div className="flex justify-end">{createButton}</div>
    </div>
  </ListPane>:<ScrollArea data-new-session-page viewportClassName="h-full min-h-0" className="h-full min-h-0 min-w-0 flex-1" bar="var(--band-h)">
    <div className="mx-auto flex w-full max-w-measure flex-col gap-group px-page pt-pane pb-nav-room"><FormGrid data-new-session-form onPointerDownCapture={keepLaunchIntent} onFocusCapture={keepLaunchIntent}>
      <FormLabel>{gui.new_session_machine}</FormLabel><div data-new-session-machines data-machine={channel}><SessionMachineField language={speaking()} reading={pageMachines.map(connectionWord).join('\0')} devices={pageMachines} value={channel||machine} disabled={opening} onPick={chooseMachine} onPendingChange={setPending}/></div>
      <FormLabel>{gui.new_session_dir}</FormLabel><div className="min-w-0">{directoryField}{directoryNote}</div>
      <FormLabel>{gui.launch_method}</FormLabel>{startup}
      <FormLabel htmlFor="new-session-name">{gui.new_session_name}</FormLabel>{nameField}
    </FormGrid>{context}<div className="flex justify-end gap-in"><Button data-new-tab-cancel onClick={cancel}>{gui.delete_keep}</Button>{createButton}</div></div>
  </ScrollArea>}

  <Dialog open={!!edit} onOpenChange={on => {
      if (!on && !saving) setEdit(null);
    }}><TaskOverlay purpose="edit" scrollable><DialogTitle>{presets.some(p => p.id === edit?.id) ? gui.launch_edit_title : gui.launch_add_title}</DialogTitle><DialogBody><FormGrid>
   <FormLabel htmlFor="launch-preset-name">{gui.new_session_name}</FormLabel><Input id="launch-preset-name" autoFocus value={edit?.name || ''} onChange={e => setEdit(was => was && {
            ...was,
            name: e.target.value
          })} />
   <FormLabel htmlFor="launch-preset-command">{gui.launch_command}</FormLabel><textarea id="launch-preset-command" aria-label={gui.launch_command} className="min-h-[calc(4*var(--ctl-md))] w-full resize-y rounded-sm bg-fill p-in font-mono text-body text-foreground focus-visible:outline-2 focus-visible:outline-ring" value={edit?.command || ''} onChange={e => setEdit(was => was && {
            ...was,
            command: e.target.value
          })} />
  </FormGrid>{editError && <p role="alert" className="text-callout text-destructive">{editError}</p>}</DialogBody><TaskActions busy={saving} dirty={JSON.stringify(edit) !== editStart.current} back={manage ? <Button onClick={() => setEdit(null)}>{gui.back}</Button> : undefined} cancel={!manage ? <Button disabled={saving} onClick={() => setEdit(null)}>{gui.delete_keep}</Button> : undefined} primary={<Button variant="primary" disabled={saving} onClick={save}>{gui.watch_save}</Button>}/></TaskOverlay></Dialog>
  <Dialog open={manage && !browsing && !edit} onOpenChange={setManage}>
    <TaskOverlay purpose="selection" scrollable data-launch-manage>
      <DialogTitle>{gui.launch_method}</DialogTitle>
      <DialogBody><MenuRows choices={allChoices} presets={presets} onEdit={p => {
        setEditError(null);
        beginEdit({...p});
      }} onRemove={p => {
        setEditError(null);
        setRemoving(p);
      }}/></DialogBody>
      <TaskActions close={<Button data-footer-trailing onClick={() => setManage(false)}>{gui.close}</Button>} tools={<><Button onClick={add}><IconPlus className="size-kind-mark"/>{gui.launch_add_title}</Button><Button variant="ghost" onClick={browse}>{gui.launch_attach_agent}</Button></>}/>
    </TaskOverlay>
  </Dialog>
  <Dialog open={manage && browsing} onOpenChange={on => {if(!on)setBrowsing(false)}}>
    <TaskOverlay purpose="selection" scrollable data-launch-catalog>
      <DialogTitle>{gui.launch_attach_agent}</DialogTitle>
      <Input aria-label={gui.new_session_search} placeholder={gui.new_session_search} value={query} onChange={e => setQuery(e.target.value)}/>
      <span className="text-caption text-muted-foreground">{taken ? gui.new_session_registry_taken(taken[0], taken[1]) : gui.new_session_registry}</span>
      <DialogBody data-launch-catalog-rows>
        {(snapshot || []).filter(k => `${k.id} ${k.name} ${k.about}`.toLowerCase().includes(query.toLowerCase())).map(k => <div key={k.id} className="flex min-w-0 flex-none items-center gap-in py-in">
          <div className="min-w-0 flex-1"><div className="truncate text-body">{agentPresentation(k.name).name}</div><div className="truncate text-caption text-muted-foreground">{k.argv || k.about}</div></div>
          {known.some(a => a.name === k.id) ? <span className="text-caption text-muted-foreground">{gui.new_session_attached}</span> : k.argv === null ? <span className="text-caption text-muted-foreground">{gui.new_session_byhand}</span> : <Button size="sm" disabled={attaching !== null} onClick={() => attach(k.id)}>{gui.new_session_attach}</Button>}
        </div>)}
        {snapshot && !snapshot.some(k=>`${k.id} ${k.name} ${k.about}`.toLowerCase().includes(query.toLowerCase())) && <p className="text-callout text-muted-foreground">{gui.no_matches}</p>}
      </DialogBody>
      {error && <p role="alert" className="text-callout text-destructive">{error}</p>}
      <TaskActions busy={attaching !== null} back={<Button onClick={()=>setBrowsing(false)}>{gui.back}</Button>}/>
    </TaskOverlay>
  </Dialog>
  <Dialog open={!!removing} onOpenChange={on => !on && setRemoving(null)}><DialogContent><DialogTitle>{gui.launch_remove}</DialogTitle><p className="text-body">{removing?.name}</p>{editError && <p role="alert" className="text-callout text-destructive">{editError}</p>}<DialogFooter><Button disabled={saving} onClick={() => setRemoving(null)}>{gui.delete_keep}</Button><Button disabled={saving} onClick={remove}>{gui.delete}</Button></DialogFooter></DialogContent></Dialog>
 </>;
}
function MenuRows({
  choices,
  presets,
  onEdit,
  onRemove
}: {
  choices: LaunchOption[];
  presets: LaunchPreset[];
  onEdit: (p: LaunchPreset) => void;
  onRemove: (p: LaunchPreset) => void;
}) {
  return <div>{choices.map(c => {
      const preset = presets.find(p => 'custom:' + p.id === c.id);
      return <div key={c.id} className="flex min-w-0 items-center gap-row border-b py-in last:border-0"><span className="choice-row-icon">{c.icon}</span><div className="min-w-0 flex-1"><div className="truncate text-body">{c.label}</div><div className="truncate text-caption text-muted-foreground">{c.aside || (preset ? gui.launch_command : gui.launch_built_in)}</div></div>{preset && <><Button variant="ghost" aria-label={gui.accounts_edit + ' ' + preset.name} onClick={() => onEdit(preset)}><IconPencil className="size-kind-mark" /></Button><Button variant="ghost" aria-label={gui.delete + ' ' + preset.name} onClick={() => onRemove(preset)}><IconClose className="size-kind-mark" /></Button></>}</div>;
    })}</div>;
}
