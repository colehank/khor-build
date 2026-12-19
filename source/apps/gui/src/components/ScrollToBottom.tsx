import {memo,type ComponentProps} from 'react';
import {useCommittedCallback} from '@/hooks/use-committed-callback';
import {GlassCircle} from '@/components/Glass';
import {ConversationGlassCircle} from '@/components/ConversationGlass';
import {IconArrow} from '@/components/icons';
import {gui} from '@/gen/catalog';
import {cn} from '@/lib/utils';

type ReplyStatus = 'replying' | 'complete';

type ReturnProps=Omit<ComponentProps<typeof GlassCircle>,'children'>&{
  fresh?:boolean;replyStatus?:ReplyStatus;placement?:'viewport'|'composer';material?:'conversation';
};

/** The same floating return control for agent chat, Khor chat and terminal history. */
export function ScrollToBottom({fresh=false,replyStatus,onClick,...props}:ReturnProps){
  const label = replyStatus === 'replying' ? gui.chat_bottom_replying
    : replyStatus === 'complete' ? gui.chat_bottom_complete : fresh ? gui.new_below : gui.to_bottom;
  const activate=useCommittedCallback(onClick??(()=>{}));
  return <ReturnControl {...props} fresh={fresh} replyStatus={replyStatus}
    aria-label={props['aria-label']??label} onClick={onClick?activate:undefined}/>;
}

// The SDK measures the old button width when its icon element changes.
// Preserve the icon through scroll commits, but update real status and locale changes.
const ReturnControl=memo(function ReturnControl({fresh,replyStatus,placement='viewport',material,className,...props}:ReturnProps){
  const Control=material==='conversation'?ConversationGlassCircle:GlassCircle;
  return <Control {...props} tipSide="top"
    data-scroll-return data-scroll-to-bottom data-fresh={fresh}
    className={cn('absolute z-10',placement==='composer'?'bottom-full right-0 mb-in':'bottom-in right-row',className)}>
    <IconArrow to="down"/>
    {replyStatus === 'replying' && <span aria-hidden="true" data-chat-bottom-ring
      className="pointer-events-none absolute -inset-xxs rounded-full border-(length:--badge-stroke) border-transparent border-t-state-busy motion-safe:animate-spin" />}
    {replyStatus === 'complete' && <span aria-hidden="true" data-chat-bottom-dot
      className="pointer-events-none absolute right-0 top-0 size-in rounded-full bg-badge" />}
  </Control>;
});
