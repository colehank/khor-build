import {measureRead} from '@/lib/read-performance';
import {clearHistoryPageCache} from '@/lib/history-page-cache';
import {fileTransferring} from '@/lib/composer-files';
import {messageAttachments,messageAttachmentText} from '@/lib/message-attachments';
import {ImageAnnotationTarget,useImageAnnotationTarget} from '@/components/ImageAnnotationTarget';
import {useHistoryToolRanges} from '@/hooks/use-history-tool-ranges';
import {useHistoryTools} from '@/hooks/use-history-tools';
import {toolPosition,toolPositionKey,toolReferences} from '@/lib/history-tools';
import {HistoryReadBoundary} from '@/components/history/HistoryReadBoundary';
import {HistoricalTool} from '@/components/history/HistoricalTool';
import {HistoricalToolGroup,HistoricalToolMediaGroups} from '@/components/history/HistoricalToolGroup';
import { VirtualRows, useVirtualRows } from "@/components/VirtualRows";
import { cssTimeMs } from "@/lib/css-time";
import { DraftAlternatives } from "@/components/DraftAlternatives";
import {type Attachment} from "@/lib/term-attachments";
import {agentPresentation,sessionConfiguration} from '@/lib/acp-session';
import {AttachmentDestination} from "@/views/TermFiles";
import {ComposerAttachmentPicker} from "@/views/ComposerAttachmentPicker";
import { raiseKeyboard } from "@/lib/soft-keyboard";
import {ScrollToBottom} from '@/components/ScrollToBottom';
import {ReadFreshness} from '@/lib/read-freshness';
import {useConfirmedSetting} from '@/hooks/use-confirmed-setting';
import {useHistoryPrefetch} from '@/hooks/use-history-prefetch';
import {useSessionDocuments} from '@/hooks/use-session-documents';
import { listenNativeDragDrop } from "@/lib/native-events";
import { awaitChatDraftReceipt, runtimeChatDraftPending, queuedChatDraft, chatDraftOwner, completeChatDraft, discardChatDraft, rememberChatDraft, recoverableChatDrafts, settleChatDraft, subscribeChatDrafts, unconfirmedChatDrafts, type ChatDraft } from '@/lib/chat-drafts';
import {sessionDrafts, syncSessionDrafts, useSessionDraft} from '@/hooks/use-session-draft';
import {useUpdateBlocker} from '@/lib/update-readiness';
import {unifiedSession,AcpHeader,SessionAdd,AcpReadonlyPermission,AcpReadonlyModel} from "@/views/SessionPreferences";
import {AgentInteraction,type InteractionRequest} from "@/components/AgentInteraction";
import {chatAttachment} from "@/api";
import {configOptions,configValueName,type AgentProtocol} from "@/lib/acp-session";
import { useReadingSession, type SessionReading } from "@/hooks/use-session-attention";
import { offerTabAct } from "@/lib/tab-acts";
import { failedNotice, offerNotice, rejoinNotice, type PillNotice } from "@/lib/pill-notices";
import { takeHandOff, askOpenPath, askOpenUrl } from "@/lib/composer-handoff";
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";

import {
  inApp,
  type ChatFrame,
  type Miss,
} from "@/api";
import { AgentContent, CompletedTurnProcessItems } from "@/components/ai-elements/content";
import { AgentActivityDisclosure, AgentConfirmation, AgentPlan, CompletedTurnActivity, type AgentToolData, type AgentPlanEntry } from "@/components/ai-elements/agent";
import { Waiting } from "@/components/RegionState";
import { Button } from "@/components/ui/button";
import {ComposerInput,type ComposerInputHandle} from '@/components/ComposerInput';
import { gui } from "@/gen/catalog";
import { HIDDEN_MS, useHidden } from "@/hooks/use-hidden";
import { useKeysTo } from "@/hooks/use-keys-to";
import { useNarrow } from "@/hooks/use-narrow";
import { useCoarse } from "@/hooks/use-coarse";
import { useChatScroll } from "@/hooks/use-chat-scroll";
import {ConversationComposer} from "@/components/ConversationComposer";
import {ConversationState,ConversationAccessNotice} from '@/components/ConversationAccess';
import {ScrollArea} from "@/components/ScrollArea";
import {useComposerFilePicker} from '@/hooks/use-composer-file-picker';
import { sessionMark } from "@/components/BrandIcons";
import {UserChatMessage} from "@/views/UserChatMessage";
import { ComposerAttachments, ComposerFilePreview, pendingFileSources, usePendingFiles } from "@/views/chat-files";
import { LinkHomeProvider, useKnownFiles, useLinkHome, type LinkHome } from "@/views/linkHome";
import { filesFolderIn, splitAttachments, withAttachments } from "@/lib/paths";
import { Composer, COMPOSER_TEXT, ModeSeat, SendSeat, StopSeat, WhoSeat, type AddOption, type Who } from "@/views/Composer";
import { SessionStatusLine } from "@/components/ai-elements/SessionStatusLine";
import { imeKey } from "@/lib/ime";
import { agentReplies, groupAgentActivity, applyAcpUpdate } from "@/lib/acp-view";
import {FollowUpDelivery} from "@/components/FollowUpDelivery";
import {AgentCommandMenu} from '@/components/AgentCommandMenu';
import {agentCommandUpdate, type AgentCommand} from '@/lib/agent-commands';
import {useAgentCommandCompletion} from '@/hooks/use-agent-command-completion';

import { historyApi } from '@/lib/history-api';
import { HistorySearch } from '@/components/history/HistorySearch';
import { HistoryScrollbar } from '@/components/history/HistoryScrollbar';
import { HistoryTurnRail } from '@/components/history/HistoryTurnRail';
import { turnUsesRecord, type TurnLocation } from '@/lib/history-turns';
import type { FindHit } from '@/lib/history-find-model';
import { historyReader, type HistoryReaderState } from '@/lib/history-reader';
import { EMPTY_HISTORY_WINDOW, HISTORY_CACHE_LIMITS, historyResumeCursor, historyEntries, historyReferences, historyWindowHasRoom } from '@/lib/history-window';
import { turnDiagnostic, type SessionDiagnostic, completedHistoryWork, projectHistory, retainHistoryIdentity, latestHistoryBody, historyContributionPoint, historyContributionPresent, type HistoryContributionPoint, type HistoryItem, type HistoryIdentity } from '@/lib/history-paint';
import {HistoryMessageText} from '@/components/history/HistoryMessageText';
import {historyReadingTop} from '@/lib/history-viewport';
import {HistoryRecordContent} from '@/components/history/HistoryRecordContent';
import type { HistoryRecordRef } from '@/gen/bindings/HistoryRecordRef';
import {emptyHistoryRecords,historyRecordSlots} from '@/lib/history-record-presentation';
import {useRecordTools,recordToolKey} from '@/hooks/use-record-tools';

/** Live control/state waits stay responsive while idle polling backs off. */
const LIVE_MS = 50;
const IDLE_MS = 500;
/** How long one pushed wait is held open with nothing new (`chatWait`):
    in the app, a visible conversation holds one wait at a time instead
    of either beat above, and a frame shows the moment it lands (round
    NET-2, piece 6). */
const WAIT_MS = 1000;
const FAILED_MS_MOST = 5000;
/** One painted item, folded from the protocol's chunks. */
type Item = (
  | import("@/lib/acp-view").AcpPlan
  | import("@/lib/acp-view").AcpCompaction
  | import("@/lib/acp-view").AcpResource
  | { who: "user"; text: string; token?: string }
  | { who: "agent"; text: string }
  | { who: "thought"; text: string }
  | (AgentToolData & { who: "tool" })
  | {
      who: "ask";
      ask: number;
      title: string;
      options: [string, string][];
      /** The option id this ask was answered with, once the host says
          so. `null` while it is still open, `""` for a refusal — the
          three states are three pictures, and "answered with nothing"
          is not the same as "still asking". */
      answer: string | null;
    }
  | SessionDiagnostic
  | { who: "seal" }) & { atMs?: number; historyRecords?:HistoryItem["historyRecords"]; message?:HistoryItem["message"];historyKey?: string; historyEntries?: string[]; displayKey?: string };

/** Canonical pages own all body content. Live paint holds only current
 * optimistic inputs and bounded control notices; unresolved permissions remain actionable. */
type Painting = { past: HistoryItem[]; live: Item[]; projection?: ReturnType<typeof projectHistory> };
/** Source ranges are needed by mounted rows only. A new immutable item array
 * owns a fresh cache, so prepend, trim and same-key message extensions cannot
 * retain bounds from a previous window. Group owners stay live at the caller. */
function historyRowFacts(items: readonly Item[]) {
  const bounds = new Map<number, {start: number | undefined; end: number | undefined}>();
  return (row: {i: number; reference?: HistoryRecordRef}, indices: readonly number[]) => {
    let start: number | undefined, end: number | undefined;
    const include = (from: number | undefined, to: number | undefined) => {
      if (from !== undefined) start = start === undefined ? from : Math.min(start, from);
      if (to !== undefined) end = end === undefined ? to : Math.max(end, to);
    };
    if (row.reference) include(row.reference.start, row.reference.end);
    else for (const index of indices) {
      let range = bounds.get(index);
      if (!range) {
        let first: number | undefined, last: number | undefined;
        const item = items[index];
        for (const part of item?.historyRecords ?? []) {
          const record = part.record;
          if (!record) continue;
          first = first === undefined ? record.start : Math.min(first, record.start);
          last = last === undefined ? record.end : Math.max(last, record.end);
        }
        if (item?.message) {
          first = first === undefined ? item.message.from : Math.min(first, item.message.from);
          last = last === undefined ? item.message.range.block_end : Math.max(last, item.message.range.block_end);
        }
        range = {start: first, end: last};
        bounds.set(index, range);
      }
      include(range.start, range.end);
    }
    return {'data-history-row': '',
      'data-history-entry': row.reference ? `${row.reference.start}:${row.reference.item ?? 0}` : items[row.i]?.historyEntries?.[0],
      'data-history-start': start, 'data-history-end': end};
  };
}

function historyLayoutSettling(instance: ReturnType<typeof useVirtualRows>['virtualizer']) {
  // getVirtualItems refreshes measurements, then applies the held native
  // offset to mounted rows. Compare that first measured row with its original
  // indexed bounds without materializing a snapshot of the whole window.
  const drawn = instance.getVirtualItems().find(row => instance.itemSizeCache.has(row.key));
  const base = drawn && instance.measurementsCache[drawn.index];
  return !!base && base.key === drawn.key && base.start - drawn.start > 1;
}

const BLANK: Painting = { past: [], live: [] };
function boundedLive(items: Item[]): Item[] {
  let transient = 0;
  return items.slice().reverse().filter(item => {
    if (item.who === 'ask' && item.answer === null) return true;
    return ++transient <= 32;
  }).reverse();
}
function acceptHistory(previous: Painting, entries: Parameters<typeof projectHistory>[0], references: Parameters<typeof projectHistory>[1], reset: boolean): Painting {
  const measured=measureRead('history.project',{count:entries.length});
  const projection = projectHistory(entries, references, reset ? undefined : previous.projection);
  measured();
  if (projection === previous.projection) return previous;
  const recorded = new Set(entries.flatMap(entry => entry.frame.kind === 'prompt_recorded' ? [entry.frame.token] : []));
  return { projection, past: retainHistoryIdentity(reset ? [] : previous.past, projection.items),
    live: previous.live.filter(item => item.who !== 'user' || !item.token || !recorded.has(item.token)) };
}

type HistoryTextPoint = { tail: number; sampleFrom: number; sample: string; top: number; entries: string[]; contribution: HistoryContributionPoint | null };
type SavedReading = { before: string; windowEnd: string | null; entry: string; top: number; point: HistoryTextPoint | null };
const readingPlaces=new Map<string,SavedReading>();
const readingKey=(session:string,binding:string)=>JSON.stringify([session,binding]);

function historyTextLength(root: HTMLElement): number {
  const nodes = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let size = 0;
  while (nodes.nextNode()) size += (nodes.currentNode as Text).length;
  return size;
}
function historyTextSlice(root: HTMLElement, from: number, to: number): string {
  const nodes = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let offset = 0, text = '';
  while (nodes.nextNode() && offset < to) {
    const node = nodes.currentNode as Text;
    if (offset + node.length > from) text += node.data.slice(Math.max(0, from - offset), to - offset);
    offset += node.length;
  }
  return text;
}
function historyTextRect(root: HTMLElement, at: number): DOMRect | null {
  const nodes = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let offset = 0;
  while (nodes.nextNode()) {
    const node = nodes.currentNode as Text;
    if (at < offset + node.length) {
      const range = root.ownerDocument.createRange();
      range.setStart(node, at - offset); range.setEnd(node, at - offset + 1);
      return range.getClientRects()[0] ?? null;
    }
    offset += node.length;
  }
  return null;
}
/** A bounded rendered-text point, scoped to the same retained source suffix.
 * The short sample rejects changed Markdown text; it never identifies a message. */
function captureHistoryTextPoint(root: HTMLElement, viewport: HTMLElement, item: HistoryItem, readingY?: number): HistoryTextPoint | null {
  const doc = root.ownerDocument as Document & {
    caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
    caretRangeFromPoint?: (x: number, y: number) => Range | null;
  };
  const bounds = root.getBoundingClientRect(), view = viewport.getBoundingClientRect();
  const top = Math.max(bounds.top, view.top), bottom = Math.min(bounds.bottom, view.bottom);
  const x = (Math.max(bounds.left, view.left) + Math.min(bounds.right, view.right)) / 2;
  const line = parseFloat(getComputedStyle(root).lineHeight);
  const y = Math.max(top, Math.min(bottom - 1, readingY ?? (top + (Number.isFinite(line) ? line / 2 : (bottom - top) / 2))));
  const atPoint = (x: number, y: number) => {
    const position = doc.caretPositionFromPoint?.(x, y);
    const caret = position ? doc.createRange() : doc.caretRangeFromPoint?.(x, y);
    if (position && caret) { caret.setStart(position.offsetNode, position.offset); caret.collapse(true); }
    return caret;
  };
  let caret = atPoint(x, y);
  if (!caret || !root.contains(caret.startContainer) || caret.startContainer.nodeType !== Node.TEXT_NODE) {
    // Short lines can end before the column midpoint. WebKit returns an
    // element caret there; retry inside an actual visible text rectangle.
    const visible = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    while (visible.nextNode()) {
      const node = visible.currentNode;
      if (!node.textContent || !node.parentElement?.closest('[data-md]')) continue;
      const range = doc.createRange(); range.selectNodeContents(node);
      const rect = [...range.getClientRects()].find(rect => rect.height > 0 && rect.bottom > top && rect.top < bottom);
      if (!rect) continue;
      caret = atPoint(rect.left + Math.min(1, rect.width / 2), Math.min(rect.bottom - 1, Math.max(rect.top + rect.height / 2, top + 1)));
      if (caret && root.contains(caret.startContainer) && caret.startContainer.nodeType === Node.TEXT_NODE) break;
    }
  }
  if (!caret) return null;
  if (!root.contains(caret.startContainer) || caret.startContainer.nodeType !== Node.TEXT_NODE) return null;
  const nodes = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let at = 0, textStart = 0, textEnd = 0;
  while (nodes.nextNode()) {
    const node = nodes.currentNode as Text;
    // An end-of-line caret sits AFTER its text node. Keep the anchor on its
    // final glyph rather than the invisible Markdown separator that follows.
    if (node === caret.startContainer) {
      textStart = at; textEnd = at + node.length;
      at += Math.min(caret.startOffset, Math.max(0, node.length - 1)); break;
    }
    at += node.length;
  }
  const length = historyTextLength(root);
  at = Math.min(at, length - 1);
  const rect = at >= 0 ? historyTextRect(root, at) : null;
  if (!rect || !rect.height) return null;
  // Keep the sample inside the actual text run. Crossing <p> boundaries
  // would omit Markdown's newlines and lose its source contribution proof
  // exactly when cache trimming makes a tail-relative fallback insufficient.
  const from = Math.max(textStart, at - 24), to = Math.min(textEnd, at + 24);
  const sample=historyTextSlice(root,from,to), sampleFrom=from-at;
  return { tail: length - at, sampleFrom, sample, top: rect.top - view.top,
    entries: item.historyEntries.slice(), contribution:historyContributionPoint(item,sample,sampleFrom) };
}
/** Search only the mounted bounded card for this short exact DOM sample.
 * Chunking avoids constructing another whole rendered-message string. */
function uniqueHistoryTextSample(root: HTMLElement, sample: string): number | null {
  if(!sample || sample.length>48)return null;
  const nodes=root.ownerDocument.createTreeWalker(root,NodeFilter.SHOW_TEXT);
  let offset=0, carry='', found: number | null=null;
  while(nodes.nextNode()){
    const text=(nodes.currentNode as Text).data;
    for(let start=0;start<text.length;start+=65536){
      const chunk=text.slice(start,start+65536), joined=carry+chunk;
      for(let at=joined.indexOf(sample);at>=0;at=joined.indexOf(sample,at+1)){
        if(found!==null)return null;
        found=offset-carry.length+at;
      }
      offset+=chunk.length;carry=sample.length>1?joined.slice(-(sample.length-1)):'';
    }
  }
  return found;
}
function restoreHistoryTextPoint(root: HTMLElement, viewport: HTMLElement, point: HistoryTextPoint, item: HistoryItem): boolean {
  let at: number;
  if(point.contribution){
    if(!historyContributionPresent(item,point.contribution,point.sample,point.sampleFrom))return false;
    const sampleAt=uniqueHistoryTextSample(root,point.sample);
    if(sampleAt===null)return false;
    at=sampleAt-point.sampleFrom;
  }else{
    // Complex Markdown without proven source mapping retains the original
    // strict suffix fallback; it never substitutes a different contribution.
    const entries=item.historyEntries;
    if (entries.length < point.entries.length || point.entries.some((key, index) => key !== entries[entries.length - point.entries.length + index])) return false;
    at=historyTextLength(root)-point.tail;
  }
  if (at < 0 || historyTextSlice(root, at + point.sampleFrom, at + point.sampleFrom + point.sample.length) !== point.sample) return false;
  const rect = historyTextRect(root, at);
  if (!rect || !rect.height) return false;
  const delta = rect.top - viewport.getBoundingClientRect().top - point.top;
  if (Math.abs(delta) > 0.5) viewport.scrollTop += delta;
  return true;
}

/** One `ToolCallContent`, the protocol's three-tag union. */
type ToolContent = {
  type?: string;
  content?: { type?: string; text?: string };
  path?: string;
  oldText?: string | null;
  newText?: string;
};

type Update = import("@/lib/acp-view").AcpUpdate & {
  sessionUpdate?: string;
  /** **The protocol overloads this key.** On a message chunk it is one
      content block; on a tool call it is a *list* of `ToolCallContent`.
      One field with both shapes, narrowed at each reader, rather than
      two names for one wire key — two names would let a reader take the
      wrong one and get `undefined` rather than a type error. */
  content?: { type?: string; text?: string } | ToolContent[];
  title?: string | null;
  /** `tool_call` and `tool_call_update` both name their call with it. */
  toolCallId?: string;
  kind?: string;
  status?: string;
  /** `tool_call` / `tool_call_update`: what the tool was given and what
      it produced. `content` is the protocol's tagged union — `content`,
      `diff` or `terminal`. */
  rawInput?: unknown;
  rawOutput?: unknown;
  locations?: { path?: string; line?: number }[];
  /** `current_mode_update`: which mode the agent is in. */
  currentModeId?: string;
  /** `plan`: the agent's own list of what it is doing. */
  entries?: { content?: string; status?: string; priority?: string }[];
  /** `usage_update`: how much of the window this conversation holds. */
  used?: number;
  size?: number;
  cost?: { amount?: number; currency?: string } | null;
};

/** This conversation's context reading, if this frame carries one.
    Replaces rather than accumulates: `used` is the whole window's
    occupancy at that moment, so the newest frame is simply the truth
    and adding them up would be a number with no meaning. */
function usageIn(frame: ChatFrame): { used: number; size: number; cost: Cost | null } | null {
  const u = updateOf(frame);
  if (u?.sessionUpdate !== "usage_update") return null;
  // A size of zero is not a reading. The 垫片 will not send one (it
  // reports nothing until the agent tells it the window), but a
  // third-party agent might, and dividing by it paints Infinity%.
  if (typeof u.used !== "number" || typeof u.size !== "number" || u.size <= 0) return null;
  const c = u.cost;
  return {
    used: u.used,
    size: u.size,
    cost:
      c && typeof c.amount === "number"
        ? { amount: c.amount, currency: c.currency ?? "USD" }
        : null,
  };
}

/** The agent's plan, if this frame carries one.
    **Replaces, never appends.** The protocol re-sends the whole list
    every time any entry moves, so keeping the newest is the truth and
    accumulating would paint the same three steps five times over.

    **claude sends none of these**, measured 2026-08-30: its tool list
    on this machine has 128 entries and not one of them is todo-shaped
    (`Task`/`TaskOutput`/`TaskStop` are how it runs subagents, not how
    it plans). An earlier note in this repo said the plan would come
    from a `TodoWrite` tool; there is no such tool here. So this reads a
    frame khor's own 垫片 will never send, for the same reason the title
    does. */
function planIn(frame: ChatFrame): PlanEntry[] | null {
  const u = updateOf(frame);
  if (u?.sessionUpdate !== "plan") return null;
  return (u.entries ?? [])
    .map((e) => ({ content: e.content ?? "", status: e.status ?? "pending" }))
    .filter((e) => e.content);
}

type PlanEntry = AgentPlanEntry;

/** One of the agent's own modes (`SessionMode`). */
type ModeListed = { id: string; name: string; description?: string | null };
/** One value a select offers (`SessionConfigSelectOption`). */
type ValueListed = { value: string; name: string; description?: string | null };
/** Values under a heading (`SessionConfigSelectGroup`). */
type GroupListed = { group: string; name: string; options: ValueListed[] };
/** One option (`SessionConfigOption`): the protocol tags the kind on
    `type` and flattens the kind's fields beside it, so a select has
    `currentValue: string` and `options`, a switch `currentValue: boolean`. */
type OptionListed = {
  id: string;
  name: string;
  description?: string | null;
  category?: string | null;
  type?: string;
  currentValue?: string | boolean;
  options?: (ValueListed | GroupListed)[];
};
/** What the session can be set to and is set to — `ChatFrame::Settings`,
    which the host sends whole on attach and on every change. */
type Settings = {
  correlatedSettings?:boolean;
  modes: { currentModeId: string; availableModes: ModeListed[] } | null;
  options: OptionListed[];
  /** The model id, when the agent said it (khor's shims, in `_meta`;
      the host holds it — `khor_acp::MODEL_META`). */
  model: string | null;
};

/** The settings this frame carries, if it is one. Read loosely — the
    body is the protocol's JSON, and a field this face does not know is
    left where it is rather than refused. */
function settingsIn(frame: ChatFrame): Settings | null {
  if (frame.kind !== "settings") return null;
  const carried = frame.settings;
  if (typeof carried !== "object" || carried === null) return null;
  const s = carried as { modes?: unknown; options?: unknown; model?: unknown; correlatedSettings?: unknown };
  const modes =
    typeof s.modes === "object" && s.modes !== null
      ? (s.modes as { currentModeId?: unknown; availableModes?: unknown })
      : null;
  return {
    modes:
      modes && typeof modes.currentModeId === "string"
        ? {
            currentModeId: modes.currentModeId,
            availableModes: Array.isArray(modes.availableModes)
              ? (modes.availableModes as ModeListed[])
              : [],
          }
        : null,
    correlatedSettings:s.correlatedSettings===true,
    options: configOptions(s.options),
    model: typeof s.model === "string" && s.model.trim() ? s.model.trim() : null,
  };
}

/**
 * The model a conversation runs on, where it can be known: what the host
 * holds (`settings.model`: codex's shim says it when the thread starts,
 * claude's on its first turn), or else the agent's own `model` option —
 * how an agent off the registry names it, when it does — by the value's
 * id, which is the provider's spelling.
 */
function modelOf(settings: Settings | null): string | null {
  if (!settings) return null;
  const o = settings.options.find((x) => x.category === "model" && typeof x.currentValue === "string");
  return typeof o?.currentValue === "string" && o.currentValue ? o.currentValue : settings.model;
}

/** The agent's name as a person knows it: the vendor's product for the
    three khor knows, else the agent's own name for itself. */
function agentName(category: string | null, said: string | null): string | null {
  switch (category) {
    case "claude":
      return gui.vendor_claude;
    case "codex":
      return gui.accounts_provider_codex;
    case "cursor":
      return gui.vendor_cursor;
    default:
      return said?agentPresentation(said).name:category?agentPresentation(category).name:null;
  }
}

/** A select's values, groups opened out, each with the heading it sat
    under (`null` for the ungrouped). */
function valuesOf(o: OptionListed): { heading: string | null; value: ValueListed }[] {
  const out: { heading: string | null; value: ValueListed }[] = [];
  for (const item of o.options ?? []) {
    if ("options" in item && Array.isArray(item.options)) {
      for (const value of item.options) out.push({ heading: item.name, value });
    } else if ("value" in item) {
      out.push({ heading: null, value: item });
    }
  }
  return out;
}

/**
 * A mode's name **inside the menu**, where every listed mode needs one
 * to be picked by — so unlike `modeSaid` the ordinary mode has a word
 * here. Known ids get this face's words (claude's four, codex's three —
 * `codexagent::PRESETS`, whose read-only and full access mean what
 * claude's 只读不改 and 全部自动批准 mean to a person); anything else is
 * the agent's own name for it, and its id when it gave none.
 */
function modeWord(id: string, listed: ModeListed[]): string {
  switch (id) {
    case "default":
      return gui.chat_mode_default;
    case "plan":
    case "read-only":
      return gui.chat_mode_plan;
    case "acceptEdits":
      return gui.chat_mode_accept_edits;
    case "bypassPermissions":
    case "full-access":
      return gui.chat_mode_bypass;
    case "workspace":
      return gui.chat_mode_codex_auto;
    case "auto":
      return gui.chat_mode_claude_auto;
    default:
      return listed.find((m) => m.id === id)?.name ?? id;
  }
}

/** The menu's second line: exactly what the mode asks about and what it
    does not — this face's words for the ids it knows, else the agent's
    own description. */
function modeNote(id: string, listed: ModeListed[]): string | null {
  switch (id) {
    case "default":
      return gui.chat_mode_default_note;
    case "plan":
      return gui.chat_mode_plan_note;
    case "acceptEdits":
      return gui.chat_mode_accept_edits_note;
    case "bypassPermissions":
      return gui.chat_mode_bypass_note;
    case "read-only":
      return gui.chat_mode_codex_read_only_note;
    case "workspace":
      return gui.chat_mode_codex_auto_note;
    case "full-access":
      return gui.chat_mode_codex_full_access_note;
    case "auto":
      return gui.chat_mode_claude_auto_note;
    default:
      return listed.find((m) => m.id === id)?.description ?? null;
  }
}

/**
 * What to say about the mode the agent is in — **and `null` for the
 * ordinary one**, which is the whole design.
 *
 * `default` is what nearly every session is, and a marker that is
 * always there is not a marker (docs/UX.md 角标可归零). The three that
 * do show are the ones where a reader's expectation would otherwise be
 * wrong: one that will not touch a file, and two that will touch one
 * without asking. A mode this face has never heard of is shown as the
 * agent's own word rather than hidden — an unknown mode is still not
 * the default, and「something is different here」is the fact.
 */
function modeSaid(id: string): string | null {
  switch (id) {
    case "default":
    case "":
      return null;
    case "plan":
      return gui.chat_mode_plan;
    case "acceptEdits":
      return gui.chat_mode_accept_edits;
    case "bypassPermissions":
      return gui.chat_mode_bypass;
    case "auto":
      return gui.chat_mode_claude_auto;
    default:
      return id;
  }
}

type Cost = { amount: number; currency: string };

function updateOf(frame: ChatFrame): Update | null {
  if (frame.kind !== "note") return null;
  const carried = frame.update;
  if (typeof carried !== "object" || carried === null) return null;
  const inner = (carried as { update?: unknown }).update;
  return typeof inner === "object" && inner !== null ? (inner as Update) : null;
}

/**
 * Folds one frame into `out`, in place. Answers whether it painted
 * anything — a `Turning` or a `Gone` carries no picture, and a poll
 * that only brought those must not hand React a new array.
 *
 * Items are replaced rather than edited (`{ ...last, text: … }`): the
 * array is what React is given, and an object mutated inside it is a
 * change React has no way to see.
 */
function eat(out: Item[], frame: ChatFrame, paintUser: boolean): boolean {
  if (frame.kind === "ask") {
    const at=out.findIndex(item=>item.who==='ask'&&item.ask===frame.ask),previous=out[at];
    if(previous?.who==='ask'){
      // Reattachment can repeat pending controls. Their identity is the
      // request, and a repeat must never reopen an already answered one.
      if(previous.title===frame.title&&previous.options.length===frame.options.length
        &&previous.options.every(([id,label],index)=>id===frame.options[index][0]&&label===frame.options[index][1]))return false;
      out[at]={...previous,title:frame.title,options:frame.options};return true;
    }
    out.push({
      who: "ask",
      ask: frame.ask,
      title: frame.title,
      options: frame.options,
      answer: null,
    });
    return true;
  }
  if (frame.kind === "answered") {
    // Ask state belongs to the live control stream, including a pending
    // question repeated on attachment. Canonical history carries its body.
    const at = out.findIndex((i) => i.who === "ask" && i.ask === frame.ask);
    const seat = at < 0 ? null : out[at];
    if (seat && seat.who === "ask") {
      out[at] = { ...seat, answer: frame.option ?? "" };
      return true;
    }
    return false;
  }
  // A turn that did not go is the session pill's (NOTICE-BRIEF), not a
  // line of the conversation: the line itself is taken back.
  if (frame.kind === "unsent") return true;
  if (frame.kind === "refused") {
    // A line of the conversation's own, because that is where the
    // person is looking when it happens — and it says which of the two
    // it was: one means wait, the other means the turn is already over.
    const said =
      frame.why === "turn-in-flight"
        ? gui.chat_refused_turn_in_flight
        : frame.why === "setting-refused"
          ? gui.chat_refused_setting
          : frame.why === "no-turn" ? gui.chat_refused_no_turn : frame.why;
    out.push({ who: "sys", text: said });
    return true;
  }
  if (frame.kind === "turn") {
    // 中断 gets a line; the calm endings are the list row's to say.
    const diagnostic = turnDiagnostic(frame.stop);
    if (diagnostic) out.push(diagnostic);
    // The seal stops the next turn's first words running into this
    // turn's last ones. It is filtered out before painting.
    out.push({ who: "seal" });
    return true;
  }
  const u = updateOf(frame);
  if (!u) return false;
  return applyAcpUpdate(out, u, paintUser);
}

/** One poll's worth of frames, folded into the picture. Answers the
    same object when nothing was painted, so React stops there. */
function absorb(paint: Painting, frames: ChatFrame[]): Painting {
  const live = paint.live.slice();
  let moved = false;
  for (const frame of frames) {
    if (frame.kind === 'ask' || frame.kind === 'answered' || frame.kind === 'refused' || frame.kind === 'unsent')
      moved = eat(live, frame, false) || moved;
  }
  if (!moved) return paint;
  return {...paint, live: boundedLive(live)};
}


/** Every session reads bounded canonical pages; hosted sessions also keep a control attachment. */
export function ChatView({
  id,
  still: recorded = false,
  binding,
  watch = true,
  ended = false,
  category = null,
  machine = null,
  home = null,
  cwd = null,
  onReading,
  readOnlyDetail,
  hideComposer = false,
  reportedConfiguration,
  readFault,
  onReadRetry,
}: {
  id: string;
  readOnlyDetail?: ReactNode;
  /** The temporary import preview is a reader, with no composer surface. */
  hideComposer?: boolean;
  reportedConfiguration?: unknown;
  readFault?:string|null;
  onReadRetry?:()=>void;
  onReading?: SessionReading;
  watch?: boolean;
  /** Ended live hosts do not attach. Stored content uses the read-only branch. */
  ended?: boolean;
  /** The machine this conversation runs on, by the name a person reads
      (`SessionRow::home`) — what a file's caption says it is on. */
  home?: string | null;
  cwd?: string | null;
  /** The far machine this conversation lives on — `null` for one held
      here. What a long wait names. */
  machine?: string | null;
  /** The row's vendor (`SessionRow::category`): which mark and which
      name the composer's who seat wears. */
  category?: string | null;
} & ({ still: true; binding: string } | { still?: false; binding?: never })) {
  const still = recorded;
  const annotationHome=useImageAnnotationTarget();
  const [basePaint, setPaint] = useState<Painting>(BLANK);
  const [history, setHistory] = useState<HistoryReaderState | null>(null);
  const historyView = useRef<ReturnType<typeof historyReader> | null>(null);
  const scrollId = useId();
  const seeking = useRef<AbortController | null>(null);
  const scrollArrival = useRef<{ ticket: number; atStart: boolean; reads: number; cursor?: string } | null>(null);
  const cancelScrollSeek = () => {
    seeking.current?.abort();
    seeking.current = null;
    scrollArrival.current = null;
  };
  useEffect(() => cancelScrollSeek, [binding, id]);
  const [historyEpoch, setHistoryEpoch] = useState(0);
  const [historyBinding, setHistoryBinding] = useState<{ id: string; binding: string } | null>(null);
  const sourceBinding = historyBinding?.id === id && (!still || historyBinding.binding === binding) ? historyBinding.binding : null;
  const rangesSnapshot=history?.window.pages.at(-1)?.observation??history?.window.newer;
  const resolvedTools=useHistoryToolRanges(id,sourceBinding,historyEpoch,basePaint.projection,rangesSnapshot,history?.window.pages.at(-1)?.source_bytes);
  const paint=useMemo(()=>resolvedTools?acceptHistory(basePaint,resolvedTools.entries,resolvedTools.references,false):basePaint,[basePaint,resolvedTools]);
  const [findingHistory, setFindingHistory] = useState(false);
  const stopHistorySearch = useRef<(() => void) | null>(null);
  const historyMatch = useRef<Pick<FindHit, "entry" | "before"> | null>(null);
  const [matchedEntry, setMatchedEntry] = useState<string | null>(null);
  const [turnArrival, setTurnArrival] = useState<{ location: TurnLocation; phase: "seek" | "flash" } | null>(null);
  const [turnRecord, setTurnRecord] = useState<HTMLDivElement | null>(null);
  const [turnBubble, setTurnBubble] = useState<HTMLDivElement | null>(null);
  const animatedTurn = useRef<typeof turnArrival>(null);
  const [captureWhy, setCaptureWhy] = useState<string | null>(null);
  const captureNow = useRef<(() => void) | null>(null);
  const historyAnchor = useRef<{ key: string; ticket: number; point: HistoryTextPoint | null } | null>(null);
  const resumeReading=useRef<{saved:SavedReading;ticket:number;requested?:string;positioned?:boolean}|null>(null);

  const [loaded, setLoaded] = useState(false);
  /** The agent's own commands, as of the last frame that carried a set. */
  const [commands, setCommands] = useState<{session: string; list: AgentCommand[]} | null>(null);
  const [gone, setGone] = useState(false);
  // **Why it never opened, in the node's own words, and a way to try
  // again** (round NET-FIX, audit/net.md F9): a machine that cannot be
  // reached used to read 「没有找到这段对话的记录」, as though the
  // conversation did not exist. And while it is being opened, the wait
  // is said (`Waiting`) rather than an empty page.
  const [openWhy, setOpenWhy] = useState<string | null>(null);
  const [openedAt, setOpenedAt] = useState<number | null>(null);
  const attachedChat = useRef<ReturnType<typeof chatAttachment> | null>(null);
  const withChat = <T,>(work: (view: ReturnType<typeof chatAttachment>) => Promise<T>): Promise<T> => {
    const view = attachedChat.current;
    return view?.id === id ? work(view) : Promise.reject(new Error("chat view is not attached"));
  };
  const [attempt, setAttempt] = useState(0);
  // **The tab pill's third seat is this conversation's re-attach**
  // (UX-33): the same attempt its 重试 makes.
  useEffect(() => offerTabAct(id, { kind: "reload", run: () => setAttempt((n) => n + 1) }), [id]);
  const [inTurn, setInTurn] = useState(false);
  const [turnStatus,setTurnStatus]=useState('');
  /** This conversation's own context window, as the agent last reported
      it. `null` until an agent says — never a default: the whole reason
      the 垫片 learns the size instead of tabulating it is that a made-up
      denominator draws a gauge nobody measured. */
  const [usage, setUsage] = useState<{ used: number; size: number; cost: Cost | null } | null>(null);
  /** The agent's plan, as of the last frame that carried one. */
  const [plan, setPlan] = useState<PlanEntry[]>([]);
  /** The mode the agent is in, when it has said. */
  const [mode, setMode] = useState<string | null>(null);
  /** What the session can be set to, as the host last told it —
      `null` until a `settings` frame, which most agents never send. */
  const [controlSettings, setSettings] = useState<Settings | null>(null);
  const configuration=useMemo(()=>sessionConfiguration(reportedConfiguration),[reportedConfiguration]);
  const settings=still?settingsIn({kind:'settings',settings:configuration?.settings}):controlSettings;
  const measuredModel=useRef<string|null>(null);
  const [protocol,setProtocol]=useState<AgentProtocol|null>(null);
  const [inputDelivery,setInputDelivery]=useState<'steer'|'queue'>('steer');
  const [queuedInputs,setQueuedInputs]=useState<{token:string;text:string;attachments:number}[]>([]);
  const inputCapabilityToken=useRef<string|null>(null);
  const [inputSupport,setInputSupport]=useState(false);
  const runtimeInput=inputSupport&&protocol?.khor?.inputDelivery===true;
  const immediateInput=runtimeInput&&protocol?.khor?.steering===true;

  const [interactions,setInteractions]=useState<{ask:number;request:InteractionRequest}[]>([]);
  const [notice,setNotice]=useState<{title:string;message?:string;severity?:string}|null>(null);
  const settingReceipt=useRef<(token:string,error:string|null)=>void>(()=>{});
  const [controlError,setControlError]=useState<string|null>(null);
  const control=(operation:string,payload:Record<string,unknown>={})=>withChat(view => view.control(crypto.randomUUID(),operation,payload)).catch(e=>setControlError(String(e)));
  /** The directory on the conversation's machine its files go to, chosen
      in attachment details. `null` is its receive location.
      Read when the draft is sent; selection does not write to the target. */
  const [into, setInto] = useState<string | null>(null);
  /** The files going along with the line being written (round CHAT,
      `chat-files`): sources stay in the draft until explicit sending,
      and confirmed sends clear only their captured selection. ⚠️ 墓碑:
      `shots` carried pictures as base64 inside the prompt, gated on the
      agent's capabilities; every file is now a path on the machine, and
      a picture also rides inline where the agent takes pictures. */
  const files = usePendingFiles({
    owner:{id,kind:'chat'},beginTransfer:(token,target)=>withChat(view=>view.beginFileTransfer(token,target)),
  }, into, id,machine);
  // The picker edits the same retained draft as the composer. Reopening
  // it must show every already-selected file, not a second empty queue.
  const attachmentSources=pendingFileSources(files.items,machine,home??machine??'会话所在机器');
  const pendingKeyFor=(entry:Attachment)=>files.fileFor(entry)?.key;
  const sendingDraft=useRef(false);
  /** A terminal block handed to the next conversation (roadmap 2.3), as
      `[name, text]`: it rides as the prompt's own text, there being no
      file on any machine to point at. Cleared by sending. */
  const [docs, setDocs] = useSessionDocuments(id, () => {
    const handed = takeHandOff();
    return handed ? [handed] : [];
  });
  /** A turn with attachments on its way: bytes sent and in all, from the
      poll (`ChatBatch.sending`); `null` when nothing is crossing. */
  const [sending, setSending] = useState<[number, number] | null>(null);
  /** Which tool lines are open. **Closed by default and per line**: a
      conversation is read for what was said, and twenty shell commands
      unfolded is a transcript of the machine rather than of the work.
      Keyed by the protocol's own id, so a line keeps its state while
      new frames land above and below it. */
  const [open, setOpen] = useState<Set<string>>(new Set());
  /** Handshake capabilities govern live controls; journal availability
      independently governs whether recorded content can be read. */
  const [facts, setFacts] = useState<{
    /** The agent's own name for itself (ACP `agentInfo`). */
    name: string | null;
    /** The gate on attaching a picture at all. */
    images: boolean;
    /** The gate on attaching a file's contents. */
    embeds: boolean;
  } | null>(null);
  const [text, setText] = useSessionDraft("gui:"+id);
  /** Which line of the "/" menu is under the keyboard. */
  const [pick, setPick] = useState(0);
  // Where the reader is standing, and whether anything landed while they
  // were away. Two facts, not one: leaving the tail is the reader's own
  // doing and needs no announcement, while text arriving behind their
  // back does — and a single flag would have to pick one of those to
  // lie about. Both are cleared by arriving at the bottom, which is the
  // only way this pair can go to zero (docs/UX.md 角标可归零).
  const { scroller, column: chatColumn, away, showReturn, fresh, onScroll, captureDisclosure, toBottom, capturePositionTicket, beginPageLayout, acceptRestoredPosition, following, readingLatest, replyComplete, markReplyComplete } = useChatScroll(paint, true, history?.window.latest !== false);
  const readingCheckpoint=useRef<ReturnType<typeof setTimeout>|null>(null);
  const rememberReading=(precise=true)=>{
    const element=scroller.current;
    if(!sourceBinding||!element||!element.isConnected||element.clientHeight<=0||!history?.loaded||resumeReading.current)return;
    const key=readingKey(id,sourceBinding);
    if(following.current){readingPlaces.delete(key);return;}
    const top=element.getBoundingClientRect().top;
    const node=[...element.querySelectorAll<HTMLElement>('[data-history-key]')].find(node=>node.getBoundingClientRect().bottom>top);
    const item=paint.past.find(item=>(item.displayKey??item.historyKey)===node?.dataset.historyKey);
    if(!node||!item)return;
    const point=precise?captureHistoryTextPoint(node,element,item):null,source=point?.contribution?.entry;
    const page=history.window.pages.find(page=>page.entries.some(entry=>source?entry.key===source:item.historyEntries.includes(entry.key)));
    if(!page)return;
    const entry=source??item.historyEntries.find(key=>page.entries.some(candidate=>candidate.key===key));
    if(!entry)return;
    readingPlaces.delete(key);
    readingPlaces.set(key, { before: historyResumeCursor(history.window, entry) ?? page.newer,
      windowEnd: history.window.newer, entry, top: node.getBoundingClientRect().top - top, point });
    while(readingPlaces.size>64)readingPlaces.delete(readingPlaces.keys().next().value!);
  };
  const preserveTouchReading=()=>{
    const element=scroller.current;
    if(!sourceBinding||!element||!history?.loaded)return;
    const view=element.getBoundingClientRect(),clear=historyReadingTop(element);
    const visible=[...element.querySelectorAll<HTMLElement>('[data-history-key]')].filter(node=>{
      const box=node.getBoundingClientRect();return box.bottom>clear&&box.top<view.bottom;
    });
    const node=visible.find(node=>{
      const item=paint.past.find(item=>(item.displayKey??item.historyKey)===node.dataset.historyKey);
      return item&&(item.who==='agent'||item.who==='thought'||item.who==='user');
    })??visible[0];
    if(node){const ticket=capturePositionTicket();virtualRows.preserveReadingRow(node,()=>capturePositionTicket()===ticket);}
  };
  // A page read keeps its last confirmed window while busy. Record that
  // window even if the final scroll happened during the read, and capture
  // once before React detaches this session's DOM on a tab switch.
  const rememberReadingNow=useRef(rememberReading);rememberReadingNow.current=rememberReading;
  const scheduleReadingCheckpoint=()=>{
    // The pan keeps its cheap keyed-row checkpoint immediately. Full DOM text
    // sampling runs once reading settles, or synchronously before detaching.
    if(readingCheckpoint.current!==null)clearTimeout(readingCheckpoint.current);
    readingCheckpoint.current=setTimeout(()=>{readingCheckpoint.current=null;rememberReadingNow.current();},120);
  };
  useLayoutEffect(()=>()=>{
    if(readingCheckpoint.current!==null)clearTimeout(readingCheckpoint.current);
    readingCheckpoint.current=null;rememberReadingNow.current();
  },[id]);
  const box = useRef<ComposerInputHandle>(null);
  const coarse = useCoarse();
  const narrow = useNarrow();
  // The box takes the keys the moment this pane opens, and any key
  // typed at a button afterwards (`useKeysTo`). Off while there is no
  // box to take them: a recorded conversation has nowhere to speak
  // into, and an ended one has nobody listening.
  useKeysTo(box, !still && !gone);
  /** How long to wait before asking again, and the way to stop waiting. */
  const hidden = useHidden();
  const pace = useRef(IDLE_MS);
  /** The last line handed to the host, until it says what became of it. */
  const sent = useRef("");
  const pollNow = useRef<() => void>(() => {});
  /** The last turn as it went, for 重试 on a turn that did not go. */
  const lastSay = useRef<ChatDraft | null>(null);
  const currentSession = useRef(id);
  currentSession.current = id;
  const reader = useRef<object>({});
  const mounted = useRef(false);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  const composer = useRef({session: id, text, documents: docs, attachments: files.items});
  composer.current = {session: id, text, documents: docs, attachments: files.items};
  useUpdateBlocker("attachments", docs.length > 0 || files.items.length > 0);
  const savedDrafts = useSyncExternalStore(subscribeChatDrafts, () => recoverableChatDrafts(id));
  const composerEmpty = () => {
    const now = composer.current;
    return now.session === id && now.text.length === 0 && now.documents.length === 0 && now.attachments.length === 0;
  };
  const discardDraft = (draft: ChatDraft) => {
    discardChatDraft(id, draft.token, draft.owner);
    sessionDrafts.committed(draft.token);
    syncSessionDrafts();
    setUnsent(was => was?.id === `say:${draft.token}` ? null : was);
  };
  const addDraft = (draft: ChatDraft) => {
    if (!mounted.current || currentSession.current !== id || draft.session !== id || chatDraftOwner(id) !== draft.owner || !recoverableChatDrafts(id).some(entry => entry.draft === draft && entry.reason !== "unconfirmed")) return;
    const now = composer.current;
    const restored = sessionDrafts.ownsEditor(draft.token);
    const next = restored ? sessionDrafts.get(`gui:${id}`) : now.text && draft.text ? `${now.text}\n\n${draft.text}` : now.text || draft.text;
    const documents = [...now.documents, ...draft.documents];
    const offset=!restored&&now.text&&draft.text?now.text.length+2:0;
    const attachments=draft.attachments.map(file=>({...file,mentions:file.mentions?.map(range=>({from:range.from+offset,to:range.to+offset}))}));
    composer.current = {session: id, text: next, documents, attachments: [...now.attachments, ...attachments]};
    sessionDrafts.set(`gui:${id}`, next, true);
    setDocs(documents);
    files.restore(attachments);
    discardDraft(draft);
  };
  const addDraftNow = useRef(addDraft);
  addDraftNow.current = addDraft;
  const emptyComposerNow = useRef(composerEmpty);
  emptyComposerNow.current = composerEmpty;
  /** **A turn that did not go, and the session reconnecting, on its pill**
      (NOTICE-BRIEF): offered by this conversation's id. */
  const [unsent, setUnsent] = useState<PillNotice | null>(null);
  const consideredDrafts = useRef(new Set<string>());
  useEffect(() => {
    if (still || ended) return;
    const retained = new Set(savedDrafts.map(entry => entry.draft.token));
    consideredDrafts.current = new Set([...consideredDrafts.current].filter(token => retained.has(token)));
    for (const {draft, reason} of savedDrafts) {
      if (reason !== "cancelled" || consideredDrafts.current.has(draft.token)) continue;
      consideredDrafts.current.add(draft.token);
      // A former view can archive a late receipt. Its current same-session
      // consumer decides whether the composer is still empty enough to restore.
      const currentTurn = lastSay.current === null || lastSay.current.token === draft.token;
      if (currentTurn && emptyComposerNow.current()) addDraftNow.current(draft);
    }
  }, [savedDrafts, id, still, ended]);
  useEffect(() => (unsent ? offerNotice(id, unsent) : undefined), [id, unsent]);
  const [stall, setStall] = useState<Miss | null>(null);
  const [stallSince, setStallSince] = useState(0);
  useReadingSession(id, loaded && !hidden && !away && !openWhy && !stall, onReading);
  useEffect(() => {
    if (!stall || gone) return;
    return offerNotice(
      id,
      rejoinNotice({
        stall,
        machine: machine ?? null,
        since: stallSince || Date.now(),
      }),
    );
  }, [id, stall, stallSince, gone, machine]);
  /** Says the last turn again, painted as it was the first time. */
  const retryDraft = useRef<(draft: ChatDraft) => void>(() => {});

  useEffect(() => {
    let stopped = false;
    let draftOwner = chatDraftOwner(id);
    const reading = {};
    reader.current = reading;
    setPaint(BLANK);
    setCaptureWhy(null);
    setHistoryBinding(null); setFindingHistory(false); setMatchedEntry(null); historyMatch.current = null;
    setTurnArrival(null);
    setLoaded(false);
    setInteractions([]);setProtocol(null);setNotice(null);setControlError(null);setSettings(null);setUsage(null);setCommands(null);setPick(0);
    let cursor = 0;
    if (ended && !still) {
      // Over, and no record to read: nothing to open and nothing to retry.
      setOpenWhy(null);
      setGone(true);
      return;
    }
    let historyCleanup: (() => void) | null = null;
    let authorityEpisode=false;
    const authorityChanged=()=>{
      authorityEpisode=true;clearHistoryPageCache();
      historyView.current?.invalidate(new Error(gui.history_read_failed));
      setPaint(BLANK);setHistoryBinding(null);setInteractions([]);setOpen(new Set());
      setLoaded(false);setGone(true);setOpenWhy(gui.history_read_failed);
    };
    window.addEventListener('khor:read-authority-changed',authorityChanged);
    const installHistory = (readBinding: string, before?: string) => {
      historyCleanup?.();
      let disposed = false;
      historyAnchor.current = null;
      setHistoryEpoch(epoch => epoch + 1);
      setPaint(previous => ({...previous, past: [], projection: undefined})); setHistory(null); setLoaded(false); setGone(false); setOpenWhy(null);
      if (still) setPlan([]);
      setOpen(new Set()); toBottom();
      const saved=readingPlaces.get(readingKey(id,readBinding));
      resumeReading.current=saved?{saved,ticket:capturePositionTicket()}:null;
      if(saved){following.current=false;readingLatest.current=false;}
      setHistoryBinding({ id, binding: readBinding });
      const source = historyApi(id, readBinding,true);
      let previousPages: HistoryReaderState['window']['pages'] | null = null;
      let previousBusy = false;
      const element = scroller.current;
      const style = element ? getComputedStyle(element) : null;
      // Padding remains even when flex has no space for readable content.
      // Keep this content-box fact separate from scroll/anchor coordinates.
      let contentHeight = element && style
        ? Math.max(0, element.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom)) : 0;
      const view = historyReader(source, state => {
        if (stopped || disposed) return;
        const wasBusy = previousBusy;
        previousBusy = state.busy;
        setHistory(state); setLoaded(state.loaded);
        if(state.authorityChanged&&!authorityEpisode){authorityEpisode=true;window.dispatchEvent(new Event('khor:read-authority-changed'));}
        if (previousPages !== state.window.pages) {
          previousPages = state.window.pages;
          setPaint(previous => acceptHistory(previous, historyEntries(state.window), historyReferences(state.window), state.reset));
          if (state.reset) {
            setFindingHistory(false); setMatchedEntry(null); historyMatch.current = null;
            setTurnArrival(null);
            historyAnchor.current = null;resumeReading.current=null;readingPlaces.delete(readingKey(id,readBinding));
            setHistoryEpoch(epoch => epoch + 1); setOpen(new Set()); toBottom();
          }
        } else if (wasBusy && !state.busy) historyAnchor.current = null;
      }, state => !document.hidden && contentHeight > 0 && (readingLatest.current
        ||state.window.latest&&historyWindowHasRoom(state.window)), {
        schedule: (run, delay) => window.setTimeout(run, delay), cancel: timer => window.clearTimeout(timer),
      }, watch);
      historyView.current = view;
      const visibility = () => {
        if (document.hidden || contentHeight <= 0) {
          stopHistorySearch.current?.(); setFindingHistory(false);
          view.pause();
        }
        else view.resume();
      };
      const observer = new ResizeObserver(entries => {
        const entry = entries.find(entry => entry.target === element);
        if (entry) contentHeight = entry.contentRect.height;
        visibility();
      });
      if (element) observer.observe(element);
      document.addEventListener('visibilitychange', visibility);
      if(saved)void view.at(saved.before);else void view.start(before);
      historyCleanup = () => {
        disposed = true; observer.disconnect();
        document.removeEventListener('visibilitychange', visibility);
        if (historyView.current === view) historyView.current = null;
        void view.dispose().then(result => {
          if (result.failures) console.warn('History cleanup failed', result);
        });
      };
    };
    if (still) {
      if (!binding) { setGone(true); setOpenWhy(gui.content_no_source); return()=>window.removeEventListener('khor:read-authority-changed',authorityChanged); }
      installHistory(binding);
      return () => { stopped = true; historyCleanup?.();window.removeEventListener('khor:read-authority-changed',authorityChanged); };
    }
    const attachment = chatAttachment(id);
    attachedChat.current = attachment;
    let captureToken: string | null = null;
    let wakeVersion = 0;
    let captureVersion = 0;
    let captureTimer: number | null = null;
    let captureFailures = 0;
    let captureTransient = false;
    let captureAwaiting = false;
    let finished = false;
    const retryCapture = () => {
      if (captureTimer !== null || stopped || finished) return;
      captureFailures = Math.min(3, captureFailures + 1);
      captureTimer = window.setTimeout(() => {
        captureTimer = null;
        if (stopped || finished) return;
        if (document.hidden || !scroller.current?.clientHeight) retryCapture();
        else capture(false);
      }, Math.min(5000, 500 * 2 ** captureFailures));
    };
    const capture = (reset = true) => {
      if (captureTimer !== null) { window.clearTimeout(captureTimer); captureTimer = null; }
      if (reset) captureFailures = 0;
      const token = crypto.randomUUID().replaceAll('-', '');
      captureToken = token;
      captureVersion = wakeVersion;
      captureAwaiting = true;
      void attachment.capture(token).catch(error => {
        if (!stopped && captureToken === token) {
          captureAwaiting = false;
          setCaptureWhy(String(error));
        }
      });
    };
    const receiveCapture = (frame: Extract<ChatFrame, {kind: 'captured'}>) => {
      if (stopped || frame.token !== captureToken) return;
      captureAwaiting = false;
      if (frame.result.kind === 'available') {
        if (captureTimer !== null) { window.clearTimeout(captureTimer); captureTimer = null; }
        captureTransient = false; captureFailures = 0; setCaptureWhy(null);
        installHistory(frame.result.binding, frame.result.cursor);
        if (wakeVersion > captureVersion) historyView.current?.wake();
      } else {
        captureTransient = frame.result.reason === 'not_ready';
        setCaptureWhy(gui.history_read_failed);
        if (captureTransient) retryCapture();
      }
    };
    captureNow.current = capture;
    // A self-scheduling wait rather than an interval, because the wait
    // changes length: an interval would have to be torn down and rebuilt
    // to change pace, and two of them briefly overlapping is two polls
    // racing on one cursor.
    let timer: number | null = null;
    let asking = false;
    let retryDelay = 0;
    let retryNotBefore = 0;
    const freshness=new ReadFreshness(Date.now());let observing=false;
    const freshnessTimer=window.setInterval(()=>{
      if(stopped||finished||!observing||document.hidden||!freshness.stale(Date.now()))return;
      setStall(was=>was??{kind:'other',machine:machine??null,raw:'读取暂时中断'});
      setStallSince(since=>since||Date.now());
    },1000);
    const tick = () => {
      if (stopped || finished) return;
      if (timer !== null) {
        window.clearTimeout(timer);
        timer = null;
      }
      // A poll already in the air will schedule the next one itself;
      // calling in on top of it would fork the loop in two.
      if (asking) return;
      const remaining = retryNotBefore - Date.now();
      if (remaining > 0) {
        timer = window.setTimeout(tick, remaining);
        return;
      }
      asking = true;
      let outcome: "live" | "ended" | "failed" = "failed";
      const pushed = inApp && pace.current !== HIDDEN_MS;
      (pushed ? attachment.wait(cursor, WAIT_MS) : attachment.poll(cursor))
        .then((batch) => {
          // Receipts may arrive after this view was switched away. They can
          // settle the original open tab, but never paint or call its old API.
          const recovered = new Map<string, ChatDraft>();
          const retired = batch.gone || batch.frames.some(frame => frame.kind === "send_cancelled" && frame.reconnect);
          const inactive = stopped || currentSession.current !== id || reader.current !== reading;
          const receiptReader = inactive ? reading : undefined;
          for (const frame of batch.frames) {
            if (frame.kind === "send_committed" && draftOwner) {
              completeChatDraft(id, frame.token, draftOwner, receiptReader);
              sessionDrafts.committed(frame.token);
              syncSessionDrafts();
            }
            if (frame.kind === "send_cancelled" || frame.kind === "unsent") {
              if((frame.kind==='unsent'||frame.reconnect)&&runtimeChatDraftPending(id,frame.token,draftOwner)){
                awaitChatDraftReceipt(id,frame.token!,draftOwner!,0);continue;
              }
              const phase = frame.kind === "send_cancelled" ? "cancelled" : "failed";
              const draft = settleChatDraft(id, frame.token, phase, draftOwner, receiptReader);
              const token = draft?.token ?? frame.token;
              if (token) sessionDrafts.failed(token, phase, !!draft);
              if (draft) recovered.set(draft.token, draft);
            }
          }
          for(const frame of batch.frames){
            if(frame.kind!=='control_result'||!draftOwner)continue;
            if(frame.operation==='input_queue'&&Array.isArray(frame.data))for(const item of frame.data){
              if(item&&typeof item.token==='string')queuedChatDraft(id,item.token,draftOwner);
            }
            if(frame.operation!=='input'||!frame.data||typeof frame.data!=='object')continue;
            const status=(frame.data as {status?:string}).status;
            if(status==='queued')queuedChatDraft(id,frame.token,draftOwner);
            if(status==='injected'||status==='sent'||status==='discarded'){
              completeChatDraft(id,frame.token,draftOwner);sessionDrafts.committed(frame.token);syncSessionDrafts();
            }
            if(status==='editing'||status==='cancelled'||status==='failed'){
              const draft=settleChatDraft(id,frame.token,status==='failed'?'failed':'cancelled',draftOwner);
              if(draft){
                sessionDrafts.failed(frame.token,status==='failed'?'failed':'cancelled',true);
                if(status==='editing'&&!inactive)addDraftNow.current(draft);
              }
            }
            if(status==='unconfirmed')awaitChatDraftReceipt(id,frame.token,draftOwner,0);
          }
          if (batch.lost || retired) unconfirmedChatDrafts(id, draftOwner, inactive ? {reader: reading} : undefined);
          if (inactive) return;
          cursor = batch.next;
          setSending(batch.sending_of > 0 ? [batch.sending, batch.sending_of] : null);
          freshness.success(Date.now());
          const held = retired ? null : (batch.stall ?? null);
          setStall((was) => (was && held && was.kind === held.kind && was.raw === held.raw ? was : held));
          setStallSince((t) => (held ? t || Date.now() : 0));
          for (const frame of batch.frames) {
            if (frame.kind !== "send_cancelled" && frame.kind !== "unsent") continue;
            const draft = frame.token ? recovered.get(frame.token) : undefined;
            if (frame.kind === "send_cancelled" && frame.reconnect) setOpenWhy(gui.chat_upload_stopped_reconnect);
            if (draft) {
              const currentTurn = lastSay.current === null || lastSay.current.token === draft.token;
              setPaint(previous => {
                const live = previous.live.filter(item => item.who !== "user" || item.token !== draft.token);
                return live.length === previous.live.length ? previous : {...previous, live};
              });
              if (lastSay.current?.token === draft.token) {
                lastSay.current = null;
                sent.current = "";
                setInTurn(false);
              }
              if (frame.kind === "send_cancelled" && currentTurn && emptyComposerNow.current()) addDraftNow.current(draft);
            }
            if (frame.kind === "unsent") {
              const notice: PillNotice = failedNotice({
                id: `say:${frame.token ?? "legacy"}`,
                miss: frame.miss,
                machine: machine ?? null,
                what: "say",
                retry: () => { if (draft) retryDraft.current(draft); },
                cancel: () => {
                  if (!mounted.current || currentSession.current !== id) return;
                  setUnsent(was => was === notice ? null : was);
                  if (draft && emptyComposerNow.current()) addDraftNow.current(draft);
                },
              });
              // Old/null receipts can explain failure without guessing which
              // newer message or draft they belong to.
              if (!draft) notice.acts = notice.acts.filter(action => action.key === "cancel");
              setUnsent(notice);
            }
          }
          if (batch.lost) capture();
          if (batch.frames.length) {
            const contentChanged = batch.frames.some(frame => frame.kind === 'content_changed' || frame.kind === 'turn');
            if (contentChanged) wakeVersion += 1;
            for (const frame of batch.frames) {
              if (frame.kind === 'captured') receiveCapture(frame);
            }
            if (contentChanged && !historyView.current && captureTransient && !captureAwaiting && !document.hidden && scroller.current?.clientHeight) capture(false);
            let refreshHistory = contentChanged;
            for(const f of batch.frames){
              if(f.kind==='turn'||f.kind==='gone')setInTurn(false);
              if(f.kind==='turning'){setInTurn(true);setTurnStatus('正在处理');}
              if (f.kind === 'turn') {
                setTurnStatus(turnDiagnostic(f.stop)?.text ?? (f.stop.toLowerCase() === 'cancelled' ? '已停止' : '回复完成'));
                if (f.stop === 'EndTurn' || f.stop === 'end_turn') markReplyComplete();
              }
            }
            for (const f of batch.frames) {
              if (f.kind === "agent") {
                setFacts({
                  name: f.name,
                  images: f.images,
                  embeds: f.embeds,
                });
              }
            }
            // A refused line never reached the agent, so this face is
            // not in a turn — and the words are given back rather than
            // retyped. Only into an empty box: whatever was typed in
            // the meantime is newer than this and outranks it.
            if (batch.frames.some((f) => f.kind === "refused" && f.why === "turn-in-flight")) {
              setInTurn(false);
              const back = sent.current;
              sent.current = "";
              if (back) {
                // **Taken back off the screen.** It was painted the
                // moment it was typed, as though it had gone; it did
                // not go, and leaving it there is the transcript
                // claiming this person said something they did not.
                // Only the tail, and only if it is still that line —
                // anything after it belongs to somebody else's turn.
                setPaint((prev) => {
                  const last = prev.live[prev.live.length - 1];
                  if (!last || last.who !== "user" || last.text !== back) return prev;
                  return { ...prev, live: prev.live.slice(0, -1) };
                });
                // And handed back, so it need not be retyped. Only into
                // an empty box: whatever was typed since is newer than
                // this and outranks it.
                setText((now) => (now.trim() ? now : back));
              }
            }
            for (const f of batch.frames) {
              if(f.kind==='capabilities')setProtocol(f.capabilities as AgentProtocol);
              if(f.kind==='elicit')setInteractions(now=>now.some(v=>v.ask===f.ask)?now:[...now,{ask:f.ask,request:f.request as InteractionRequest}]);
              if(f.kind==='elicit_answered')setInteractions(now=>now.filter(v=>v.ask!==f.ask));
              if(f.kind==='gone'){setInteractions([]);setNotice(null);}
              if(f.kind==='control_result'){
                if(f.operation==='set_mode'||f.operation==='set_option')settingReceipt.current(f.token,f.error);
                else if(f.operation==='input_capabilities'){if(f.token===inputCapabilityToken.current)setInputSupport(!f.error&&(f.data as {inputDelivery?:boolean}|null)?.inputDelivery===true);}
                else if(f.operation==='input_queue'&&Array.isArray(f.data))setQueuedInputs(f.data);
                else if(f.operation==='input'){
                  const status=f.data as {status?:string;error?:string}|null;
                  if(status?.error)setControlError(status.status==='unconfirmed'?'未能确认追加消息是否送达，已保留草稿':'未能加入发送队列，已保留草稿');
                  if(status?.status==='sent'||status?.status==='injected')refreshHistory=true;
                }else setControlError(f.error);
              }
              if(f.kind==='note'){
                const u=(f.update as {update?:{sessionUpdate?:string;title?:string;description?:string;severity?:string}})?.update;
                if(u?.sessionUpdate==='notice')setNotice({title:u.title??'',message:u.description,severity:u.severity});
              }
              const list = agentCommandUpdate(updateOf(f));
              if (list) setCommands({session: id, list});
              const u = usageIn(f);
              if (u) setUsage(u);
              const pl = planIn(f);
              if (pl) { setPlan(pl); refreshHistory = true; }
              const u2 = updateOf(f);
              if(u2?.sessionUpdate==='compaction_update')setUsage(null);
              if (u2?.sessionUpdate === "current_mode_update" && u2.currentModeId) {
                setMode(u2.currentModeId);
              }
              const st = settingsIn(f);
              if(st){const model=modelOf(st);if(measuredModel.current!==null&&measuredModel.current!==model)setUsage(null);measuredModel.current=model;setSettings(st);}
            }
            if (refreshHistory) historyView.current?.wake();
            setPaint((prev) => absorb(prev, batch.frames));
          }
          if (retired) {
            if (captureTimer !== null) { window.clearTimeout(captureTimer); captureTimer = null; }
                    setGone(true);
          }
          outcome = retired ? "ended" : "live";
        })
        .catch(() => {
          freshness.failure();
          // A failed wait may return immediately; it has not paid a beat.
        })
        .finally(() => {
          asking = false;
          if (stopped) return;
          finished = outcome === "ended";
          if (finished) return;
          retryDelay = outcome === "failed"
            ? Math.min(FAILED_MS_MOST, retryDelay === 0 ? LIVE_MS * 2 : retryDelay * 2)
            : 0;
          const nextPace = document.hidden ? HIDDEN_MS : pace.current;
          const nextPushed = inApp && nextPace !== HIDDEN_MS;
          const after = Math.max(retryDelay, nextPushed ? 0 : nextPace);
          // Pace/visibility kicks must not bypass an outstanding failure wait.
          retryNotBefore = retryDelay > 0 ? Date.now() + retryDelay : 0;
          timer = window.setTimeout(tick, after);
        });
    };
    pollNow.current = tick;
    // An unreachable host is an over conversation, not an error of this
    // pane's own: the host holds the agent, so no host means no one to
    // talk to (`gui_host` — the host file's pids are one process).
    setProtocol(null);setInputSupport(false);inputCapabilityToken.current=null;setQueuedInputs([]);
    setGone(false);
    setOpenWhy(null);
    setOpenedAt(Date.now());
    attachment.open()
      .then((fresh) => {
        if (stopped) return;
        setOpenedAt(null);observing=true;freshness.success(Date.now());
        draftOwner ??= chatDraftOwner(id);
        if (fresh) {
          unconfirmedChatDrafts(id, draftOwner, {reader: reading, except: true});
          if (lastSay.current?.reader !== reading) {
            lastSay.current = null;
            sent.current = "";
            setInTurn(false);
            setSending(null);
          }
        }
        const inputToken=crypto.randomUUID();inputCapabilityToken.current=inputToken;
        // An old core rejects this operation before it can silently ignore
        // chat_say.delivery. Do not offer runtime sends without its receipt.
        void attachment.control(inputToken,'input_capabilities',{}).catch(()=>{});
        capture();
        tick();
      })
      .catch((e: unknown) => {
        if (stopped) return;
        setOpenedAt(null);
        setOpenWhy(String((e as { message?: string })?.message ?? e));
        setGone(true);
      });
    return () => {
      stopped = true;window.clearInterval(freshnessTimer);
      if (timer !== null) window.clearTimeout(timer);
      if (captureTimer !== null) window.clearTimeout(captureTimer);
      window.removeEventListener('khor:read-authority-changed',authorityChanged);
      if (captureNow.current === capture) captureNow.current = null;
      pollNow.current = () => {};
      if (attachedChat.current === attachment) attachedChat.current = null;
      historyCleanup?.();
      void attachment.dispose().then(result => {
        if (result.failures) console.warn("Chat attachment cleanup failed", result);
      });
    };
  }, [binding, id, still, ended, attempt, watch, markReplyComplete]);

  useEffect(()=>{
    const element=dropBox.current as (HTMLDivElement&{__find?:()=>boolean})|null;
    if(!element||!sourceBinding)return;
    const find=()=>{setFindingHistory(true);return true;};
    element.__find=find;
    return()=>{if(element.__find===find)delete element.__find;};
  },[sourceBinding]);
  useLayoutEffect(()=>{
    const pending=resumeReading.current,element=scroller.current;
    if(!pending||!element||element.clientHeight<=0||!history?.loaded||history.busy||history.error)return;
    if(capturePositionTicket()!==pending.ticket){resumeReading.current=null;return;}
    const item=paint.past.find(item=>item.historyEntries.includes(pending.saved.entry));
    if(!pending.positioned&&resumeIndex>=0){
      pending.positioned=true;
      acceptRestoredPosition(pending.ticket,()=>virtualRows.virtualizer.scrollToIndex(resumeIndex,{align:"center",behavior:"instant"}));
    }
    const node=[...element.querySelectorAll<HTMLElement>('[data-history-key]')].find(node=>node.dataset.historyKey===(item?.displayKey??item?.historyKey));
    // A short wire page can contain only the saved picture or paragraph.
    // Restore enough of the previously visible window to place it at its
    // saved height. Stop at the old boundary or as soon as the reader moves.
    const cursor = history.window.newer;
    const roomBelow = element.scrollHeight - element.clientHeight - element.scrollTop;
    const needsRoom = !node || node.getBoundingClientRect().top - element.getBoundingClientRect().top - pending.saved.top > roomBelow + 1;
    if (needsRoom && cursor && cursor !== pending.saved.windowEnd && cursor !== pending.requested
      && !history.window.latest && historyWindowHasRoom(history.window)) {
      pending.requested = cursor;
      if (historyView.current?.newer(() => resumeReading.current === pending && capturePositionTicket() === pending.ticket)) return;
    }
    // History can be ready before the virtualizer attaches and mounts its
    // first row. Keep this checkpoint until that layout actually exists.
    if(!node||!item)return;
    virtualRows.preserveReadingRow(node,()=>capturePositionTicket()===pending.ticket);
    if(!virtualRows.readingRowReady(node))return;
    acceptRestoredPosition(pending.ticket,()=>{
      // The measured paragraph now owns the final offset, replacing any
      // coarse index alignment still pending in the virtualizer.
      virtualRows.virtualizer.scrollToOffset(element.scrollTop,{align:"start",behavior:"instant"});
      if(!pending.saved.point||!restoreHistoryTextPoint(node,element,pending.saved.point,item))element.scrollTop+=node.getBoundingClientRect().top-element.getBoundingClientRect().top-pending.saved.top;
    });
    resumeReading.current=null;
  });
  const jumpHistoryMatch = (hit: Pick<FindHit, "entry" | "before">) => {
    cancelScrollSeek();
    resetHistoryPrefetch();
    following.current = false; readingLatest.current = false;
    historyAnchor.current = null;
    setTurnArrival(null);
    historyMatch.current = hit; setMatchedEntry(hit.entry);
    if(!items.some(item=>item.historyEntries?.includes(hit.entry)))void historyView.current?.around(hit.before);
  };

  const loadHistoryPage = (direction: 'older' | 'newer', preserveLatest: boolean, stillWanted: () => boolean) => {
    const beforeCommit = () => {
      if (!stillWanted()) return false;
      historyAnchor.current = null;
      const element = scroller.current;
      if (element && !preserveLatest) {
        // Sample the DOM the user is reading when the IO completes. The
        // initiating gesture may already have moved on by several lines.
        const ticket = beginPageLayout();
        const view = element.getBoundingClientRect();
        const clear = historyReadingTop(element);
        const nodes = [...element.querySelectorAll<HTMLElement>('[data-history-key]')];
        const first = nodes.find(node => node.getBoundingClientRect().bottom > clear);
        if (first?.dataset.historyKey) {
          virtualRows.preserveReadingRow(first, () => capturePositionTicket() === ticket);
          historyAnchor.current = { key: first.dataset.historyKey, ticket, point: null };
        }
        const firstBottom = first?.getBoundingClientRect().bottom ?? view.bottom;
        const middle = Math.min(clear + (view.bottom - clear) / 2, firstBottom - 1);
        for (const y of [middle, ...[.35, .65, .2, .8].map(f => clear + (view.bottom - clear) * f)]) {
          const node = nodes.find(candidate => {
            const bounds = candidate.getBoundingClientRect();
            return bounds.top <= y && bounds.bottom > y;
          });
          const key = node?.dataset.historyKey;
          const item = key && paint.past.find(item => (item.displayKey ?? item.historyKey) === key);
          if (!node || !key || !item) continue;
          const point = captureHistoryTextPoint(node, element, item, y);
          if (!point) continue;
          if (point.contribution || !historyAnchor.current?.point) {
            // The text point may belong to a later message than the first
            // visible tool row. Keep one reading row for both text and size
            // compensation when that preceding activity finishes measuring.
            virtualRows.preserveReadingRow(node, () => capturePositionTicket() === ticket);
            historyAnchor.current = { key, ticket, point };
          }
          if (point.contribution) break;
        }
      }
      return true;
    };
    const request = historyView.current?.[direction](beforeCommit);
    if (request && !preserveLatest) { following.current = false; readingLatest.current = false; }
    return !!request;
  };

  // A short positioned page can expose both edges. Let the selected bubble
  // arrive and finish its highlight before either edge requests another page.
  const {reset:resetHistoryPrefetch,waiting:historyEdgeLoading} = useHistoryPrefetch(scroller,turnArrival ? null : history,(preserve,current)=>loadHistoryPage('older',preserve,current),current=>loadHistoryPage('newer',false,current),readingLatest,
    () => {
      const instance=virtualRows.virtualizer, pane=scroller.current;
      const settling=historyLayoutSettling(instance);
      const position = {top: (instance.scrollOffset ?? pane?.scrollTop ?? 0), bottom: instance.getDistanceFromEnd(),settling};
      const last = timeline.at(-1);
      // One paragraph can retain its display key and height while a page
      // adds an older prefix and evicts its tail. Source entries still prove
      // that readable content arrived, so that response cannot buy more pages.
      return {...position, firstRow: readingRows[0] ?? timeline[0]?.key,
        lastRow: last?.reference ? last.key : last ? items[last.i].historyEntries?.at(-1) ?? last.key : undefined};
    },direction=>historyView.current?.prefetch(direction));

  const latestBody = useMemo(() => history
    ? latestHistoryBody(paint.past, historyEntries(history.window)) : null, [paint.past, history?.window]);

  // The paces, and one rule covering all of them: **a shorter pace has
  // to take effect at once, a longer one never does.** Waiting out a
  // whole gap to notice a turn started hands back the latency the fast
  // pace exists to remove, and the same is true of coming back to a
  // window that has been dawdling at ten seconds. Slowing down needs no
  // kick — the wait already in flight is the last fast one, and the next
  // is scheduled at the new length.
  //
  // **That is what makes this able to go back to zero**: nothing
  // remembers a pace, it is read fresh at each scheduling, so a state
  // that has gone away simply stops being read.
  useEffect(() => {
    const next = hidden ? HIDDEN_MS : inTurn ? LIVE_MS : IDLE_MS;
    const shorter = next < pace.current;
    pace.current = next;
    if (shorter) pollNow.current();
  }, [inTurn, hidden]);

  const canConfirm = !still && !gone;
  const pendingAsks = useMemo(() => paint.live.filter(item => item.who === "ask" && item.answer === null), [paint.live]);
  const awaitingConfirmation = canConfirm && (pendingAsks.length > 0 || interactions.length > 0);
  const delivery=(immediateInput&&inputDelivery==='steer'&&!awaitingConfirmation&&!text.trimStart().startsWith('/'))?'steer':'queue';

  /** A paste: the files on the clipboard go along with the line. */
  const takePaste = (e: React.ClipboardEvent) => {
    const wanted = [...e.clipboardData.items]
      .filter((i) => i.kind === "file")
      .map((i) => i.getAsFile())
      .filter((f): f is File => f !== null);
    if (wanted.length === 0) return;
    e.preventDefault();
    files.addFiles(wanted);
  };
  /** ＋'s picker: any file, several at once — on a phone the system's own
      sheet (photos, the camera, Files), on a Mac the open panel. */
  const picker = useRef<HTMLInputElement>(null);
  /** Files can go along while there is somebody to say them to. */
  const canAttach = !still && !gone;
  const outer = useLinkHome();
  // **The conversation's files folder is painted too** (round CHAT item
  // 2): what the agent says about a file it was handed names it there,
  // outside any project. Found from the paths already said.
  const folder = useMemo(() => {
    for (const i of [...paint.past, ...paint.live]) {
      const f = "text" in i ? filesFolderIn(i.text) : null;
      if (f) return f;
    }
    return null;
  }, [paint]);
  const inFolder = useKnownFiles(home ?? "", folder ?? "");
  const chatHome = useMemo<LinkHome>(() => {
    const base: LinkHome = outer ?? {
      machine: home ?? machine ?? "", root: "", known: () => false,
      see: () => {}, open: () => {},
    };
    const target = home ?? base.machine;
    return {
      ...base,
      open: (abs, line) => askOpenPath(target, abs, false, line),
      openPage: url => askOpenUrl(target, url),
      more: folder === null ? undefined : { root: folder, known: inFolder.known, see: inFolder.see },
    };
  }, [outer, home, machine, folder, inFolder.known, inFolder.see]);
  const openFile = useCallback((abs: string) => chatHome.open(abs, null), [chatHome]);
  const dropBox = useRef<HTMLDivElement>(null),composerColumn=useRef<HTMLDivElement>(null);
  const attachmentPanel=useComposerFilePicker({field:()=>box.current?.element,scope:id,active:watch});
  useEffect(()=>{if(files.items.some(file=>file.path===null&&(!file.transfer||file.transfer.state==='awaiting'))&&!attachmentPanel.open)attachmentPanel.show();},[files.items,attachmentPanel.open,attachmentPanel.show]);
  const [dropping, setDropping] = useState(false);
  // **In the app a drop is tauri's**, which hands over the real paths
  // (the HTML5 drop never fires with anything useful there; the terminal
  // pane's note): files this device has, put on the conversation's
  // machine like any other (`chat_put_paths`). The position is checked
  // against this pane's box, the event being the window's.
  useEffect(() => {
    if (!inApp || !canAttach) return;
    return listenNativeDragDrop((e) => {
      const box = dropBox.current?.getBoundingClientRect();
      if (e.payload.type === "leave" || !box) {
        setDropping(false);
        return;
      }
      // Physical pixels, the page's box is CSS ones.
      const x = e.payload.position.x / devicePixelRatio;
      const y = e.payload.position.y / devicePixelRatio;
      const over = x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
      if (e.payload.type !== "drop") {
        setDropping(over);
        return;
      }
      setDropping(false);
      if (over && e.payload.paths.length > 0) files.addLocalPaths(e.payload.paths);
    });
    // `files`' adders are fresh closures each render; the subscription
    // is per conversation, and the adders read only setters and `id`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, canAttach]);
  /** The agent's own settings, in its own words, for ＋'s menu. The
      change is asked of the host and the control follows the answer
      (`settings` frame), never its own press. */
  const confirmedSettings=new Map<string,string|boolean>((settings?.options??[]).map(option=>[option.id,option.currentValue as string|boolean]));
  if(settings?.modes)confirmedSettings.set('mode:',settings.modes.currentModeId);
  const settingRequest=useConfirmedSetting(confirmedSettings,id);
  settingReceipt.current=settingRequest.receipt;
  const requestOption=(token:string,option:string,value:string|boolean)=>withChat(view=>settings?.correlatedSettings
    ?view.control(token,'set_option',{option,value}):view.setOption(option,value));
  const requestMode=(token:string,mode:string)=>withChat(view=>settings?.correlatedSettings
    ?view.control(token,'set_mode',{mode}):view.setMode(mode));
  const addOptions: AddOption[] = (settings?.options ?? []).map((o) =>
    o.type === "boolean"
      ? {
          kind: "switch",
          id: o.id,
          category: o.category,
          name: o.name,
          note: o.description ?? null,
          on: o.currentValue === true,
          onToggle: () => settingRequest.request({correlated:settings?.correlatedSettings,key:o.id,value:o.currentValue!==true,name:o.name,run:token=>requestOption(token,o.id,o.currentValue!==true)}),
        }
      : {
          kind: "values",
          id: o.id,
          category: o.category,
          name: o.name,
          note: o.description ?? null,
          current: String(o.currentValue ?? ""),
          values: valuesOf(o).map((v) => ({
            value: v.value.value,
            name: v.value.name,
            note: v.value.description ?? null,
            heading: v.heading,
          })),
          onPick: (v) => settingRequest.request({correlated:settings?.correlatedSettings,key:o.id,value:v,name:o.name,run:token=>requestOption(token,o.id,v)}),
        },
  );
  /** Who is answering, for the capsule's who seat. */
  const modelOption=settings?.options.find(option=>option.category==='model');
  const who: Who = {
    Mark: sessionMark("gui", category),
    name: agentName(category, facts?.name ?? null),
    model: modelOption ? configValueName(modelOption) : modelOf(settings),
    usage: usage ? { used: usage.used, size: usage.size } : null,
  };
  /** The mode: a menu where the agent offers modes; the word alone where
      it only reports one that is not the ordinary one; nothing else. */
  const configMode = addOptions.find((o): o is Extract<AddOption,{kind:'values'}> => o.kind==='values' && o.category==='mode');
  const settingsLocked = gone || still || settingRequest.pending;
  const legacyModes=settings?.modes;
  const modeId=configMode?.current ?? legacyModes?.currentModeId ?? mode;
  const provider=agentPresentation((category || protocol?.agentInfo?.name || facts?.name || '').replace(/^@agentclientprotocol\//,'')).name;
  const advertisedModes:ModeListed[]=configMode
    ? configMode.values.map(v=>({id:v.value,name:v.name,description:v.note}))
    : legacyModes?.availableModes ?? [];
  const permissionChoice=(id:string)=>{
    if(provider==='Codex'){
      switch(id){
        case 'read-only': return {id,name:gui.chat_access_ask,note:gui.chat_access_ask_note};
        case 'workspace':
        case 'workspace-write': return {id,name:gui.chat_access_workspace,note:gui.chat_access_workspace_note};
        case 'agent': return {id,name:gui.chat_access_review,note:gui.chat_access_review_note};
        case 'full-access':
        case 'agent-full-access': return {id,name:gui.chat_access_full,note:gui.chat_access_full_note};
      }
    }
    if(provider==='Claude' || !configMode){
      return {id,name:modeWord(id,advertisedModes),note:modeNote(id,advertisedModes)};
    }
    const reported=advertisedModes.find(m=>m.id===id);
    return {id,name:reported?.name??id,note:reported?.description??null};
  };
  const currentPermission=modeId ? permissionChoice(modeId) : null;
  const modeSeat = currentPermission && (legacyModes || configMode || modeSaid(currentPermission.id)) ? (
    <ModeSeat current={currentPermission.id} word={currentPermission.name} currentNote={currentPermission.note} disabled={settingsLocked}
      choices={advertisedModes.map(m=>permissionChoice(m.id))}
      onPick={configMode?.onPick ?? (legacyModes ? v=>settingRequest.request({correlated:settings?.correlatedSettings,key:"mode:",value:v,name:"执行权限",run:token=>requestMode(token,v)}) : undefined)}/>
  ) : null;

  const issueDraft = (draft: ChatDraft) => {
    withChat(view => view.id === draft.session ? view.say(draft.full, [...draft.images], [...draft.documents], draft.token, draft.delivery) : Promise.reject(new Error("draft belongs to another session"))).catch(() => {
      awaitChatDraftReceipt(draft.session, draft.token, draft.owner);
      if (mounted.current && currentSession.current === draft.session && reader.current === draft.reader && lastSay.current?.token === draft.token && !draft.delivery) setInTurn(false);
    });
  };
  const hasComposerContent=!!text.trim()||files.items.length>0||docs.length>0;
  // The host publishes agent facts after opening. Older hosts set needs_login
  // for every advertised sign-in method, even on authenticated sessions.
  const canSend=hasComposerContent&&!still&&!gone&&(!inTurn&&!awaitingConfirmation||runtimeInput)&&files.ready&&facts!==null;
  const say = async () => {
    const line = text.trim();
    const followUp=inTurn||awaitingConfirmation;
    if (!canSend||sendingDraft.current) return false;
    sendingDraft.current=true;setControlError(null);
    const reading=reader.current;
    const editing=sessionDrafts.current(`gui:${id}`);
    const token=crypto.randomUUID();
    sessionDrafts.begin(`gui:${id}`,token,editing?.text===text?editing.id:null);
    let prepared:typeof files.items;
    try{prepared=await files.prepare();}
    catch(error){sessionDrafts.failed(token);setControlError(String(error));sendingDraft.current=false;return false;}
    sendingDraft.current=false;
    if(!mounted.current||currentSession.current!==id||reader.current!==reading){sessionDrafts.failed(token);return false;}
    const owner = chatDraftOwner(id);
    if (!owner) {sessionDrafts.failed(token);return false;}
    const placed = prepared.filter(file => file.path !== null);
    const full = withAttachments(line, placed.map(file => file.path as string));
    const images = facts?.images ? placed.flatMap(file => file.inline ? [file.inline] : []) : [];
    const draft = rememberChatDraft({owner, reader: reader.current, session: id, token, text, full, images, documents: docs, attachments: prepared, ...(followUp?{delivery}:{})});
    if (!draft) {sessionDrafts.failed(token);return false;}
    if (placed.length > 0 && box.current?.element) raiseKeyboard(box.current.element);
    composer.current = {session: id, text: sessionDrafts.get(`gui:${id}`),
      documents: composer.current.documents.filter(document=>!docs.includes(document)),
      attachments: composer.current.attachments.filter(item=>!prepared.some(sent=>sent.key===item.key))};
    if(!followUp)setInTurn(true);
    for(const item of prepared)files.remove(item.key);
    setDocs(current=>current.filter(document=>!docs.includes(document)));
    if(!followUp){
    setPaint(previous => ({...previous, live: boundedLive([...previous.live, {who: "user", text: full, token: draft.token, atMs: Date.now()}])}));
    sent.current = line;
    lastSay.current = draft;
    }
    else awaitChatDraftReceipt(id,draft.token,owner,60000);
    setUnsent(null);
    issueDraft(draft);
    return true;
  };
  retryDraft.current = previous => {
    if (!mounted.current || currentSession.current !== id || previous.session !== id || inTurn || gone) return;
    const owner = chatDraftOwner(id);
    if (!owner || owner !== previous.owner || !recoverableChatDrafts(id).some(entry => entry.draft === previous && entry.reason === "failed")) return;
    const draft = rememberChatDraft({...previous, owner, reader: reader.current, token: crypto.randomUUID()});
    if (!draft) return;
    sessionDrafts.retry(previous.token, draft.token);
    discardChatDraft(id, previous.token, previous.owner);
    setInTurn(true);
    setPaint(paint => ({...paint, live: boundedLive([...paint.live, {who: "user", text: draft.full, token: draft.token, atMs: Date.now()}])}));
    sent.current = draft.text.trim();
    lastSay.current = draft;
    setUnsent(null);
    issueDraft(draft);
  };

  // Announced slash commands and explicit skill names share the same editor.
  const commandMenuId=useId();
  const commandCompletion = useAgentCommandCompletion({scope: id,
    commands: commands?.session === id ? commands.list : [], text, onChange: setText, input: box,
    enabled: !awaitingConfirmation || runtimeInput,
    references: canAttach && !files.busy && !attachmentPanel.open ? {machine: machine ?? '', root: cwd ?? '', from: machine,
      shown: home ?? machine ?? '会话所在机器', selected: attachmentSources,fileFor:files.fileFor, onChoose: (entry, replaced) => {
        for (const child of replaced) {const key = pendingKeyFor(child); if (key) files.remove(key);}
        return files.addSources([entry])[0];
      },onRemove:entry=>{const key=pendingKeyFor(entry);if(key)files.remove(key);}} : undefined});
  const menu = commandCompletion.choices;
  const complete = (name: string) => {
    commandCompletion.choose(name);
    setPick(0);
  };

  // The past then the live half, with the seals dropped. Recomputed
  // only when the picture actually moved — `absorb` answers the same
  // object otherwise, so a poll that brought nothing paintable stops
  // here rather than walking the list again.
  const rawItems = useMemo(
    () =>
      [...paint.past, ...paint.live].filter(
        (i): i is Exclude<Item, { who: "seal" }> => i.who !== "seal" && !(canConfirm && i.who === "ask" && i.answer === null),
      ),
    [paint, canConfirm],
  );
  const sourceReferences=useMemo(()=>paint.projection?.references??[],[paint.projection]);
  const recordOwner=JSON.stringify([id,sourceBinding,historyEpoch]);
  const emptyRecords = useMemo(emptyHistoryRecords, [recordOwner]);
  const recordTools=useRecordTools(recordOwner,sourceReferences,open);
  const toolSnapshot=history?.window.pages.at(-1)?.observation??history?.window.newer;
  const {tools:toolIndex,unavailable:toolIndexUnavailable,pending:toolIndexPending}=useHistoryTools(id,sourceBinding,toolSnapshot,historyEpoch,rawItems,history?.window.pages.at(-1)?.source_bytes);
  const items=useMemo(()=>rawItems.map(item=>{
    if(item.who!=='tool'||!item.historyRecords?.length)return item;
    const patched={...item,...recordTools.patches.get(item.id)};
    const ref=toolReferences(item).at(-1),sourceTool=(ref&&toolIndex.get(toolPositionKey(toolPosition(ref))))??patched.sourceTool;
    return sourceTool?{...patched,sourceTool,title:sourceTool.summary.title,kind:sourceTool.summary.kind,status:sourceTool.summary.status}:patched;
  }),[rawItems,toolIndex,recordTools.patches]);
  const attachments=useMemo(()=>messageAttachments(items),[items]);
  const activity = useMemo(() => groupAgentActivity(items), [items]);
  const previousActivityRows=useRef<{epoch:number;rows:HistoryIdentity[]}>({epoch:historyEpoch,rows:[]});
  const activityRows=useMemo(()=>retainHistoryIdentity(
    previousActivityRows.current.epoch===historyEpoch?previousActivityRows.current.rows:[],
    [...activity.groups].map(([index,group])=>{
      const members=group.indices.map(i=>{
        const item=items[i];return item.who==='tool'?`tool:${item.id}`:item.who==='ask'?`ask:${item.ask}`:item.historyKey??`live:${i}`;
      });
      return {index,who:group.kind,historyKey:`${group.kind}:${members[0]}`,historyEntries:members};
    })),[activity,items,historyEpoch]);
  useLayoutEffect(()=>{previousActivityRows.current={epoch:historyEpoch,rows:activityRows};},[activityRows,historyEpoch]);
  const activityRowKeys=useMemo(()=>new Map(activityRows.map(row=>[row.index,row.displayKey])),[activityRows]);
  const awaitingReply = inTurn && !still && history?.window.latest === true;
  const { processKeys, latestReplyKey } = useMemo(() => {
    const { process, latest } = agentReplies(paint.projection?.steps ?? paint.past, awaitingReply);
    return {
      processKeys: new Set([...process].flatMap(item => "historyKey" in item ? [item.historyKey] : [])),
      latestReplyKey: latest && "historyKey" in latest ? latest.historyKey : undefined,
    };
  }, [paint.projection, paint.past, awaitingReply]);
  const [openedActivities, setOpenedActivities] = useState<ReadonlyMap<string, boolean>>(new Map());
  const completeToolWindow=toolIndexUnavailable&&!!history?.loaded&&!history.window.older&&history.window.latest&&sourceReferences.length===0;
  const existingMedia=useMemo(()=>items.flatMap(item=>item.who==='resource'?[item]:[]),[items]);
  const originalToolIds=useMemo(()=>new Set(items.flatMap(item=>item.who==='tool'?[item.id]:[])),[items]);
  const recordSlots=useMemo(()=>historyRecordSlots(items,sourceReferences),[items,sourceReferences]);
  const [openedWork, setOpenedWork] = useState<ReadonlyMap<string, boolean>>(new Map());
  // Only a checkpoint inside foldable work changes the row grouping. Ordinary
  // wheel movement must not replace the timeline and remeasure its whole tail.
  const foldable = useMemo(() => {
    const entries = new Set<string>();
    const turns: { indices: number[]; elapsed?: number }[] = [];
    const work = paint.projection && completedHistoryWork(paint.projection.steps);
    if (!work?.length) return {entries, turns};
    const positions = new Map(items.map((item, index) => [item.historyKey, index]));
    for (const turn of work) {
      const indices = turn.keys.map(key => positions.get(key) ?? -1);
      if (indices.some(index => index < 0 || recordSlots[index]?.length)) continue;
      turns.push({indices, elapsed: turn.elapsed});
      for (const index of indices) {
        for (const entry of items[index].historyEntries ?? []) entries.add(entry);
      }
    }
    return {entries, turns};
  }, [paint.projection, items, recordSlots]);
  const checkpoint = away && sourceBinding ? readingPlaces.get(readingKey(id,sourceBinding))?.entry : undefined;
  const readingEntry = checkpoint && foldable.entries.has(checkpoint) ? checkpoint : undefined;
  const completed = useMemo(() => {
    const groups = new Map<number, { indices: number[]; elapsed?: number }>();
    const owner = new Map<number, number>();
    for (const work of foldable.turns) {
      const {indices} = work;
      const first = indices[0];
      const key = `${historyEpoch}:${items[first].displayKey ?? items[first].historyKey}`;
      const includesEntry = (entry?: string | null) => !!entry && indices.some(index => items[index].historyEntries?.includes(entry));
      const retainedTools = indices.some(index => {
        const item = items[index];
        if (item.who !== 'tool') return false;
        const activityKey = `${historyEpoch}:${activityRowKeys.get(activity.owner.get(index) ?? index)}`;
        return openedActivities.has(activityKey) || open.has(item.id);
      });
      // Keep the live row and disclosure owners while the reader is inspecting
      // tools. Moving them into an archive on completion loses local state and
      // the scroll anchor even if the new archive defaults to expanded.
      if (!openedWork.has(key) && !includesEntry(matchedEntry) && (retainedTools || includesEntry(readingEntry))) continue;
      groups.set(first, work);
      for (const index of indices) owner.set(index, first);
    }
    return {groups, owner};
  }, [foldable, items, readingEntry, matchedEntry, openedWork, historyEpoch, activity, activityRowKeys, openedActivities, open]);
  const timeline = useMemo(() => {
    const rows: { i: number; key: string; reference?: HistoryRecordRef }[] = [];
    for (const [i, records] of recordSlots.entries()) {
      for (const reference of records) rows.push({ i, key: `${historyEpoch}:record:${recordToolKey(reference)}`, reference });
      if (i === items.length) break;
      const first = completed.owner.get(i) ?? activity.owner.get(i) ?? attachments.owner.get(i);
      if (first !== undefined && first !== i) continue;
      const item = items[i];
      const key = !completed.groups.has(i)&&activityRowKeys.has(i)?activityRowKeys.get(i)!
        : item.who === "ask" ? `ask:${item.ask}` : item.displayKey ?? item.historyKey ?? `live:${i - paint.past.length}`;
      rows.push({ i, key: `${historyEpoch}:${key}` });
    }
    return rows;
  }, [items, activity, activityRowKeys, completed, attachments, recordSlots, historyEpoch, paint.past.length]);
  const readingRows = useMemo(() => timeline.map(row => row.reference
    ? `${row.reference.start}:${row.reference.item ?? 0}` : items[row.i].historyEntries?.[0]), [timeline, items]);
  const rowFacts=useMemo(()=>historyRowFacts(items),[items]);
  const searchItem = matchedEntry && items.findIndex(item => item.historyEntries?.includes(matchedEntry));
  const searchIndex = typeof searchItem === "number" && searchItem >= 0
    ? timeline.findIndex(row => !row.reference && row.i === (completed.owner.get(searchItem) ?? activity.owner.get(searchItem) ?? attachments.owner.get(searchItem) ?? searchItem)) : -1;
  const turnItem = turnArrival ? items.findIndex(item => item.historyEntries?.includes(turnArrival.location.entry)) : -1;
  const turnIndex = turnArrival ? timeline.findIndex(row => row.reference
    ? turnItem < 0 && turnUsesRecord(turnArrival.location.entry, row.reference)
    : row.i === (attachments.owner.get(turnItem)??turnItem)) : -1;
  const resumeEntry=resumeReading.current?.saved.entry;
  const resumeItem=resumeEntry?items.findIndex(item=>item.historyEntries?.includes(resumeEntry)):-1;
  const resumeIndex=resumeItem<0?-1:timeline.findIndex(row=>!row.reference&&row.i===(completed.owner.get(resumeItem)??activity.owner.get(resumeItem)??attachments.owner.get(resumeItem)??resumeItem));
  const estimateRow = useCallback((index: number) => timeline[index].reference ? 1 : 68, [timeline]);
  const virtualRows = useVirtualRows(timeline, row => row.key, estimateRow, {
    retainedKey: timeline[turnIndex >= 0 ? turnIndex : searchIndex >= 0 ? searchIndex : resumeIndex]?.key,
    scrollSelector: "[data-chat-scroll]",
    follow: following.current && history?.window.latest !== false,
    positioned: true,
  });
  const jumpHistoryTurn = (turn: TurnLocation) => {
    cancelScrollSeek();
    resetHistoryPrefetch();
    following.current = false; readingLatest.current = false;
    historyAnchor.current = null; historyMatch.current = null; resumeReading.current = null;
    setMatchedEntry(null);
    setTurnArrival({ location: turn, phase: "seek" });
    if (history?.busy || (!items.some(item => item.historyEntries?.includes(turn.entry)) &&
      !sourceReferences.some(record => turnUsesRecord(turn.entry, record))))
      void historyView.current?.around(turn.before);
  };
  const turnScroll = virtualRows.virtualizer.scrollElement;
  useLayoutEffect(() => {
    if (turnArrival?.phase !== "seek" || history?.busy || !turnScroll) return;
    if (history?.error || turnIndex < 0) {
      setTurnArrival(null);
      return;
    }
    virtualRows.virtualizer.scrollToIndex(virtualRows.indexOfItem(turnIndex), { align: "center", behavior: "instant" });
    if (turnItem < 0) {
      // Center the selected record when its virtual row mounts.
      if (turnRecord) {
        const rect = turnRecord.getBoundingClientRect(), viewport = turnScroll.getBoundingClientRect();
        turnScroll.scrollTop += rect.top - viewport.top - Math.max(0, (viewport.height - rect.height) / 2);
        setTurnArrival(null);
      }
      return;
    }
    const item = items[turnItem];
    if (item?.who !== "user" || !splitAttachments(item.text).words) setTurnArrival(null);
  }, [turnArrival, history?.busy, history?.error, turnIndex, turnItem, turnRecord, items, turnScroll, virtualRows.virtualizer]);
  useLayoutEffect(() => {
    if (turnArrival?.phase !== "seek" || history?.busy || !turnScroll || !turnBubble) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting || entry.intersectionRatio === 0) return;
      observer.disconnect();
      setTurnArrival(current => current === turnArrival ? { ...current, phase: "flash" } : current);
    }, { root: turnScroll, threshold: 0.01 });
    observer.observe(turnBubble);
    return () => observer.disconnect();
  }, [turnArrival, history?.busy, turnScroll, turnBubble]);
  useLayoutEffect(() => {
    const layer = turnBubble?.querySelector<HTMLElement>("[data-turn-flash-layer]");
    if (turnArrival?.phase !== "flash" || animatedTurn.current === turnArrival || !turnBubble || !layer) return;
    animatedTurn.current = turnArrival;
    const style = getComputedStyle(turnBubble);
    const duration = cssTimeMs(style.getPropertyValue("--dur-420")) + cssTimeMs(style.getPropertyValue("--dur-240"));
    const animation = layer.animate([
      { opacity: 0, easing: "ease-in-out" },
      { opacity: 1, offset: 0.38, easing: "ease-in-out" },
      { opacity: 0 },
    ], { duration, fill: "both" });
    const settle = () => setTurnArrival(current => current === turnArrival ? null : current);
    void animation.finished.then(settle, settle);
    return () => animation.cancel();
  }, [turnArrival, turnBubble]);
  useLayoutEffect(() => {
    const anchor = historyAnchor.current;
    const element = scroller.current;
    if (!anchor || !element) return;
    const node = [...element.querySelectorAll<HTMLElement>('[data-history-key]')]
      .find(candidate => candidate.dataset.historyKey === anchor.key);
    if (node) {
      const item = paint.past.find(item => (item.displayKey ?? item.historyKey) === anchor.key);
      const point = anchor.point;
      // TanStack preserves independent keyed rows. Only a page that changes
      // the contents of the SAME paragraph needs source-relative text restore.
      const changed = point && item && (point.entries.length !== item.historyEntries.length
        || point.entries.some((key, index) => key !== item.historyEntries[index]));
      if (changed)
        acceptRestoredPosition(anchor.ticket, () => {
          restoreHistoryTextPoint(node, element, point, item);
        });
    }
    historyAnchor.current = null;
  }, [paint, acceptRestoredPosition]);

  useLayoutEffect(() => {
    const match = historyMatch.current;
    if (!match || history?.busy) return;
    if (history?.error) { historyMatch.current = null; return; }
    if (searchIndex < 0 || typeof searchItem !== "number" || !virtualRows.virtualizer.scrollElement) return;
    const item = items[searchItem];
    if (item.who === "tool") setOpen(previous => new Set([...previous, item.id]));
    if (completed.owner.has(searchItem)) {
      const element = scroller.current;
      const target = element && [...element.querySelectorAll<HTMLElement>('[data-history-key]')]
        .find(node => node.dataset.historyKey === (item.displayKey ?? item.historyKey));
      if (element && target) {
        element.scrollTop += target.getBoundingClientRect().top - element.getBoundingClientRect().top - element.clientHeight / 2;
      } else virtualRows.virtualizer.scrollToIndex(virtualRows.indexOfItem(searchIndex), { align: "center" });
    } else virtualRows.virtualizer.scrollToIndex(virtualRows.indexOfItem(searchIndex), { align: "center" });
    historyMatch.current = null;
  });
  const returningLatest = useRef(false);
  useLayoutEffect(() => {
    if (!returningLatest.current || history?.busy) return;
    if (history?.error) returningLatest.current = false;
    if (!history?.window.latest) return;
    returningLatest.current = false;
    virtualRows.virtualizer.scrollToEnd({ behavior: "instant" });
    toBottom();
    historyView.current?.wake();
  });
  const renderItem = (original: typeof items[number], index: number, fullText?: string): ReactNode => {
    if (fullText === undefined && original.message && sourceBinding && 'text' in original) {
      return <HistoryMessageText key={original.displayKey ?? original.historyKey} id={id} binding={sourceBinding}
        coverage={original.message} text={original.text}>{text => renderItem(original,index,text)}</HistoryMessageText>;
    }
    const patch=original.who==='tool'?recordTools.patches.get(original.id):undefined;
    const item=original.who==='tool'&&patch?{...original,...patch,
      title:patch.title&&patch.title!==original.id?patch.title:original.title,
      kind:patch.kind&&patch.kind!=='other'?patch.kind:original.kind,
      raw:patch.raw===undefined?original.raw:patch.raw,
      where:patch.where?.length?patch.where:original.where}:original;
    const attached=attachments.groups.get(index);
    const userTurn=index===turnItem||!!attached?.indices.includes(turnItem);
    const content = item.who === "user" || attached ? (
      <UserChatMessage key={item.displayKey??item.historyKey??index} text={attached?messageAttachmentText(items,attached,fullText===undefined?undefined:{index,text:fullText}):item.who==='user'?fullText??item.text:''} resources={attached?.resources} machine={home??""} shown={home??""}
        atMs={item.atMs} onOpenFile={openFile} contentRef={userTurn?setTurnBubble:undefined}
        flash={userTurn&&turnArrival?.phase==='flash'}/>
    ) : item.who === "agent" || item.who === "thought" || item.who === "tool" || item.who === "compaction" || item.who === "resource" || item.who === "plan" ? (
      item.who==='tool'&&item.deferred&&sourceBinding?<HistoricalTool key={item.displayKey??item.historyKey??item.id} active={inTurn} id={id} binding={sourceBinding} tool={item}
        references={item.historyRecords?toolReferences(item):[]} open={open.has(item.id)} onOpenChange={shown=>setOpen(previous=>{const next=new Set(previous);if(shown)next.add(item.id);else next.delete(item.id);return next})} onOpenFile={openFile}/>:
      <AgentContent key={item.displayKey ?? item.historyKey ?? (item.who === "tool" ? `${id}:${item.id}` : `${id}:${index}`)} item={fullText !== undefined && 'text' in item ? {...item,text:fullText} : item}
        streaming={awaitingReply && item === latestBody} process={item.historyKey !== undefined && processKeys.has(item.historyKey)}
        active={inTurn} atMs={item.atMs}
        latestReply={history?.window.latest && latestReplyKey !== undefined && item.historyKey === latestReplyKey}
        open={item.who === "tool" && open.has(item.id)} onOpenFile={openFile}
        onOpenChange={(shown) => { if (item.who === "tool") setOpen((now) => {
          const next = new Set(now); if (shown) next.add(item.id); else next.delete(item.id); return next;
        }); }} />
    ) : item.who === "ask" ? (
      <AgentConfirmation
        key={`${id}:${item.ask}`}
        title={item.title}
        options={item.options}
        answer={item.answer}
        canAnswer={!still && !gone}
        onAnswer={(option) => withChat(view => view.answer(item.ask, option))}
      />
    ) : (
      <SessionStatusLine key={item.displayKey ?? item.historyKey ?? index} text={item.text} severity={item.severity}/>
    );
    return item.historyKey ? <div key={item.displayKey ?? item.historyKey} data-history-key={item.displayKey ?? item.historyKey}
      className={matchedEntry && item.historyEntries?.includes(matchedEntry) ? 'rounded-md bg-brand-wash' : undefined}>{content}</div> : content;
  };
  const sessionPreferences = {
    who, mode: modeSeat, options: addOptions.filter(option=>option!==configMode), protocol, onControl: control,
    disabled: settingsLocked, pending: settingRequest.pending,
  };
  const jumpLatest = () => {
    cancelScrollSeek();
    resetHistoryPrefetch();
    setTurnArrival(null);
    if (history && !history.window.latest) {
      returningLatest.current = true;
      void historyView.current?.latest(true);
    } else {
      virtualRows.virtualizer.scrollToEnd({ behavior: "instant" });
      toBottom();
      historyView.current?.wake();
    }
  };
  const seekFraction = async (fraction: number) => {
    if (fraction === 1) { jumpLatest(); return; }
    const view = historyView.current, cursor = history?.window.newer;
    if (!view || !cursor) return;
    cancelScrollSeek();
    resetHistoryPrefetch();
    const controller = new AbortController();
    seeking.current = controller;
    const ticket = beginPageLayout();
    const current = () => !controller.signal.aborted && historyView.current === view && ticket === capturePositionTicket();
    try {
      const before = await view.seek(cursor, fraction, controller.signal);
      if (!before || !current()) return;
      following.current = false;
      readingLatest.current = false;
      historyAnchor.current = null;
      resumeReading.current = null;
      historyMatch.current = null;
      setMatchedEntry(null);
      setTurnArrival(null);
      // A fraction names the far edge of a source page, rather than a
      // message id. Keep that edge in view while preparing preceding room.
      await view.at(before, () => {
        if (!current()) return false;
        scrollArrival.current = { ticket, atStart: fraction === 0, reads: 0 };
        return true;
      });
    } catch (error) {
      if (current()) setControlError(String(error));
    } finally {
      if (seeking.current === controller) seeking.current = null;
    }
  };
  useLayoutEffect(() => {
    const arrival = scrollArrival.current;
    if (!arrival || !history || history.busy) return;
    const current = () => scrollArrival.current === arrival && arrival.ticket === capturePositionTicket();
    const view = scroller.current;
    const needsRoom = view && view.clientHeight > 0 && view.scrollHeight < view.clientHeight * 2;
    if (!history.error && current() && (!timeline.length || needsRoom)
      && arrival.reads < HISTORY_CACHE_LIMITS.pages && historyWindowHasRoom(history.window)) {
      // Physical pages can contain metadata or a single folded tool group.
      // Give the first gesture a viewport of room beyond its landing.
      const direction = arrival.atStart || !history.window.older ? 'newer' : 'older';
      const cursor = history.window[direction];
      if ((direction === 'older' || !history.window.latest) && cursor && cursor !== arrival.cursor) {
        arrival.cursor = cursor;
        arrival.reads++;
        if (historyView.current?.[direction](current)) return;
      }
    }
    scrollArrival.current = null;
    acceptRestoredPosition(arrival.ticket, () => {
      const view = scroller.current;
      if (view) {
        if (arrival.atStart) virtualRows.virtualizer.scrollToOffset(0, {behavior:'instant'});
        else virtualRows.virtualizer.scrollToEnd({behavior:'instant'});
      }
    });
  }, [history, scroller, acceptRestoredPosition, capturePositionTicket, timeline]);
  const sourceBytes = history?.window.pages.at(-1)?.source_bytes ?? 0;
  const globalScrollbar = !!(history?.loaded && sourceBytes > 0 && (history.window.older || !history.window.latest));
  const returnToBottom = (showReturn || (history?.loaded && !history.window.latest)) && (
    <ScrollToBottom data-chat-bottom material="conversation" fresh={fresh} placement={hideComposer?'viewport':'composer'}
      replyStatus={inTurn && !gone && !still ? 'replying' : replyComplete ? 'complete' : undefined}
      onClick={jumpLatest}/>
  );
  return (
    <ImageAnnotationTarget value={still?annotationHome:{id,kind:'gui',title:'当前会话'}}><LinkHomeProvider value={chatHome}>
    <div
      ref={dropBox}
      data-chat-surface
      data-chat-drop={dropping || undefined}
      data-chat-searchable
      onKeyDownCapture={event => {
        if (sourceBinding && !imeKey(event) && !event.altKey && !event.shiftKey && (/Mac|iPhone|iPad/.test(navigator.userAgent) ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) && event.key.toLowerCase() === 'f') {
          event.preventDefault(); event.stopPropagation(); setFindingHistory(true);
          dropBox.current?.querySelector<HTMLInputElement>('[data-history-search] input')?.focus();
        }
      }}
      className="flex min-h-0 flex-1 flex-col"
      // **Files dropped on the conversation go along with the next line**
      // (round CHAT): in a browser the drop carries `File`s; in the app
      // tauri takes the drop first and hands over paths (below).
      onDragOver={(e) => {
        if (!canAttach || !e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        setDropping(true);
      }}
      onDragLeave={(e) => {
        if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
        setDropping(false);
      }}
      onDrop={(e) => {
        setDropping(false);
        if (!canAttach || e.dataTransfer.files.length === 0) return;
        e.preventDefault();
        files.addFiles([...e.dataTransfer.files]);
      }}
    >
      <div className="relative flex min-h-0 flex-1 flex-col">
      {sourceBinding && <HistorySearch key={`${id}:${sourceBinding}:${historyEpoch}`} id={id} binding={sourceBinding}
        stop={stopHistorySearch} open={findingHistory} onClose={() => { setFindingHistory(false); setMatchedEntry(null); }} onJump={jumpHistoryMatch} />}
      <div data-scroll-viewport className="relative flex min-h-0 flex-1">
      {sourceBinding && !narrow && <HistoryTurnRail
        key={`${id}:${sourceBinding}:${historyEpoch}`} id={id} binding={sourceBinding} window={history?.window ?? EMPTY_HISTORY_WINDOW}
        steps={paint.projection?.steps ?? []} scroller={scroller} readingRows={readingRows} onJump={jumpHistoryTurn}/>}
      <ScrollArea
        ref={scroller}
        bar="calc(var(--band-h) + var(--gap-row))"
        id={scrollId}
        data-global-history={globalScrollbar || undefined}
        data-scroll-before={history?.window.older ? '' : undefined}
        data-chat-scroll
        onTouchMove={preserveTouchReading}
        onScroll={() => {
          const wasReadingLatest = readingLatest.current;
          onScroll();
          if (!wasReadingLatest && readingLatest.current) historyView.current?.wake();
          rememberReading(false);
          scheduleReadingCheckpoint();
        }}
        onKeyDown={event => {
          if (!globalScrollbar || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey
            || (event.target as Element).closest('input, textarea, select, [contenteditable]')) return;
          if (event.key === 'Home' || event.key === 'End') {
            event.preventDefault();
            void seekFraction(event.key === 'Home' ? 0 : 1);
          }
        }}
        onClickCapture={captureDisclosure}
        className="min-h-0 min-w-0 flex-1"
      >
        {/* **The reading column, and the one place it is set.** The pane
            is as wide as the window lets it be; a line of prose is not.
            Unbounded, this face measured 88 Chinese characters to a
            line at a 1482 window — two and a half times the top of the
            band a paragraph is read in, and the width at which the eye
            stops finding the start of the next line.

            It caps the *whole* conversation rather than each turn, so
            the person's own bubble hangs off the same right edge the
            agent's text ends at. Centred, because in the wide posture
            this pane sits beside a list and a column pinned left would
            leave the reading against the divider.

            `text-read` is on this element and not further in **because
            the cap is an em** (`--measure`): both classes have to ride
            together or the column comes out narrower than it says.

            The size lives here and the ink lives on the children for a
            second reason, found while proving the gate fires: handing
            `Markdown` both at once (`text-read text-read-ink`) loses
            the size. It goes through `cn()`, and tailwind-merge reads
            `text-read-ink` as another font-size — it has no way to know
            the tail of that name is a colour — so it drops the class it
            thinks was superseded. Measured: the paragraph came back at
            the shell's base with the theme's own leading.

            `break-words`: **a word longer than the column breaks inside
            it** (afix-a; the audit's S2 found a URL running off 留言's
            bubble, and this column's own lines — an error, a request's
            title — had no wrap either). `break-word`, not `anywhere`: it
            leaves a table's widths alone, which scrolls in its frame. */}
        <div ref={chatColumn} data-chat-column data-selectable className="mx-auto flex min-h-full w-full max-w-measure flex-col justify-end space-y-1 break-words text-read" aria-busy={history?.busy || undefined}>
        {history&&<HistoryReadBoundary side="older" state={readFault&&!history.error?{...history,error:readFault,errorDirection:'older'}:history} waiting={historyEdgeLoading} retry={()=>readFault&&!history.error?onReadRetry?.():void historyView.current?.retry()}/>}
        {!still && captureWhy && <div role="alert" data-chat-capture-error className="text-caption text-destructive">
          {captureWhy} <Button size="sm" onClick={() => captureNow.current?.()}>{gui.region_retry}</Button>
        </div>}
        {!sourceBinding&&<AgentPlan key={id} entries={plan} />}
        {openedAt !== null && items.length === 0 && (
          <Waiting
            since={openedAt}
            machine={machine}
            onCancel={() => {
              setOpenedAt(null);
              setOpenWhy(machine ? gui.waiting_stopped(machine) : gui.waiting_stopped_here);
              setGone(true);
            }}
            onRetry={() => setAttempt((n) => n + 1)}
          />
        )}
        {/* A fresh session already has a composer. Deferred records can hold
            real messages even while the inline item list is empty. */}
        {/* The fixed newer boundary joins the reading list without the
            column's sibling gap; its own reserved height is the full gutter. */}
        <div data-history-body className="min-w-0">
        <VirtualRows items={timeline} rows={virtualRows} rowAttributes={row=>rowFacts(row,
          completed.groups.get(row.i)?.indices??activity.groups.get(row.i)?.indices??attachments.groups.get(row.i)?.indices??[row.i])} rowClassName={row => row.reference ? "" : "pb-1"}>{({i, key, reference}) => {
          if (reference) return sourceBinding && <HistoryRecordContent id={id} binding={sourceBinding} reference={reference} machine={home??""} shown={home??""}
            owner={recordOwner} emptyRecords={emptyRecords} measuredHeight={virtualRows.virtualizer.itemSizeCache.get(key) ?? 0}
            onTurnMount={turnArrival && turnItem < 0 && turnUsesRecord(turnArrival.location.entry, reference) ? setTurnRecord : undefined}
            onOpenFile={openFile} existingTools={originalToolIds}
            onTools={recordTools.offer} requested={recordTools.requested.has(recordToolKey(reference))}/>;
          const original = items[i];
          const work = completed.groups.get(i);
          if (work) {
            const matchedIndex = typeof searchItem === "number" ? work.indices.indexOf(searchItem) : -1;
            const matched = matchedIndex >= 0;
            const expanded = matched || (openedWork.get(key) ?? work.indices.some(index => {
              const item = items[index];
              return item.who === "tool" && open.has(item.id);
            }));
            return <><CompletedTurnActivity elapsed={work.elapsed} open={expanded} onOpenChange={next => {
              if (matched && !next) setMatchedEntry(null);
              setOpenedWork(previous => new Map(previous).set(key,next));
            }}>
              <CompletedTurnProcessItems items={work.indices.map(index => items[index])} openTools={open}
                renderGroup={(indices,shown,change)=>sourceBinding?<HistoricalToolGroup id={id} binding={sourceBinding} complete={completeToolWindow} pending={toolIndexPending} contiguous tools={indices.flatMap(offset=>{const tool=items[work.indices[offset]];return tool.who==='tool'?[tool]:[]})}
                  open={shown} onOpenChange={change} onOpenFile={openFile} openTools={open}>{indices.map(offset=>renderItem(items[work.indices[offset]],work.indices[offset]))}</HistoricalToolGroup>:undefined}
                renderItem={offset => renderItem(items[work.indices[offset]], work.indices[offset])}
                groupOpen={toolId => openedActivities.get(JSON.stringify([key, toolId]))}
                onGroupOpenChange={(toolId, next) =>
                  setOpenedActivities(previous => new Map(previous).set(JSON.stringify([key, toolId]), next))}
                matchedIndex={matchedIndex} onClearMatch={() => setMatchedEntry(null)} />
            </CompletedTurnActivity>
              {sourceBinding&&<HistoricalToolMediaGroups id={id} binding={sourceBinding} existing={existingMedia} tools={work.indices.flatMap(index=>{const tool=items[index];return tool.who==='tool'?[tool]:[]})} onOpenFile={openFile}/>}
            </>;
          }
          const group = activity.groups.get(i);
          if (!group || (group.kind === "permissions" && group.indices.length === 1))
            return renderItem(original, i);
          const tools = group.kind === "tools";
          const single = group.indices.length === 1;
          const latest = tools ? items[group.indices.at(-1)!] : undefined;
          const matchedTool = tools && !!matchedEntry && group.indices.some(index => items[index].historyEntries?.includes(matchedEntry));
          const expanded = matchedTool || (openedActivities.get(key) ?? (tools && group.indices.some(index => {
            const tool = items[index];
            return tool.who === "tool" && open.has(tool.id);
          })));
          if(tools&&sourceBinding&&group.indices.every(index=>!!items[index].historyKey))return <div data-chat-activity>
            <HistoricalToolGroup id={id} binding={sourceBinding} complete={completeToolWindow} pending={toolIndexPending} active={inTurn} tools={group.indices.flatMap(index=>{const tool=items[index];return tool.who==='tool'?[tool]:[]})}
              open={expanded} onOpenChange={next=>{if(matchedTool&&!next)setMatchedEntry(null);setOpenedActivities(previous=>new Map(previous).set(key,next))}}
              onOpenFile={openFile} openTools={open}>{group.indices.map(index=>renderItem(items[index],index))}</HistoricalToolGroup>
            <HistoricalToolMediaGroups id={id} binding={sourceBinding} existing={existingMedia} tools={group.indices.flatMap(index=>{const tool=items[index];return tool.who==='tool'?[tool]:[]})} onOpenFile={openFile}/>
          </div>;
          return <div data-chat-activity={tools && !single ? "" : undefined} data-chat-permissions={tools ? undefined : ""}>
            <AgentActivityDisclosure kind={group.kind} count={group.indices.length} open={expanded}
              latest={latest?.who === "tool" ? latest : undefined} active={inTurn}
              onOpenChange={next => {
                if (matchedTool && !next) setMatchedEntry(null);
                setOpenedActivities(previous => new Map(previous).set(key, next));
              }}>
              {(single || expanded) && group.indices.map(index => renderItem(items[index], index))}
            </AgentActivityDisclosure>
          </div>;
        }}</VirtualRows>
        {history&&<HistoryReadBoundary side="newer" state={history} waiting={historyEdgeLoading} retry={()=>void historyView.current?.retry()}/>}
        </div>
        {notice&&<div data-chat-notice role={notice.severity==='error'?'alert':'status'} className="rounded-md bg-fill p-row text-callout"><strong>{notice.title}</strong>{notice.message&&<p>{notice.message}</p>}<Button size="sm" onClick={()=>setNotice(null)}>关闭</Button></div>}
        {controlError&&<p role="alert" className="text-destructive">{controlError}</p>}
        {savedDrafts.filter(item=>item.reason!=="queued").map(({draft, reason}) => (
          <div key={draft.token} data-chat-cancelled-draft={draft.token} data-reason={reason} className="flex min-w-0 flex-wrap items-center gap-in py-in text-callout">
            <div className="min-w-0 flex-1">
              <p className="text-muted-foreground">{reason === "unconfirmed" ? gui.chat_send_unconfirmed : reason === "failed" ? gui.notice_say_failed_short(home ?? machine ?? gui.machine_here) : draft.delivery ? "未发送的草稿" : gui.chat_cancelled_draft}</p>
              <p className="truncate">{(draft.text || [...draft.attachments.map(file => file.name), ...draft.documents.map(([name]) => name)].join(" · ")).slice(0, 160)}</p>
            </div>
            {reason !== "unconfirmed" && <Button size="sm" data-chat-draft-add onClick={() => addDraft(draft)}>{gui.chat_add_draft}</Button>}
            <Button size="sm" variant="ghost" data-chat-draft-drop onClick={() => discardDraft(draft)}>{gui.chat_discard_draft}</Button>
          </div>
        ))}
        </div>
      </ScrollArea>
      {globalScrollbar && history && <HistoryScrollbar scroller={scroller} controls={scrollId}
        history={history.window} entries={readingRows} total={sourceBytes} seek={seekFraction}/>}
      {hideComposer&&returnToBottom}
      </div>
      </div>
      {/* **On the narrow face the footer is the session bar's second
          row** (`components/SessionBar`, 2026-10-02: 「where a terminal
          has its row of accessory keys, a chat has its input box」) —
          above the deck (2026-10-13); the deck sits on the keyboard.
          On the wide face it stands here, as it always did. */}
      {!hideComposer&&<><DraftAlternatives draftKey={`gui:${id}`} />
      <ConversationComposer readingViewport={scroller}>
      {settingRequest.pending&&<p role="status" className="px-row text-caption text-muted-foreground">正在应用{settingRequest.name}</p>}
      {settingRequest.error&&<div role="alert" className="flex items-center gap-in px-row text-caption text-destructive">未能确认{settingRequest.name}，保留当前设置<Button size="sm" variant="ghost" onClick={settingRequest.retry}>重试</Button></div>}
      {still || gone ? (
        <ConversationState floating={returnToBottom} title={still ? ended ? gui.chat_over : gone ? (openWhy ?? gui.chat_no_record) : gui.chat_readonly : (openWhy ?? gui.chat_over)}
          lead={<AcpReadonlyPermission mode={modeSeat} source={still?configuration?.sources.mode:undefined}/>}
          preferences={<AcpReadonlyModel model={who.model} options={addOptions} source={still?configuration?.sources.model:undefined} effortSource={still?configuration?.sources.thought_level:undefined}/>}
          detail={readOnlyDetail} retry={gone&&openWhy&&!ended&&<Button data-chat-retry size="sm" onClick={()=>setAttempt(n=>n+1)}>{gui.region_retry}</Button>}/>
      ) : (
      <div className="flex-none px-row pt-xxs">
        {/* Keep the same reading measure and centre as the transcript, with
            the glass padding outside its left and right text edges. */}
        <div ref={composerColumn} data-composer-column className="mx-auto w-full text-read">
        {queuedInputs.length>0&&<div data-chat-input-queue className="mb-in grid gap-in text-callout">
          {queuedInputs.map(input=><div key={input.token} data-queued-input={input.token} className="flex min-w-0 items-center gap-in">
            <div className="min-w-0 flex-1"><span className="text-muted-foreground">本轮结束后发送</span><p className="truncate">{input.text||`${input.attachments} 个附件`}</p></div>
            {savedDrafts.some(item=>item.reason==='queued'&&item.draft.token===input.token)&&<Button size="sm" onClick={()=>control('input_edit',{token:input.token})}>编辑</Button>}
            <Button size="sm" onClick={()=>control('input_cancel',{token:input.token})}>取消</Button>
          </div>)}
        </div>}
        {/* **The conversation's own context, above the box it fills.**
            Placed here and not in the header because it is consulted
            *before typing* — the decision it feeds is "keep going or
            start a new conversation", and that decision is made with a
            hand already on the box.

            A share, not a token count: `32126 / 1000000` is two
            six-digit numbers nobody acts on, and the one thing a person
            does act on is how full it is. The count stays in the DOM
            (`data-chat-usage`) for anything that wants to assert on it.

            Absent until an agent reports a window — see `usageIn`. A
            face that showed "0%" while it had no denominator would be
            claiming an empty context, which for a conversation with
            history behind it is the opposite of true. */}
        {/* **What is different about this session, above the box.**
            Beside the context reading and for the same reason: both are
            things a person checks before typing, and neither is worth a
            row of its own. */}
        {/* ⚠️ 墓碑 (the redesign, 2026-10-02): a row above the box held the
            mode's popup button and the agent's other settings, and a
            marker said the mode when it could not be changed. The mode
            is a word inside the capsule now (`ModeSeat`), and the other
            settings are in ＋'s menu (`AddSeat`). */}
        {/* ⚠️ 墓碑 (the redesign, 2026-10-02): the context share and the
            cost were a line above the box (「上下文 41%」, 「$0.38」). The
            share is the dial in the capsule's who seat now (`WhoSeat`),
            and the cost is gone from the composer (the owner: 「右边不写
            美元」). */}
          <>
          {/* **What is going to be sent, before it is sent.** A paste
              that vanished into state with nothing on screen is a
              person pressing 发送 without knowing what goes along.

              Numbered, not named: a pasted screenshot has no filename,
              and「图 1」is the only honest identity it has right now.
              Each one can be taken back off — the picture is still on
              the clipboard, so this undoes the attaching and not the
              having. */}
          {/* Where a file put from here lands on the conversation's
              machine, and the way to choose another directory there
              (STORE-BRIEF phase 2) — the 留言's line, the same component. */}
          <ComposerAttachmentPicker id={attachmentPanel.id} open={attachmentPanel.open} machine={machine??null}
            initial={files.items.filter(file=>file.path===null&&(!file.transfer||file.transfer.state==='awaiting')).flatMap(file=>file.source?[file.source]:[])}
            existing={pendingFileSources(files.items.filter(file=>file.path!==null||file.transfer&&file.transfer.state!=='awaiting'),machine,home??machine??'会话所在机器')}
            into={into} onInto={setInto} destinationBusy={files.items.some(fileTransferring)} onCancel={()=>{files.discardUnconfirmed();attachmentPanel.close();}}
            onConfirm={entries=>{const confirmed=files.confirm(entries);attachmentPanel.close();box.current?.appendFiles(confirmed);}}/>
          <div className="relative flex items-end">
            {/* The agent's own commands, above the box that will carry
                them. Absolute so opening it does not push the
                conversation up — a list that moves the text you are
                reading is worse than no list. */}
            <AgentCommandMenu id={commandMenuId} commands={menu} files={commandCompletion.files} pick={pick} onPick={complete}
              fileState={commandCompletion.fileState} onFileToggle={commandCompletion.toggleFile} onFilePreview={commandCompletion.previewFile}
              onEnter={name=>{commandCompletion.enter(name);setPick(0);}} canGoUp={commandCompletion.canGoUp} onUp={()=>{commandCompletion.up();setPick(0);}} />
            <ComposerFilePreview entry={commandCompletion.preview} items={files.items} onClose={commandCompletion.closePreview}/>
            {/* ＋'s picker: any file, into the same path a paste takes. */}
            {canAttach && (
              <input
                ref={picker}
                type="file"
                multiple
                hidden
                data-chat-file-input
                onChange={(e) => {
                  const list = [...(e.target.files ?? [])];
                  e.target.value = "";
                  files.addFiles(list);
                }}
              />
            )}
            <Composer stacked
              inputDuringConfirmation={runtimeInput}
              floating={returnToBottom}
              attachmentPreview={<ComposerAttachments key={id} items={files.items} documents={docs}
                onAdd={canAttach&&!files.busy ? attachmentPanel.show : undefined}
                onRemoveDocument={index=>setDocs(now=>now.filter((_, i)=>i!==index))}
                onRemove={key=>{files.remove(key);if(files.items.find(item=>item.key===key)?.error)setControlError(null);}}
                onRetry={key=>{files.retry(key);setControlError(null);}}
                busy={files.busy} machine={home ?? machine ?? ""} here={machine === null}
                destination={home !== null && <AttachmentDestination showLabel className="border-0" machine={machine??null} into={into} onInto={setInto} busy={files.busy||files.items.some(fileTransferring)}/>}
              />}
              attachments={<><ConversationAccessNotice/>{sending && <div data-chat-sending className="px-in text-caption tabular-nums text-muted-foreground">
                  {gui.chat_sending((sending[0] / 1e6).toFixed(1), (sending[1] / 1e6).toFixed(1))}
                </div>}</>}
              confirmation={awaitingConfirmation ? <>
                {pendingAsks.map(item => item.who === "ask" && <AgentConfirmation key={`${id}:${item.ask}`}
                  title={item.title} options={item.options} answer={null} canAnswer embedded
                  onAnswer={option => withChat(view => view.answer(item.ask, option))}/>)}
                {interactions.map(({ask,request}) => <AgentInteraction key={`${id}:${ask}`} request={request}
                  embedded onAnswer={response => withChat(view => view.respond(ask,response))}/>)}
              </> : null}
              lead={<>
                <SessionAdd open={attachmentPanel.open} controls={attachmentPanel.id} onClose={()=>attachmentPanel.close()} onAttach={canAttach&&!files.busy ? attachmentPanel.show : undefined}/>
                {modeSeat}
              </>}
              trail={
                <>
                  {unifiedSession && <AcpHeader {...sessionPreferences} composer/>}
                  {!unifiedSession && <WhoSeat who={who} tip={!coarse} />}
                  {/* Runtime input uses negotiated delivery. Without a
                      draft, the running turn retains its Stop control. */}
                  {(inTurn||awaitingConfirmation)&&runtimeInput&&hasComposerContent&&<FollowUpDelivery value={delivery} immediate={immediateInput&&!awaitingConfirmation&&!text.trimStart().startsWith('/')} onChange={setInputDelivery}/>}
                  {(!inTurn&&!awaitingConfirmation||runtimeInput) && hasComposerContent && (
                    <SendSeat onSend={say} disabled={!canSend} busy={files.busy} keepFocus={files.items.length > 0} />
                  )}
                  {inTurn && (!hasComposerContent||!runtimeInput) && (
                    <StopSeat
                      tip={!coarse}
                      onStop={() => {
                        // The turn's own ending is what clears the box:
                        // this asks, the host answers with a `Turn` frame
                        // like any other ending. Painting it stopped here
                        // would be a guess about somebody else's process.
                        const stopping = lastSay.current?.token;
                        const stoppingReader = reader.current;
                        setControlError(null);
                        withChat(view => view.stop()).catch((error: unknown) => {
                          if (mounted.current && currentSession.current === id && reader.current === stoppingReader && lastSay.current?.token === stopping) {
                            setControlError(String((error as {message?: string})?.message ?? error));
                          }
                        });
                      }}
                    />
                  )}
                </>
              }
            >
            {/* The box is never closed while the conversation is alive.
                It used to be `disabled` for the length of a turn, which
                threw away the one thing there is to do while waiting:
                write the next line. Runtime delivery is negotiated independently of ordinary prompts. */}
            <ComposerInput key={id}
              ref={box}
              files={files.items} onReferencesChange={files.syncReferences} onPreview={commandCompletion.previewSource}
              data-chat-input
                readOnly={files.busy}
              aria-label="消息"
              role="combobox"
              aria-autocomplete="list"
              aria-haspopup="listbox"
              aria-controls={commandCompletion.open?commandMenuId:undefined}
              aria-expanded={commandCompletion.open}
              aria-activedescendant={menu.length?`${commandMenuId}-${Math.min(pick,menu.length-1)}`:undefined}
              onPaste={takePaste}
              rows={1}
              value={text}
              placeholder="发消息…"
              // The soft keyboard's return key says what Enter does here:
              // it sends (Shift+Enter, on a keyboard that has one, breaks
              // the line).
              enterKeyHint="send"
              onChange={(selection) => {
                setText(selection.value);
                commandCompletion.track(selection);
                setPick(0);
              }}
              onSelect={selection => {if(commandCompletion.track(selection))setPick(0);}}
              onFocus={commandCompletion.focus}
              onBlur={commandCompletion.blur}
              onKeyDown={(e) => {
                // Composition first, and before every branch below: mid-
                // 组词 the Enter that picks a candidate is the IME's, and
                // a face that read it would send a half-typed word and
                // eat the choice. `imeKey`: `isComposing` **or** keyCode
                // 229, because WebKit hands the input method's keys over
                // with 229 while `isComposing` is still false (`lib/ime`).
                if (imeKey(e)) return;
                if (e.key === 'Tab' && !e.altKey && !e.ctrlKey && !e.metaKey) {
                  if (commandCompletion.tab(menu[Math.min(pick, menu.length - 1)]?.name, e.shiftKey)) {e.preventDefault();setPick(0);}
                  return;
                }
                if (commandCompletion.open && e.key === 'Escape') {
                  e.preventDefault(); commandCompletion.dismiss(); return;
                }
                if (menu.length > 0) {
                  // While the menu is open the keys belong to it: Enter
                  // chooses rather than sends, because a half-typed
                  // command name is not a thing to say to an agent.
                  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                    e.preventDefault();
                    const step = e.key === "ArrowDown" ? 1 : menu.length - 1;
                    setPick((p) => (p + step) % menu.length);
                    return;
                  }
                  if (e.key === "Enter") {
                    e.preventDefault();
                    complete(menu[Math.min(pick, menu.length - 1)].name);
                    return;
                  }
                }
                // Enter sends, Shift+Enter breaks the line. Prevented
                // either way once it is Enter-without-shift: when the
                // turn refuses the send, the alternative is a newline
                // appearing as the answer to a press that meant "go",
                // which reads as the box having eaten the line.
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  say();
                }
              }}
              data-composer-text
              className={`${COMPOSER_TEXT} flex-none`}
            />
            </Composer>
          </div>
          </>
        </div>
      </div>
      )}
      </ConversationComposer></>}
      <span className="sr-only" role="status">{awaitingConfirmation ? gui.chat_confirmation : turnStatus}</span>
      {/* ⚠️ 墓碑 (round UX-3): the keyboard switch in the bar. The box raises
          the keyboard and a drag down over the content lowers it
          (`SessionScreen`); a third way was a second door. */}
    </div>
    </LinkHomeProvider></ImageAnnotationTarget>
  );
}
