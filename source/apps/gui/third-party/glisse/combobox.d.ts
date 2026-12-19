import type {ComponentProps,ForwardRefExoticComponent,ReactNode,RefAttributes} from 'react';
import type {Combobox as SdkCombobox,ComboboxItem as SdkItem} from 'glisse';
export type ComboboxItem=SdkItem&{
 checked?:boolean;action?:boolean;groupStart?:boolean;
 mark?:Record<string,string|boolean|undefined>;
};
export type ComboboxProps=Omit<ComponentProps<typeof SdkCombobox>,'items'|'filter'>&{
 items:ComboboxItem[];filter?:(item:ComboboxItem,text:string)=>boolean;
 renderItem?:(item:ComboboxItem)=>ReactNode;
 allowCustom?:boolean;keepOpen?:boolean;selectedValues?:string[];
 onItemSelect?:(value:string)=>void;onOpenChange?:(open:boolean)=>void;
 openOnFocus?:boolean;side?:'top'|'bottom';trailing?:ReactNode;
 hideToggle?:boolean;multiline?:boolean;checkLeading?:boolean;listNote?:ReactNode;listMark?:Record<string,string|boolean|undefined>;
 /** A surrounding capsule supplies material and height for this single-line field. */
 embedded?:boolean;
};
export declare const Combobox:ForwardRefExoticComponent<ComboboxProps&RefAttributes<HTMLInputElement>>;
