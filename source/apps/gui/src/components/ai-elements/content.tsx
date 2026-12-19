import {messageAttachments,messageAttachmentText} from '@/lib/message-attachments';
import {UserChatMessage} from '@/views/UserChatMessage';
import {AgentResource} from './resource';
import {publicToolMedia} from '@/lib/chat-media';
import {gui,speaking} from '@/gen/catalog';
import {MessageActions} from '@/components/MessageActions';
import { Fragment, memo, useMemo, useState, type ReactNode } from "react";
import { Message, MessageContent } from "@/components/ui/ai/message";
import { Markdown } from "@/components/Markdown";
import { agentReplies, completedTurnProcess, groupAgentActivity, projectAcp, turnElapsed, type AcpItem } from "@/lib/acp-view";
import { AgentActivityDisclosure, AgentPlan, AgentReasoning, AgentTool, CompletedTurnActivity } from "./agent";

// Virtual row measurements can re-render the owner without changing any
// message. Catalog labels are global, so include the language explicitly.
const AgentMessage = memo(function AgentMessage({ text, compact, atMs, latestReply }: { language: string; text: string; compact: boolean; atMs?: number | null; latestReply?: boolean }) {
  if (!text.trim()) return null;
  const body = <Markdown text={text} className="text-read-ink" copyCode={!compact} />;
  return <Message role="article" aria-label="智能体" data-chat-message className={compact ? "text-read py-xxs" : "text-read py-row"}>
    <MessageContent>{compact ? body : <MessageActions text={text} atMs={atMs} latestReply={latestReply}>{body}</MessageActions>}</MessageContent>
  </Message>;
});

/** Identical content components for ACP-hosted agents and khor's ACP receipts. */
export function AgentContent({ item, streaming, process = false, active = true, open, onOpenChange, onOpenFile, atMs, latestReply }: {
  item: AcpItem; streaming: boolean; process?: boolean; active?: boolean; latestReply?: boolean; open: boolean; atMs?: number | null;
  onOpenChange: (open: boolean) => void; onOpenFile: (path: string) => void;
}) {
  if(item.who==='user'||item.who==='resource'&&item.author==='user')return <UserChatMessage text={item.who==='user'?item.text:''} resources={item.who==='resource'?[item]:[]} machine="" shown="" atMs={atMs} onOpenFile={onOpenFile}/>;
  if(item.who==='plan')return <AgentPlan entries={item.entries}/>;
  if (item.who === 'compaction') {
    const labels = new Map([
      ['in_progress', gui.compaction_in_progress], ['completed', gui.compaction_completed],
      ['cancelled', gui.compaction_cancelled], ['failed', gui.compaction_failed],
    ]);
    const label = labels.get(item.status) ?? `${gui.compaction_label} · ${item.status}`;
    const attributes = {'data-chat-compaction':'', 'data-compaction-id':item.id, 'data-compaction-status':item.status};
    if (!item.summary.length && !item.error)
      return <p {...attributes} className="py-in text-callout text-muted-foreground">{label}</p>;
    return <details {...attributes} className="py-in text-callout">
      <summary className="text-muted-foreground">{label}</summary>
      {item.summary.map((part,index) => typeof part === 'string'
        ? <Markdown key={index} text={part}/>
        : <AgentResource key={index} item={part} onOpenFile={onOpenFile}/>)}
      {item.error && <p role="alert" className="text-destructive">{item.error}</p>}
    </details>;
  }
  if(item.who==='resource')return <AgentResource item={item} onOpenFile={onOpenFile}/>;
  if (item.who === "thought") return <AgentReasoning text={item.text} isStreaming={streaming} summary={item.semantic==='reasoning_summary'} />;
  if (item.who === "tool") return <AgentTool tool={item} active={active} open={open} onOpenChange={onOpenChange} onOpenFile={onOpenFile} />;
  return <AgentMessage language={speaking()} text={item.text} compact={item.who !== "agent" || streaming || process} atMs={atMs} latestReply={latestReply} />;
}

export function CompletedTurnProcessItems({ items, renderItem, openTools, groupOpen, onGroupOpenChange,
  matchedIndex, onClearMatch,renderGroup }: {
  renderGroup?:(indices:number[],open:boolean,onChange:(open:boolean)=>void)=>ReactNode;
  items: Parameters<typeof groupAgentActivity>[0];
  renderItem: (index: number) => ReactNode;
  openTools: ReadonlySet<string>;
  groupOpen: (toolId: string) => boolean | undefined;
  onGroupOpenChange: (toolId: string, open: boolean) => void;
  matchedIndex?: number;
  onClearMatch?: () => void;
}) {
  const { groups } = groupAgentActivity(items, { contiguousTools: true });
  return items.map((item, index) => {
    if (item.who !== "tool") return renderItem(index);
    const group = groups.get(index);
    if (!group) return null;
    const matched = matchedIndex !== undefined && group.indices.includes(matchedIndex);
    const expanded = matched || (groupOpen(item.id) ?? group.indices.some(index => {
      const call = items[index];
      return call.who === "tool" && openTools.has(call.id);
    }));
    const change=(next:boolean)=>{if(matched&&!next)onClearMatch?.();onGroupOpenChange(item.id,next)};
    const custom=renderGroup?.(group.indices,expanded,change);
    if(custom!==undefined)return <Fragment key={item.id}>{custom}</Fragment>;
    return <AgentActivityDisclosure key={item.id} kind="tools" archived count={group.indices.length}
      active={false} open={expanded} onOpenChange={next => {
        if (matched && !next) onClearMatch?.();
        onGroupOpenChange(item.id, next);
      }}>
      {group.indices.map(renderItem)}
    </AgentActivityDisclosure>;
  });
}

export function AgentTranscript({ updates, busy, fallback, onOpenFile, completed, startedAt, completedAt, latestReply, separateReply = false }: {
  updates: readonly string[]; busy: boolean; fallback: string; completed?: boolean; startedAt?: number; completedAt?: number | null;
  latestReply?: boolean; separateReply?: boolean; onOpenFile: (path: string) => void;
}) {
  const { items, plan } = useMemo(() => projectAcp(updates), [updates]);
  const attachments=useMemo(()=>messageAttachments(items),[items]);
  const activity = useMemo(() => groupAgentActivity(items), [items]);
  const {process, latest} = useMemo(() => agentReplies(items, busy || separateReply), [items, busy, separateReply]);
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const [groupsOpen, setGroupsOpen] = useState<ReadonlyMap<string, boolean>>(new Map());
  const [workOpen, setWorkOpen] = useState<boolean>();
  // Completing a turn must not reparent the tool group the reader opened.
  // Explicitly opening an already archived process keeps that archive owner.
  const retainedTools = workOpen === undefined && [...activity.groups].some(([index, group]) => {
    const first = items[index];
    return group.kind === 'tools' && first.who === 'tool' && (groupsOpen.has(first.id) || group.indices.some(index => {
      const item = items[index];
      return item.who === 'tool' && open.has(item.id);
    }));
  });
  const work = completed && !busy && !retainedTools ? completedTurnProcess(items) : undefined;
  const expandedWork = workOpen ?? open.size > 0;
  const renderItem = (item: AcpItem, index: number) => attachments.groups.has(index)?<UserChatMessage key={`user:${index}`} text={messageAttachmentText(items,attachments.groups.get(index)!)} resources={attachments.groups.get(index)!.resources} machine="" shown="" onOpenFile={onOpenFile}/>:<AgentContent
    key={item.who === "tool" ? `tool:${item.id}` : `${item.who}:${index}`} item={item}
    streaming={busy && index === items.length - 1} process={process.has(item)} active={busy}
    atMs={item === latest ? completedAt : undefined} latestReply={latestReply && item === latest}
    open={item.who === "tool" && open.has(item.id)} onOpenFile={onOpenFile}
    onOpenChange={shown => {
      if (item.who !== "tool") return;
      setOpen(previous => {
        const next = new Set(previous);
        if (shown) next.add(item.id); else next.delete(item.id);
        return next;
      });
    }} />;
  const renderResults=(rows:readonly AcpItem[])=>rows.flatMap(item=>item.who==='tool'?publicToolMedia(item):[]).filter(media=>!items.some(item=>item.who==='resource'&&(media.uri&&media.uri===item.uri||media.data&&media.data===item.data))).map((media,index)=><AgentResource key={index} item={media} onOpenFile={onOpenFile}/>);
  return <>
    <AgentPlan entries={plan} />
    {items.map((item, index) => {
      const owner=attachments.owner.get(index);if(owner!==undefined&&owner!==index)return null;
      if (work && index >= work.first && index < work.final) {
        if (index !== work.first) return null;
        return <Fragment key="completed-work"><CompletedTurnActivity elapsed={turnElapsed(startedAt,completedAt)} open={expandedWork} onOpenChange={setWorkOpen}>
          <CompletedTurnProcessItems items={items.slice(work.first, work.final)} openTools={open}
            renderItem={offset => renderItem(items[work.first + offset], work.first + offset)}
            groupOpen={toolId => groupsOpen.get(toolId)}
            onGroupOpenChange={(toolId, next) => setGroupsOpen(previous => new Map(previous).set(toolId, next))} />
        </CompletedTurnActivity>{renderResults(items.slice(work.first,work.final))}</Fragment>;
      }
      if (item.who !== "tool") return renderItem(item, index);
      if (activity.owner.get(index) !== index) return null;
      const group = activity.groups.get(index)!;
      const latest = items[group.indices.at(-1)!];
      const single = group.indices.length === 1;
      const expanded = groupsOpen.get(item.id) ?? group.indices.some(index => {
        const call = items[index];
        return call.who === "tool" && open.has(call.id);
      });
      return <div key={item.id} data-chat-activity={single ? undefined : ""}>
        <AgentActivityDisclosure kind="tools" count={group.indices.length} open={expanded}
          latest={latest.who === "tool" ? latest : undefined} active={busy}
          onOpenChange={next => setGroupsOpen(previous => new Map(previous).set(item.id, next))}>
          {(single || expanded) && group.indices.map(index => renderItem(items[index], index))}
        </AgentActivityDisclosure>
        {renderResults(group.indices.map(index=>items[index]))}
      </div>;
    })}
    {!items.some(item => item.who === "agent" && item.text.trim()) && fallback && <AgentMessage language={speaking()} text={fallback} compact={busy} atMs={completedAt} latestReply={latestReply} />}
  </>;
}
