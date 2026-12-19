import {ResourceContent} from '@/components/ai-elements/resource';
import type {AcpResource} from '@/lib/acp-view';
import {memo,type Ref} from 'react';
import {speaking} from '@/gen/catalog';
import {Bubble,BubbleContent} from '@/components/ui/ai/bubble';
import {MessageActions} from '@/components/MessageActions';
import {Markdown} from '@/components/Markdown';
import {splitAttachments} from '@/lib/paths';
import {FileCard,SentAttachments} from './chat-files';

/** A user's words and landed files are one message, in live and replay views. */
type UserMessageProps = {
 text:string;resources?:readonly AcpResource[];machine:string;shown:string;onOpenFile:(path:string)=>void;atMs?:number|null;contentRef?:Ref<HTMLDivElement>;flash?:boolean;
};
export function UserChatMessage(props:UserMessageProps){
 return <UserMessageBody {...props} language={speaking()}/>;
}
const UserMessageBody=memo(function UserMessageBody({text,machine,shown,atMs,contentRef,flash=false,onOpenFile,resources=[]}:UserMessageProps & {language:string}){
 const {words,paths}=splitAttachments(text);
 const count=paths.length+resources.length,attached=count>0;
 // Provider image-slot labels carry no prose when the image is the whole message.
 const markerOnly=resources.length===1&&resources[0].kind==='image'&&/^\[Image #\d+\]$/.test(words.trim());
 if(count===1&&(!words.trim()||markerOnly))return <div role="article" aria-label="你" data-chat-user-message data-chat-resource-author="user" className="flex flex-col items-end py-row">
  <div ref={contentRef} data-chat-single-attachment data-turn-flash={flash?'':undefined} className="relative w-full max-w-[min(80%,var(--container-sm))]">
   {resources.length?<ResourceContent item={resources[0]} onOpenFile={onOpenFile}/>:<FileCard message machine={machine} shown={shown} path={paths[0]} onOpen={()=>onOpenFile(paths[0])}/>}
   {flash&&<span data-turn-flash-layer aria-hidden/>}
  </div>
 </div>;
 return <div role="article" aria-label="你" data-chat-user-message data-chat-resource-author={resources.length?'user':undefined} className="flex flex-col items-end py-row">
  <MessageActions text={words||paths.join('\n')} atMs={atMs} align="end"><div className="flex justify-end">
   <Bubble align="end" variant="muted" className={attached?'w-full':undefined}>
    <BubbleContent data-said data-message-attachment-host={attached||undefined} className={attached?"w-full text-read":"text-read"} ref={contentRef} data-turn-flash={flash?'':undefined}>
     {attached&&<SentAttachments paths={paths} resources={resources} machine={machine} shown={shown} onOpen={onOpenFile}/>}
     {words&&<Markdown text={words}/>}
     {flash&&<span data-turn-flash-layer aria-hidden/>}
    </BubbleContent>
   </Bubble>
  </div></MessageActions>
 </div>;
});
