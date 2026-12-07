// Khor choice menus share the app's typography, glass, viewport and focus rules.
import {useId,useRef,type ReactNode} from "react";
import {IconChevronDown} from "@/components/icons";
import {ActionMenu,type ActionMenuEntry} from "@/components/ui/action-menu";
import {cn} from "@/lib/utils";
import {Button} from "@/components/ui/button";
import {Select} from "@/components/ui/select";
import {useCoarse} from "@/hooks/use-coarse";

export type PopupChoice={
  value:string;label:string;short?:string;disabled?:boolean;group?:string;groupNote?:string;note?:string;
  preview?:ReactNode;
  mark?:Record<string,string|boolean|undefined>;
};
type Props={choices:PopupChoice[];label:string;disabled?:boolean;look?:"plain"|"field"|"glass";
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
    <ActionMenu label={label} align={look==='glass'?'start':'end'} onOpenChange={onOpenChange}
      trigger={<Button ref={trigger} type="button" value={values[0]??''} disabled={disabled} aria-label={`${label}: ${current}`} title={selected[0]?.note}
        data-popup-trigger data-popup-owner={id} {...mark} variant={look==='glass'?'glass':'default'} size={look==='glass'?'auto':coarse?'lg':'md'}
        icon={leading??(!multiple?selected[0]?.preview:undefined)} className={cn('min-w-0',look==='field'&&'w-full')}>
        <span data-popup-value className={cn('min-w-0 truncate tabular-nums',look==='field'&&'flex-1')}>{current}</span><IconChevronDown data-setting-trail centred aria-hidden/>
      </Button>}
      contentProps={{'data-popup-menu':id,className:'font-sans'}}
      onCloseAutoFocus={event=>{const action=afterClose.current;afterClose.current=null;if(action){event.preventDefault();action();}}}
      items={[
        ...runs.flatMap((run):ActionMenuEntry[]=>[
          ...(run.group?[{label:run.group,heading:true,title:run.items[0]?.groupNote}]:[]),
          ...run.items.map((choice):ActionMenuEntry=>({label:body(choice),disabled:choice.disabled,checked:values.includes(choice.value),role:multiple?'menuitemcheckbox':'menuitemradio',keepOpen:multiple,
            mark:{'data-popup-option':choice.value,'data-on':values.includes(choice.value),...choice.mark},onSelect:()=>onPick(choice.value)})),
        ]),
        ...(actions?.length?['separator' as const,...actions.map(action=>({label:action.label,onSelect:()=>{afterClose.current=action.run;}}))]:[]),
      ]}/>
  </div>;
}
export function PopupButton({value,onPick,...props}:Props&{value:string;onPick:(value:string)=>void}) {
  // The SDK's native choice controller covers ordinary text choices. Rich
  // labels and grouping use the shared SDK Menu adapter; text choices use Select.
  const coarse=useCoarse();
  const {choices,label,disabled,look="plain",actions,leading,mark,className,placeholder,onOpenChange}=props;
  const native=look!=="glass"&&!leading&&!actions?.length&&!onOpenChange&&choices.every(choice=>!choice.preview&&!choice.note&&!choice.short&&!choice.group&&!choice.groupNote&&!choice.mark);
  if(native){
    const current=choices.find(choice=>choice.value===value)?.label??placeholder??value;
    const items=choices.map(({value,label,disabled})=>({value,label,disabled}));
    // Unknown/empty persisted values remain visible instead of silently
    // displaying the first valid option before the user chooses one.
    if(!choices.some(choice=>choice.value===value))items.unshift({value,label:current,disabled:true});
    return <div data-popup-button={look} className={cn("relative flex min-w-0 items-center",look==="field"?"w-full":"flex-none",className)}>
      <Select data-popup-trigger data-popup-select {...mark} aria-label={`${label}: ${current}`}
        value={value} disabled={disabled} items={items} onValueChange={onPick} size={coarse?"lg":"md"}
        className={cn("min-w-0",look==="field"&&"w-full")}/>
    </div>;
  }
  return <ChoicePopup {...props} values={[value]} onPick={onPick}/>;
}
export function MultiPopupButton({value,onPick,...props}:Props&{value:string[];onPick:(value:string[])=>void}) {
  return <ChoicePopup {...props} multiple values={value} onPick={key=>onPick(value.includes(key)?value.filter(item=>item!==key):[...value,key])}/>;
}
