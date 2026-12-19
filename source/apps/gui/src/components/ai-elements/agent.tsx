// ACP adapters for the official shadcn/ui AI Elements patterns.
// Presentation primitives are vendored in ui/ai. Provenance: third-party/shadcn-ui.
import { lazy, Suspense, useRef, useState, type ReactNode } from "react";
import { Markdown } from "@/components/Markdown";
import { CodeBlock, CodeBlockHeader, CodeBlockTitle, CodeBlockActions, CodeBlockCopyButton, CodeBlockContent } from "@/components/ui/ai/code-block";
import { Button } from "@/components/ui/ai/button";
import { Item, ItemMedia, ItemContent, ItemTitle, ItemDescription, ItemActions } from "@/components/ui/ai/item";
import { Trace, TraceCollapsible, TraceCollapsibleContent, TraceCollapsibleTrigger, TraceDescription, TraceIcon, TraceLine, TraceTitle } from "@/components/ui/ai/trace";
import { CircleCheckIcon, CircleDotIcon, CircleIcon, FilePenLineIcon, FileTextIcon, LoaderCircleIcon, RouteIcon, SearchIcon, TerminalIcon, WrenchIcon } from "./icons";
import { IconBrowser, IconHistory, IconShield } from "@/components/icons";
import { gui } from "@/gen/catalog";
import { lasting, word } from "@/words";
import {AgentResource} from "./resource";
import { toolInputText, type AcpTool } from "@/lib/acp-view";

const AgentDiff = lazy(() => import("./diff").then((module) => ({ default: module.AgentDiff })));
const AgentPatch = lazy(() => import("./diff").then((module) => ({ default: module.AgentPatch })));

export type AgentToolData = AcpTool;

export type AgentPlanEntry = { content: string; status: string };

export function running(status: string): boolean {
  return status === "in_progress" || status === "pending";
}

// Reasoning pattern: upstream uses a text label and disclosure, no
// decorative icon. Explicit user state wins over the streaming default.
export function AgentReasoning({ text, isStreaming, summary=false }: { text: string; isStreaming: boolean; summary?:boolean }) {
  const [open, setOpen] = useState<boolean>();
  if(!text.trim())return null;
  return (
    <Trace data-chat-reasoning data-reasoning-kind={summary?"summary":"activity"}>
      <TraceCollapsible open={open ?? isStreaming} onOpenChange={setOpen}>
        <TraceCollapsibleTrigger data-reasoning-toggle>
          <TraceLine className="text-callout" status={isStreaming ? "running" : undefined}>
            <TraceTitle>{summary?gui.chat_reasoning_summary:isStreaming ? gui.chat_reasoning_active : gui.chat_reasoning}</TraceTitle>
          </TraceLine>
        </TraceCollapsibleTrigger>
        <TraceCollapsibleContent><div className="text-read"><Markdown text={text} className="text-muted-foreground" /></div></TraceCollapsibleContent>
      </TraceCollapsible>
    </Trace>
  );
}

const toolIcons: Record<string, typeof WrenchIcon> = { read: FileTextIcon, edit: FilePenLineIcon, search: SearchIcon, execute: TerminalIcon };

function toolPresentation(tool: AgentToolData) {
  const fact=tool.presentation;
  const action = fact?{type:fact.action,subject:fact.subject}:tool.commandAction;
  const kind = action?.type === "read" || action?.type === "imageView" ? "read" : action?.type === "edit" ? "edit" : action?.type === "search" || action?.type === "listFiles" ? "search" : tool.kind;
  const done=tool.status==='completed';
  const labels:Record<string,string>={read:done?gui.chat_tool_read_done:gui.chat_tool_read,listFiles:gui.chat_tool_list_files,search:done?gui.chat_tool_search_done:gui.search_open,edit:done?gui.chat_tool_edit_done:gui.chat_tool_edit,imageView:gui.chat_tool_image_view,imageGeneration:gui.chat_tool_image_generation};
  const actionLabel=action&&labels[action.type];
  const title = actionLabel ? [actionLabel, action?.subject].filter(Boolean).join(" ") : tool.title||tool.name||gui.history_tool_calls;
  const Icon = kind === "fetch" ? IconBrowser : toolIcons[kind] ?? WrenchIcon;
  return { kind, title, Icon, hint:[title,tool.name??fact?.name].filter(Boolean).join(' · ') };
}

export function AgentTool({ tool, active = true, open, onOpenChange, onOpenFile,children }: {
  children?:ReactNode;
  tool: AgentToolData;
  active?: boolean;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onOpenFile: (path: string) => void;
}) {
  const diffs = tool.diffs ?? (tool.diff ? [tool.diff] : []), patches = tool.patches ?? [];
  const more = tool.where.length>0 || tool.deferred || children!==undefined || (tool.media?.length??0)>0 || diffs.length > 0 || patches.length > 0 || tool.out !== null || tool.raw !== null;
  const live = active && running(tool.status), failed = tool.status === "failed";
  const { kind, title, Icon, hint } = toolPresentation(tool);
  const line = <TraceLine status={live ? "running" : failed ? "error" : undefined}>
    <TraceIcon><Icon /></TraceIcon><TraceTitle title={hint}>{title}</TraceTitle>
    {live && <TraceIcon><LoaderCircleIcon className="motion-safe:animate-spin" /></TraceIcon>}
  </TraceLine>;
  const input = open && !diffs.length && !patches.length && tool.raw !== null ? toolInputText(tool.raw) : null;
  const wrote = tool.kind === "edit" && tool.status === "completed" ? [tool.diff?.path, ...tool.where].find((path): path is string => !!path && path.startsWith("/")) : null;
  return (
    <Trace data-chat-tool data-tool-id={tool.id} data-tool-status={tool.status} data-tool-kind={kind} data-tool-open={more ? (open ? "yes" : "no") : undefined}>
      {more ? <TraceCollapsible open={open} onOpenChange={onOpenChange}>
        <TraceCollapsibleTrigger data-tool-toggle title={title} aria-label={`${title} · ${live?"进行中":failed?"失败":tool.status==="completed"?"完成":"已停止"}`}>{line}</TraceCollapsibleTrigger>
        <TraceCollapsibleContent>
          {children??<div data-tool-body className="flex min-w-0 flex-col gap-row">
            {!diffs.length&&!patches.length&&tool.where.length>0&&<div className="flex min-w-0 flex-col gap-in">{tool.where.map(path=><button key={path} className="w-fit max-w-full break-all text-left text-caption underline underline-offset-2" onClick={()=>onOpenFile(path)}>{path}{(tool.locationLines??tool.presentation?.location_lines)?.[path] ? `:${(tool.locationLines??tool.presentation?.location_lines)![path]}` : ''}</button>)}</div>}
            {diffs.map((diff, i) => <Suspense key={`${diff.path}:${i}`} fallback={<div data-diff-loading className="h-16 rounded-md bg-muted" aria-hidden />}><AgentDiff diff={diff} wrote={tool.kind === "edit" && tool.status === "completed" && diff.path.startsWith("/") ? diff.path : wrote ?? null} onOpenFile={onOpenFile} /></Suspense>)}
            {patches.map((patch, i) => <Suspense key={`${patch.path}:${i}`} fallback={<div data-diff-loading className="h-16 rounded-md bg-muted" aria-hidden />}><AgentPatch path={patch.path} text={patch.text} onOpenFile={tool.status === "completed" && patch.path.startsWith("/") ? onOpenFile : undefined} /></Suspense>)}
            {diffs.length === 0 && patches.length === 0 && tool.raw !== null && <CodeBlock size="sm">
              <CodeBlockHeader><CodeBlockTitle>{input?.command ? gui.key_group_commands : gui.chat_tool_input}</CodeBlockTitle><CodeBlockActions><CodeBlockCopyButton value={input?.text ?? ''} aria-label={gui.copy_text} /></CodeBlockActions></CodeBlockHeader>
              <CodeBlockContent data-tool-raw className="max-h-64">{input?.text ?? ''}</CodeBlockContent>
            </CodeBlock>}
            {tool.media?.map((item,index)=><AgentResource key={index} item={item} onOpenFile={onOpenFile}/>)}
            {tool.out !== null && <CodeBlock size="sm" variant={failed ? "destructive" : "default"}>
              <CodeBlockHeader><CodeBlockTitle>{failed ? word("failed") : gui.usage_axis_output}</CodeBlockTitle><CodeBlockActions><CodeBlockCopyButton value={tool.out} aria-label={gui.copy_text} /></CodeBlockActions></CodeBlockHeader>
              <CodeBlockContent data-tool-out className="max-h-64">{tool.out}</CodeBlockContent>
            </CodeBlock>}
          </div>}
        </TraceCollapsibleContent>
      </TraceCollapsible> : line}
    </Trace>
  );
}

function ToolCallCount({ count, previous }: { count: number; previous: number }) {
  const rolling = previous !== count;
  return <span className="relative block overflow-hidden text-center">
    <span key={count} data-chat-activity-count data-tool-count-enter={rolling ? "" : undefined} className="block">{count}</span>
    {rolling && <span key={`previous-${count}`} aria-hidden data-tool-count-exit className="absolute inset-0">{previous}</span>}
  </span>;
}

function ToolPreviewLine({ tool, active }: { tool: AgentToolData; active: boolean }) {
  const { title, Icon, hint } = toolPresentation(tool);
  const live = active && running(tool.status);
  return <>
    <TraceIcon><Icon /></TraceIcon>
    <TraceTitle title={hint}>{title}</TraceTitle>
    {live && <TraceIcon><LoaderCircleIcon className="motion-safe:animate-spin" /></TraceIcon>}
    {(live || tool.status === "failed") && <span className="sr-only"> · {word(live ? "busy" : "failed")}</span>}
  </>;
}

export function AgentActivityDisclosure({ kind, count, open, onOpenChange, children, latest, active, archived, partial=false }: {
  kind: "tools" | "permissions";
  count?: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  children: ReactNode;
  latest?: AgentToolData;
  active: boolean;
  archived?: boolean;
  partial?: boolean;
}) {
  const tools = kind === "tools";
  const value=count??0;
  const [recent, setRecent] = useState<{ count: number; latest?: AgentToolData; previousCount: number; previousTool?: AgentToolData }>(
    { count:value, latest, previousCount:value },
  );
  if (value !== recent.count || latest !== recent.latest) {
    const added = tools && active && recent.count>0 && value > recent.count;
    setRecent({
      count:value, latest,
      previousCount: added ? recent.count : value === recent.count ? recent.previousCount : value,
      previousTool: added && latest?.id !== recent.latest?.id ? recent.latest
        : value === recent.count && latest?.id === recent.latest?.id ? recent.previousTool : undefined,
    });
  }
  if (tools && count === 1 && !archived) return children;

  const preview = open ? undefined : latest;
  const joining = active && recent.previousCount === 1 && value > 1;
  const Icon = tools ? IconHistory : IconShield;
  const previewLine = "flex min-w-0 items-center gap-in text-body transition-colors data-[tool-status=failed]:text-destructive motion-reduce:transition-none";
  return <Trace data-chat-activity-kind={kind} data-chat-activity-partial={partial?"true":"false"}>
    <TraceCollapsible open={open} onOpenChange={onOpenChange}>
      <TraceCollapsibleTrigger data-chat-older-tools={tools ? "" : undefined}
        data-chat-archived-tools={archived ? "" : undefined} data-chat-permissions-toggle={tools ? undefined : ""}>
        <TraceLine className="gap-0 text-callout">
          <span className="grid shrink-0 grid-cols-1" data-tool-group-enter={joining ? "" : undefined}>
            <span className="min-w-0 overflow-hidden">
              <span className={preview ? "me-in flex w-max items-center gap-2 border-e border-border pe-in" : "flex w-max items-center gap-2"}>
                <TraceIcon><Icon /></TraceIcon>
                <TraceTitle>{tools ? partial?gui.history_tools_loaded:gui.history_tool_calls : gui.history_permission_activity}</TraceTitle>
                {count!==undefined&&<TraceDescription data-chat-activity-count={tools ? undefined : ""} className="rounded-full bg-fill px-in">
                  {tools ? <ToolCallCount count={count} previous={recent.previousCount} /> : count}
                </TraceDescription>}
              </span>
            </span>
          </span>
          {preview && <span data-chat-activity-preview={preview.id} data-tool-status={preview.status} className="relative min-w-0 overflow-hidden">
            <span key={preview.id} data-tool-preview-enter={recent.previousTool ? "" : undefined} data-tool-status={preview.status} className={previewLine}>
              <ToolPreviewLine tool={preview} active={active} />
            </span>
            {recent.previousTool && <span key={`previous-${preview.id}`} aria-hidden data-tool-preview-exit
              data-tool-status={recent.previousTool.status} className={`absolute inset-0 ${previewLine}`}>
              <ToolPreviewLine tool={recent.previousTool} active={false} />
            </span>}
          </span>}
        </TraceLine>
      </TraceCollapsibleTrigger>
      <TraceCollapsibleContent className="flex flex-col gap-xxs">{children}</TraceCollapsibleContent>
    </TraceCollapsible>
  </Trace>;
}

export function CompletedTurnActivity({ elapsed, open, onOpenChange, children }: {
  elapsed?: number; open: boolean; onOpenChange: (open: boolean) => void; children: ReactNode;
}) {
  return <Trace data-chat-completed-work>
    <TraceCollapsible open={open} onOpenChange={onOpenChange}>
      <TraceCollapsibleTrigger data-chat-completed-toggle>
        <TraceLine className="text-callout">
          <TraceTitle data-chat-completed-elapsed={elapsed === undefined ? undefined : ""}>
            {elapsed === undefined ? gui.chat_turn_view_process : gui.chat_turn_duration(lasting(elapsed))}
          </TraceTitle>
        </TraceLine>
      </TraceCollapsibleTrigger>
      <TraceCollapsibleContent className="flex flex-col gap-xxs">{children}</TraceCollapsibleContent>
    </TraceCollapsible>
  </Trace>;
}

export function AgentPlan({ entries }: { entries: AgentPlanEntry[] }) {
  if (entries.length === 0) return null;
  const live = entries.some((entry) => entry.status === "in_progress");
  const done = entries.filter((entry) => entry.status === "completed").length;
  return <Trace data-chat-plan>
    <TraceCollapsible defaultOpen>
      <TraceCollapsibleTrigger><TraceLine status={live ? "running" : undefined}>
        <TraceIcon><RouteIcon /></TraceIcon><TraceTitle>{gui.chat_plan}</TraceTitle><TraceDescription>{done}/{entries.length}</TraceDescription>
      </TraceLine></TraceCollapsibleTrigger>
      <TraceCollapsibleContent><Trace>
        {entries.map((entry, i) => <TraceLine key={i} data-plan-entry data-plan-status={entry.status} status={entry.status === "in_progress" ? "running" : entry.status === "pending" ? "pending" : undefined}>
          <TraceIcon>{entry.status === "completed" ? <CircleCheckIcon /> : entry.status === "in_progress" ? <CircleDotIcon /> : <CircleIcon />}</TraceIcon>
          <TraceTitle>{entry.content}</TraceTitle>
        </TraceLine>)}
      </Trace></TraceCollapsibleContent>
    </TraceCollapsible>
  </Trace>;
}

export function AgentConfirmation({ title, options, answer, canAnswer, onAnswer, embedded = false }: {
  title: string; options: [string, string][]; answer: string | null;
  canAnswer: boolean; onAnswer: (option: string) => Promise<unknown>; embedded?: boolean;
}) {
  const [pending, setPending] = useState<string | null>(null);
  const [submitted, setSubmitted] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const sending = useRef(false);
  const chosen = answer;
  if (chosen !== null) {
    const decision = options.find(([id]) => id === chosen)?.[1] ?? (chosen || gui.chat_request_closed);
    return <Trace data-chat-ask>
      <TraceCollapsible>
        <TraceCollapsibleTrigger title={title}><TraceLine>
          <TraceIcon><IconShield /></TraceIcon>
          <TraceTitle>{title}</TraceTitle>
          <TraceDescription data-ask-answer aria-live="polite" className="min-w-0 max-w-1/2 truncate">{decision}</TraceDescription>
        </TraceLine></TraceCollapsibleTrigger>
        <TraceCollapsibleContent><p>{title}</p><p>{decision}</p></TraceCollapsibleContent>
      </TraceCollapsible>
    </Trace>;
  }
  return <Item data-chat-ask data-ask-active aria-busy={pending !== null} variant={embedded ? "default" : "outline"} size="sm"
    className={embedded ? "flex-col items-stretch gap-in px-0 py-in" : undefined}>
    {!embedded && <ItemMedia variant="icon"><IconShield /></ItemMedia>}
    <ItemContent className="min-w-0">
      <ItemTitle>{gui.chat_confirmation}</ItemTitle>
      <ItemDescription className="line-clamp-none [overflow-wrap:anywhere]">{title}</ItemDescription>
      {pending !== null && <p data-ask-pending data-ask-phase={submitted ? "waiting" : "sending"} role="status" className="text-callout text-muted-foreground">{submitted ? gui.chat_confirmation_waiting : gui.chat_confirmation_sending}</p>}
      {error && <p role="alert" className="text-callout text-destructive">{error}</p>}
    </ItemContent>
    {canAnswer && <ItemActions className={embedded ? "flex-wrap justify-end" : "flex-wrap"}>
      {options.map(([id, label]) => <Button key={id} variant="outline" size="sm" disabled={pending !== null} loading={pending === id && !submitted} data-ask-option={id} data-ask-chosen={pending === id || undefined} onClick={async () => {
        if (sending.current) return;
        sending.current = true; setPending(id); setError(null);
        try { await onAnswer(id); setSubmitted(true); }
        catch (why) { sending.current = false; setPending(null); setSubmitted(false); setError(why instanceof Error ? why.message : String(why)); }
      }}>{label}</Button>)}
    </ItemActions>}
  </Item>;
}
