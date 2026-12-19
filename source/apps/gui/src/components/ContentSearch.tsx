import {useRef,type ReactNode} from 'react';
import {SearchField} from '@/components/ui/input';
import {imeKey} from '@/lib/ime';
import {useFieldDismiss} from '@/hooks/use-field-dismiss';

/** Search has one clear button inside and an independent end-editing control outside. */
export function ContentSearch({label,value,onChange,onEditing,onEnter,onDismiss,autoFocus=true,leading}: {label:string;value:string;onChange:(value:string)=>void;onEditing:(editing:boolean)=>void;onEnter?:()=>void;onDismiss?:()=>void;autoFocus?:boolean;leading?:ReactNode}) {
  const input=useRef<HTMLInputElement>(null),region=useRef<HTMLDivElement>(null);
  useFieldDismiss(onDismiss!==undefined,()=>[region.current],()=>onDismiss?.());
  return <div ref={region} className="content-search-field">{leading}<SearchField ref={input} autoFocus={autoFocus} aria-label={label} placeholder={label} value={value} onFocus={()=>onEditing(true)} onBlur={()=>onEditing(false)} onValueChange={onChange} onKeyDown={e=>{if(imeKey(e))return;if(e.key==='Enter')onEnter?.();if(e.key==='Escape'){e.preventDefault();e.stopPropagation();input.current?.blur();onDismiss?.();}}}/></div>;
}
