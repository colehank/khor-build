import {createContext,useCallback,useContext,useState,type ReactNode} from 'react';
import {Composer} from '@/views/Composer';
import {Button} from '@/components/ui/button';

export type ConversationAccess = {
  state:string;
  message:string;
  busy?:boolean;
  actions:{key:string;label:string;run:()=>void}[];
};
type Offer=(value:ConversationAccess)=>()=>void;
const Access=createContext<ConversationAccess|null>(null);
const OfferAccess=createContext<Offer|null>(null);

/** Recovery owns the action; the conversation owns where it is presented.
 * Switching tabs cannot withdraw a newer session's status. */
export function ConversationAccessProvider({id,children}:{id:string;children:ReactNode}){
  const [offered,setOffered]=useState<{id:string;value:ConversationAccess}|null>(null);
  const offer=useCallback<Offer>(value=>{
    const entry={id,value};setOffered(entry);
    return()=>setOffered(current=>current===entry?null:current);
  },[id]);
  const value=offered?.id===id?offered.value:null;
  return <OfferAccess.Provider value={offer}><Access.Provider value={value}>{children}</Access.Provider></OfferAccess.Provider>;
}
export const useOfferConversationAccess=()=>useContext(OfferAccess);

function AccessActions({access}:{access:ConversationAccess|null}){
  return access?.actions.map(action=><Button key={action.key} size="sm" disabled={access.busy} onClick={action.run}>{action.label}</Button>);
}

/** A control connection can be recovering while its draft remains mounted. */
export function ConversationAccessNotice(){
  const access=useContext(Access);
  return access&&<div data-conversation-access={access.state} role="status" aria-busy={access.busy||undefined}
    className="flex min-w-0 flex-wrap items-center gap-in px-in py-in text-caption text-muted-foreground">
    <span className="min-w-0 flex-1">{access.message}</span><AccessActions access={access}/>
  </div>;
}

/** A non-editable composer keeps status and available actions in the same
 * glass and reading column as the writable face, without raising a keyboard. */
export function ConversationState({title,detail,actions,retry,lead,preferences,floating}:{title:string;detail?:ReactNode;actions?:ReactNode;retry?:ReactNode;lead?:ReactNode;preferences?:ReactNode;floating?:ReactNode}){
  const access=useContext(Access);
  return <div className="flex-none px-row pt-xxs pb-in" data-conversation-state={access?.state??'readonly'}>
    <div data-composer-column className="mx-auto w-full text-read">
      <Composer stacked floating={floating} lead={lead} trail={<div className="flex min-w-0 flex-wrap items-center justify-end gap-in">{preferences}<AccessActions access={access}/>{!access?.actions.length&&retry}{actions}</div>}>
        <div className="min-w-0 flex-1 px-in py-in" role="status" aria-live="polite" aria-atomic="true" aria-busy={access?.busy||undefined}>
          <p data-chat-readonly className="text-callout text-muted-foreground">{access?.message??title}</p>
          {detail&&<div data-readonly-note className="mt-xxs text-caption text-muted-foreground">{detail}</div>}
        </div>
      </Composer>
    </div>
  </div>;
}
