/** All searchable choices use the same extended upstream Glisse Combobox.
 * Entity picks, literal input, actions and multiple checks retain their owners. */
import {useEffect,useRef,useState} from 'react';
import type {ReactNode} from 'react';
import {Combobox,type ComboboxItem} from '@/components/ui/combobox';
import {useCoarse} from '@/hooks/use-coarse';
import {imeKey} from '@/lib/ime';
import {gui} from '@/gen/catalog';
export type ChoiceOption = {
  id: string;
  label: string;
  terms?: string;
  aside?: string;
  icon?: ReactNode;
};
export type FieldAction = {
  id: string;
  label: string;
  icon?: ReactNode;
  run: () => void;
  disabled?: boolean;
};
export type ChoiceFieldProps = {
  /** @deprecated Both presentations now use the same Glisse Combobox. */
  presentation?: "plain" | "rich";
  label: string;
  value: string;
  selected?: string;
  checked?: ReadonlySet<string>;
  keepOpenOnPick?: boolean;
  leadingIcon?: ReactNode;
  options: ChoiceOption[];
  onPick: (id: string) => void;
  actions?: FieldAction[];
  onPendingChange?: (pending: boolean) => void;
  onInput?: (text: string) => void;
  onSubmit?: () => void;
  multiline?: boolean;
  placeholder?: string;
  disabled?: boolean;
};


export function ChoiceField({label,value,selected,checked,keepOpenOnPick=false,leadingIcon,options,onPick,actions=[],onPendingChange,onInput,onSubmit,multiline=false,placeholder,disabled=false}:ChoiceFieldProps){
 const coarse=useCoarse(),field=useRef<HTMLInputElement>(null);
 const [query,setQuery]=useState<string|null>(null);
 useEffect(()=>()=>onPendingChange?.(false),[onPendingChange]);
 const reset=()=>{setQuery(null);onPendingChange?.(false);};
 const optionById=new Map(options.map(option=>[option.id,option]));
 const actionById=new Map(actions.map(action=>[action.id,action]));
 const chosen=optionById.get(selected??'');
 const items:ComboboxItem[]=[
  ...options.map(option=>({value:option.id,label:option.label,checked:checked?.has(option.id),mark:{'data-choice-option':option.id}})),
  ...actions.map((action,index)=>({value:action.id,label:action.label,disabled:action.disabled,action:true,groupStart:index===0,mark:{'data-choice-option':action.id,'data-choice-action':true}})),
 ];
 const renderItem=(item:ComboboxItem)=>{
  const row=item.action?actionById.get(item.value):optionById.get(item.value);
  return <span className="flex min-w-0 flex-1 items-center gap-in">
   {row?.icon&&<span aria-hidden className="choice-row-icon">{row.icon}</span>}
   <span className="min-w-0 flex-1 truncate">{item.label}</span>
   {row&&'aside' in row&&row.aside&&<span className="choice-aside text-callout text-muted-foreground" title={row.aside}>{row.aside}</span>}
  </span>;
 };
 return <div data-choice-field className="min-w-0">
  <Combobox ref={field} aria-label={label} value={selected??null} inputValue={onInput?value:query??value}
   items={items} size={coarse?'lg':'md'} disabled={disabled} placeholder={placeholder} empty={gui.no_matches}
   icon={leadingIcon??chosen?.icon}
   allowCustom={!!onInput} keepOpen={keepOpenOnPick} selectedValues={checked?[...checked]:undefined}
   multiline={multiline} checkLeading={options.some(option=>!!option.aside)} renderItem={renderItem}
   filter={(item,text)=>{const option=optionById.get(item.value);return !!item.action||`${option?.label??item.label} ${option?.terms??''}`.toLocaleLowerCase().includes(text.trim().toLocaleLowerCase());}}
   onInputValueChange={setQuery}
   onInput={event=>{onPendingChange?.(!onInput);onInput?.(event.currentTarget.value);}}
   onItemSelect={id=>{reset();const action=actionById.get(id);if(action){if(!action.disabled)action.run();}else onPick(id);}}
   onFocus={event=>{if(!onInput)event.currentTarget.select();}}
   onBlur={reset}
   onKeyDown={event=>{if(imeKey(event))return;if((event.ctrlKey||event.metaKey)&&event.key==='Enter'){event.preventDefault();onSubmit?.();}else if(event.key==='Escape'&&!onInput)reset();else if(!multiline&&event.key==='Enter'&&!event.currentTarget.getAttribute('aria-activedescendant'))onSubmit?.();}}
   className="w-full"/>
 </div>;
}
