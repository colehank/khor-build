import {memo,type ComponentProps} from 'react';
import {PathField} from '@/components/PathField';
import {MachineField} from '@/components/MachineField';
import {Input} from '@/components/ui/input';
import {GlassCircle} from '@/components/Glass';
import {HeaderTitle} from '@/components/HeaderIdentity';
import {SegmentedControl} from '@/components/ui/segmented-control';
import {IconBack,IconSessions} from '@/components/icons';
import {sessionKind} from '@/components/SessionFace';
import {imeKey} from '@/lib/ime';

// These SDK controls refit their rim after every render. Machine discovery,
// launch type and unrelated field edits must not refit unchanged controls.
// Their own input state, contexts, resize/theme/press observers remain live.
// The catalog is read through getters, not context. Its language is a real
// invalidation input, including labels read inside PathField/MachineField.
export const SessionDirectoryField=memo(function SessionDirectoryField({language:_language,...props}:ComponentProps<typeof PathField>&{language:string}){
 return <PathField {...props}/>;
});
export const SessionMachineField=memo(function SessionMachineField({language:_language,reading:_reading,...props}:ComponentProps<typeof MachineField>&{language:string;reading?:string}){
 return <MachineField {...props}/>;
});

export function SessionNameInput({value,disabled,placeholder,onValueChange,onSubmit}:{
 value:string;disabled:boolean;placeholder:string;onValueChange:(value:string)=>void;onSubmit:()=>void;
}){
 return <Input id="new-session-name" data-new-session-name value={value} disabled={disabled} placeholder={placeholder}
  onChange={event=>onValueChange(event.target.value)} onKeyDown={event=>{if(event.key==='Enter'&&!imeKey(event)){event.preventDefault();onSubmit();}}}/>;
}
export const SessionNameField=memo(SessionNameInput);

export function SessionHeaderFields({terminal,opening,title,backLabel,kindLabel,terminalLabel,chatLabel,onCancel,onFormChange,onIntent}:{
 terminal:boolean;opening:boolean;title:string;backLabel:string;kindLabel:string;terminalLabel:string;chatLabel:string;
 onCancel:()=>void;onFormChange:(form:'terminal'|'gui')=>void;onIntent:()=>void;
}){
 return <div data-new-session-header onPointerDownCapture={onIntent} onFocusCapture={onIntent} className="flex min-w-0 w-full items-center gap-in py-in">
  <GlassCircle aria-label={backLabel} disabled={opening} onClick={onCancel}><IconBack/></GlassCircle>
  <div className="min-w-0 flex-1"><HeaderTitle title={title}>{title}</HeaderTitle></div>
  <SegmentedControl appearance="glass" label={kindLabel} value={terminal?'terminal':'gui'} mark={{'data-new-session-form-switch':true}}
   options={[{key:'terminal',label:terminalLabel,icon:sessionKind('shell',null).glyph('size-kind-mark')},{key:'gui',label:chatLabel,icon:<IconSessions/>}]}
   onChange={onFormChange}/>
 </div>;
}
export const SessionCreationHeader=memo(SessionHeaderFields);
