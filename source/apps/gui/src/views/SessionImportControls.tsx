import {memo} from 'react';
import type {DeviceRow} from '@/api';
import type {importAgentChoices} from '@/lib/session-import';
import {importMachineAway} from '@/components/ImportPicker';
import {MachineFace} from '@/components/SessionFace';
import {sessionMark} from '@/components/BrandIcons';
import {GlassCircle} from '@/components/Glass';
import {Button} from '@/components/ui/button';
import {PopupButton} from '@/components/ui/popup-button';
import {ActionMenu} from '@/components/ui/action-menu';
import {SearchField} from '@/components/ui/input';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {IconBack,IconClose,IconFiles,IconHistory,IconSearch,IconReload,IconChevronDown} from '@/components/icons';
import {agentPresentation} from '@/lib/acp-session';
import {gui} from '@/gen/catalog';

type Localized={language:string};
// Catalog getters are not context: language remains an explicit memo input.
// No custom equality ignores callbacks, machine facts, source facts or counts.
export function ImportBack({disabled,onCancel}:{disabled:boolean;onCancel:()=>void}&Localized){
 return <GlassCircle disabled={disabled} onClick={onCancel} aria-label={gui.back}><IconBack/></GlassCircle>;
}
export const ImportBackControl=memo(ImportBack);

export function ImportMachines({machines,home,disabled,onPick}:{machines:DeviceRow[];home:string;disabled:boolean;onPick:(id:string)=>void}&Localized){
 return <PopupButton look="glass" className="max-w-full" label={gui.devices_tab} value={home} disabled={disabled}
  mark={{'data-import-machines':true}} onPick={onPick}
  choices={machines.map(machine=>({value:machine.id,label:machine.shown,preview:<MachineFace face={machine.face} system={machine.vitals?.vitals.system??null} size="tab"/>,
   note:importMachineAway(machine)?gui.import_status_offline:machine.me?gui.machine_here:undefined,mark:{'data-import-machine':machine.id}}))}/>;
}
export const ImportMachineControl=memo(ImportMachines);

export function ImportAgents({agents,agent,identified,refreshing,disabled,onPick}:{
 agents:ReturnType<typeof importAgentChoices>;agent:string;identified:number|null;refreshing:boolean;disabled:boolean;onPick:(agent:string)=>void;
}&Localized){
 return <ActionMenu label={gui.agent_recognition} trigger={<Button data-import-detect variant="glass" size="auto" className="min-w-0 w-full" loading={refreshing} disabled={disabled}>
  <span className="min-w-0 flex-1 truncate text-left">{agent?agentPresentation(agent).name:gui.import_all_agents}</span><IconChevronDown className="flex-none"/>
 </Button>} items={[
  {label:gui.import_all_agents,checked:agent==='',role:'menuitemradio',mark:{'data-import-all-agents':true},onSelect:()=>onPick('')},
  ...agents.map(item=>{const Glyph=sessionMark('observe',item.agent);return {label:agentPresentation(item.agent).name,icon:<Glyph/>,mark:{'data-import-detected-agent':item.agent},checked:item.agent===agent,role:'menuitemradio' as const,onSelect:()=>onPick(item.agent)};}),
  'separator',{label:identified===null?gui.agent_recognition:gui.import_identified_count(identified),note:true,mark:{'data-import-agent-count':true}},
 ]}/>;
}
export const ImportAgentControl=memo(ImportAgents);

export function ImportSearchToggle({searching,onToggle}:{searching:boolean;onToggle:()=>void}&Localized){
 return <GlassCircle data-import-search-toggle aria-label={searching?gui.search_close:gui.import_search} onClick={onToggle}>{searching?<IconClose/>:<IconSearch/>}</GlassCircle>;
}
export const ImportSearchControl=memo(ImportSearchToggle);
export const ImportQueryField=memo(SearchField);

export function ImportArrangement({arrange,onChange}:{arrange:'workspace'|'recent';onChange:(value:'workspace'|'recent')=>void}&Localized){
 return <SegmentedControl appearance="glass" label={gui.import_arrangement} value={arrange} onChange={onChange} options={[
  {key:'workspace',label:gui.new_session_dir,icon:<IconFiles/>},{key:'recent',label:gui.group_recent,icon:<IconHistory/>},
 ]}/>;
}
export const ImportArrangementControl=memo(ImportArrangement);

export function ImportActions({refreshing,batch,refreshDisabled,canImport,imported,showCompleted,eligible,onRefresh,onApply}:{
 refreshing:boolean;batch:boolean;refreshDisabled:boolean;canImport:boolean;imported:number;showCompleted:boolean;eligible:number;onRefresh:()=>void;onApply:()=>void;
}&Localized){
 return <div data-import-actions className="flex flex-none items-center gap-in">
  <GlassCircle data-import-refresh aria-label={gui.import_refresh} loading={refreshing} disabled={refreshDisabled} onClick={onRefresh}><IconReload/></GlassCircle>
  <Button data-import-confirm variant="primary" size="auto" disabled={!canImport} loading={batch} onClick={onApply}>{showCompleted?<span role="status">{gui.import_completed_count(imported)}</span>:gui.import_selected_count(eligible)}</Button>
 </div>;
}
export const ImportActionControls=memo(ImportActions);
