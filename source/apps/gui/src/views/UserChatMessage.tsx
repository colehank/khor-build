import type {Ref} from 'react';
import {Bubble,BubbleContent} from '@/components/ui/ai/bubble';
import {MessageActions} from '@/components/MessageActions';
import {Markdown} from '@/components/Markdown';
import {splitAttachments} from '@/lib/paths';
import {SentAttachments} from './chat-files';

/** A user's words and landed files are one message, in live and replay views. */
export function UserChatMessage({text,machine,shown,atMs,contentRef,flash=false,onOpenFile}:{
 text:string;machine:string;shown:string;onOpenFile:(path:string)=>void;atMs?:number|null;contentRef?:Ref<HTMLDivElement>;flash?:boolean;
}){
 const {words,paths}=splitAttachments(text);
 return <div role="article" aria-label="你" data-chat-user-message className="flex flex-col items-end py-row">
  <MessageActions text={words||paths.join('\n')} atMs={atMs} align="end"><div className="flex justify-end">
   <Bubble align="end" variant="muted" className={paths.length?'w-full':undefined}>
    <BubbleContent data-said data-message-attachment-host={paths.length>0||undefined} className={paths.length?"w-full text-read":"text-read"} ref={contentRef} data-turn-flash={flash?'':undefined}>
     {paths.length>0&&<SentAttachments paths={paths} machine={machine} shown={shown} onOpen={onOpenFile}/>}
     {words&&<Markdown text={words}/>}
     {flash&&<span data-turn-flash-layer aria-hidden/>}
    </BubbleContent>
   </Bubble>
  </div></MessageActions>
 </div>;
}
