// Khor choice menus share the app's typography, glass, viewport and focus rules.
import {useId,useRef,type ReactNode} from "react";
import {IconChevronDown,IconChevronUp} from "@/components/icons";
import {ActionMenu,type ActionMenuEntry} from "@/components/ui/action-menu";
import {cn} from "@/lib/utils";
import {Button} from "@/components/ui/button";
import {useCoarse} from "@/hooks/use-coarse";

export type PopupChoice={
  value:string;label:string;short?:string;disabled?:boolean;group?:string;groupNote?:string;note?:string;
  preview?:ReactNode;
  mark?:Record<string,string|boolean|undefined>;
};
type Props={choices:PopupChoice[];label:string;disabled?:boolean;look?:"plain"|"field"|"glass"|"settings";
  actions?:readonly {label:string;run:()=>void}[];leading?:ReactNode;mark?:Record<string,string|boolean|undefined>;className?:string;placeholder?:string;onOpenChange?:(open:boolean)=>void};

function ChoicePopup({values,onPick,multiple=false,choices,label,disabled=false,look="plain",actions,leading,mark,className,placeholder,onOpenChange}:Props&{values:string[];onPick:(value:string)=>void;multiple?:boolean}) {
  const id=useId();
  const coarse=useCoarse();
  const trigger=useRef<HTMLButtonElement>(null);
  const afterClose=useRef<(() => void) | null>(null);
  const selected=choices.filter(choice=>values.includes(choice.value));
  const current=selected.map(choice=>choice.short??choice.label).join(", ")||placeholder||values.join(", ");
  const runs:{group:string|undefined;items:PopupChoice[]}[]=[];
  for(const choice of choices){const last=runs.at(-1);if(last&&last.group===choice.group)last.items.push(choice);else runs.push({group:choice.group,items:[choice]});}
  const body=(choice:PopupChoice)=><>{choice.preview&&<span aria-hidden className="grid size-5 flex-none place-items-center">{choice.preview}</span>}<span className="min-w-0 flex-1"><span className="block break-words">{choice.label}</span>{choice.note&&<span className="block break-words text-callout text-muted-foreground">{choice.note}</span>}</span></>;
  return <div data-popup-button={look} className={cn("relative flex min-w-0 items-center",look==="field"?"w-full":"flex-none",className)}>
    <ActionMenu label={label} presentation={multiple||look==='settings'?'adjacent':'selection'} align={look==='field'?'start':undefined} onOpenChange={onOpenChange}
      trigger={<Button ref={trigger} type="button" value={values[0]??''} disabled={disabled} aria-label={`${label}: ${current}`} title={selected[0]?.note}
        data-popup-trigger data-popup-owner={id} {...mark} variant={look==='glass'||look==='field'?'glass':'default'} size={look==='glass'||look==='field'?'auto':coarse?'lg':'md'}
        icon={leading??(!multiple?selected[0]?.preview:undefined)} className={cn('min-w-0',look==='field'&&'w-full',look==='settings'&&'-mr-xxs gap-in rounded-sm bg-transparent pl-in pr-xxs text-foreground hover:bg-fill')}>
        <span data-popup-value className={cn('min-w-0 truncate tabular-nums',look==='field'&&'flex-1 text-left')}>{current}</span>
        {look==='settings'?<span data-setting-trail aria-hidden className="flex h-4.5 w-4 flex-none flex-col items-center justify-center rounded-xs bg-fill-strong text-muted-foreground">
          <IconChevronUp centred className="-mb-(--chevron-pair) size-2.5"/><IconChevronDown centred className="size-2.5"/>
        </span>:<IconChevronDown data-setting-trail centred aria-hidden/>}
      </Button>}
      contentProps={{'data-popup-menu':id,className:'font-sans'}}
      onCloseAutoFocus={event=>{const action=afterClose.current;afterClose.current=null;if(action){event.preventDefault();action();}}}
      items={[
        ...runs.flatMap((run):ActionMenuEntry[]=>[
          ...(run.group?[{label:run.group,heading:true,title:run.items[0]?.groupNote}]:[]),
          ...run.items.map((choice):ActionMenuEntry=>({label:body(choice),disabled:choice.disabled,checked:values.includes(choice.value),role:multiple?'menuitemcheckbox':'menuitemradio',keepOpen:multiple,
            mark:{'data-popup-option':choice.value,'data-on':values.includes(choice.value),...choice.mark},onSelect:()=>{if(multiple||!values.includes(choice.value))onPick(choice.value);}})),
        ]),
        ...(actions?.length?['separator' as const,...actions.map(action=>({label:action.label,onSelect:()=>{afterClose.current=action.run;}}))]:[]),
      ]}/>
  </div>;
}
export function PopupButton({value,onPick,...props}:Props&{value:string;onPick:(value:string)=>void}) {
  return <ChoicePopup {...props} values={[value]} onPick={onPick}/>;
}
export function MultiPopupButton({value,onPick,...props}:Props&{value:string[];onPick:(value:string[])=>void}) {
  return <ChoicePopup {...props} multiple values={value} onPick={key=>onPick(value.includes(key)?value.filter(item=>item!==key):[...value,key])}/>;
}
