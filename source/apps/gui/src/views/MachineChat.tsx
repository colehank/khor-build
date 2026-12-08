import {fileTransferring} from '@/lib/composer-files';
import {ScrollArea} from '@/components/ScrollArea';
import {ComposerInput,type ComposerInputHandle} from '@/components/ComposerInput';
import {ImageAnnotationTarget} from '@/components/ImageAnnotationTarget';
import {withNamedAttachments} from '@/lib/paths';
import { DraftAlternatives } from "@/components/DraftAlternatives";
import { raiseKeyboard } from "@/lib/soft-keyboard";
import {hasTranscriptReply} from '@/lib/acp-view';
import {MessageActions} from '@/components/MessageActions';
import {ScrollToBottom} from '@/components/ScrollToBottom';
import {composerFiles,composerReady} from '@/lib/composer-files';
import type {CommandRecord} from '@/gen/bindings/CommandRecord';
import {KhorHeader,SessionAdd,KhorSend} from '@/views/SessionPreferences';
import {sessionDrafts, syncSessionDrafts, useSessionDraft} from '@/hooks/use-session-draft';
import {useUpdateBlocker} from '@/lib/update-readiness';
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";

import {
  compose,
  khorAgent,
  type KhorAgentView,
  fetchDevices,
  inApp,
  machineLog,
  markSeenSnapshot,
  retryTransfer,
  said,
  stopTransfer,
  type ChatMsgRow,
  type DeviceRow,
  type MachineLog,
  type SessionRow,
} from "@/api";
import { PathCut } from "@/components/PathCut";
import { ComposerAttachments, ComposerFilePreview, pendingFileSources, FilePreview } from "@/views/chat-files";
import {useKhorFiles} from '@/views/khor-files';
import {AttachmentDestination} from '@/views/TermFiles';
import {ComposerAttachmentPicker} from '@/views/ComposerAttachmentPicker';
import {pathAttachment,type Attachment} from '@/lib/term-attachments';
import {listenNativeDragDrop} from '@/lib/native-events';
import { takeDraft } from "@/lib/composer-handoff";
import { FileKindIcon } from "@/components/FileKindIcon";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { cli, gui } from "@/gen/catalog";
import { cn } from "@/lib/utils";
import { YIELD_MS } from "@/lib/tempo";
import {ConversationComposer} from "@/components/ConversationComposer";
import { Composer, COMPOSER_TEXT, ModeSeat } from "@/views/Composer";
import { imeKey } from "@/lib/ime";
import { IconShield } from "@/components/icons";
import { ConsoleResult } from "@/views/Console";
import {AgentCommandMenu} from '@/components/AgentCommandMenu';
import {agentCommands} from '@/lib/agent-commands';
import {useAgentCommandCompletion} from '@/hooks/use-agent-command-completion';
import {sessionCwd} from '@/lib/session-cwd';
import { useHidden } from "@/hooks/use-hidden";
import { useChatScroll } from "@/hooks/use-chat-scroll";
import {useComposerFilePicker} from '@/hooks/use-composer-file-picker';

/** The rows' beat, borrowed: this pane is a face on the same CRDT the
    list reads, and two different clocks would show two conversations. */
const POLL_MS = 2000;

/** Bytes for a chip, in the reader's units. A number, not a word — the
    catalog owns words, and a size is data (the files pane's rule). */
function fmtSize(n: number): string {
  if (n < 1024) return `${n}B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)}KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)}MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(1)}GB`;
}

const khorPendingRuns=new Map<string,{identity:string;input:string;token:string}>();
export function retainKhorPromptTokens(sessions:readonly string[]){const live=new Set(sessions);for(const key of khorPendingRuns.keys())if(!live.has(key))khorPendingRuns.delete(key);}

/** Each Khor conversation sends prompts and commands to its own agent home. */
export function MachineChat({ id, active = true, onSession, sessions = [] }: { id: string; active?: boolean; onSession?: (id: string) => void; sessions?: SessionRow[] }) {
  const hidden = useHidden();
  const [readout, setReadout] = useState<{ id: string; log: MachineLog } | null>(null);
  const log = readout?.id === id ? readout.log : null;
  const currentId = useRef(id);
  currentId.current = id;
  const [draft, setDraft] = useSessionDraft("khor:"+id);
  const [sending, setSending] = useState(false);
  useUpdateBlocker("unconfirmed-sends", sending);
  const [refused, setRefused] = useState<string | null>(null);
  const [agent, setAgent] = useState<KhorAgentView | null>(null);
  const agentHome = useRef('');
  const runningAgent=log?.messages.reduce<CommandRecord|null>((last,m)=>m.command?.agent&&(m.command.status==='running'||m.command.status==='blocked')?m.command:last,null)??null;
  const latestReplyId = useMemo(() => {
    const messages = log?.messages ?? [];
    for (let i = messages.length - 1; i >= 0; i--) {
      const command = messages[i].command;
      if (command?.status === "done" && command.agent && hasTranscriptReply(command.agent.updates, command.stdout)) return messages[i].id;
    }
  }, [log?.messages]);
  const agentUpdates=log?.messages.flatMap(m=>{const a=m.command?.agent;return a&&a.model===agent?.config?.model?a.updates:[];})??[];
  const { scroller, column, following: stickToEnd, away, showReturn, onScroll, captureDisclosure, toBottom } = useChatScroll(log);
  const atEnd = !away;
  const seenMessages = useRef(new Set<string>());
  /** The box, for the keyboard's switch (`TermKeys`). */
  const box = useRef<ComposerInputHandle | null>(null);
  // As tall as its lines, up to the capsule's ceiling (V05).

  const refresh = useCallback(() => {
    void khorAgent("read", id === 'wide/all' ? agentHome.current : '', {session:id}).then((value) => {
      if (currentId.current !== id) return;
      agentHome.current = value.config?.home ?? '';
      setAgent(value);
    }, () => {});
    machineLog(id).then(
      (l) => { if (currentId.current === id) setReadout({ id, log: l }); },
      // A poll that threw on a blip must not take the screen down;
      // the last read stays up (the sessions poll's rule).
      () => {},
    );
  }, [id]);

  useEffect(() => {
    setReadout(null);
    setAgent(null); agentHome.current = '';
    seenMessages.current = new Set();
    refresh();
    const t = setInterval(refresh, POLL_MS);
    return () => clearInterval(t);
  }, [refresh]);

  /** The machines name the local landing of a file. */
  const [machines, setMachines] = useState<DeviceRow[]>([]);
  useEffect(() => {
    let live = true;
    fetchDevices().then(
      (rows) => live && setMachines(rows),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  /** The API's spelling of this machine: a chip shows its own landing. */
  const landsOn = machines.find((r) => r.me)?.name ?? "";
  /** **The `@机器` filter** (phase 5): only the messages pushed to that
      machine, by device id; `null` is all. How the messages for one
      machine are found — there is no view of them on its page. */
  const [only, setOnly] = useState<{ device: string; name: string } | null>(null);
  const shownMsgs = log ? (only ? log.messages.filter((m) => m.to.some((t) => t.device === only.device)) : log.messages) : [];

  // A read receipt covers only the snapshot actually painted at the tail.
  // The node may already hold later messages when this request arrives.
  useEffect(() => {
    if (!active || hidden || !atEnd || only || !log) return;
    const messages = log.messages.map(({ id, at_ms }) => ({ id, at_ms }));
    const keys = messages.map((m) => JSON.stringify([m.id, m.at_ms]));
    if (keys.every((key) => seenMessages.current.has(key))) return;
    const frame = requestAnimationFrame(() => {
      const el = scroller.current;
      if (!el || document.hidden || !document.hasFocus() || (!stickToEnd.current && el.scrollHeight > el.clientHeight) || el.scrollHeight - el.scrollTop - el.clientHeight >= 40) return;
      void markSeenSnapshot(id, messages).then(() => {
        if (currentId.current === id) keys.forEach((key) => seenMessages.current.add(key));
      }, () => {});
    });
    return () => cancelAnimationFrame(frame);
  }, [id, log, active, hidden, atEnd, only]);

  // Restore a note handed in from another part of the app.
  useEffect(() => {
    const d = takeDraft();
    if (d === null) return;
    setDraft(d);
    requestAnimationFrame(() => {
      const el = box.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(d.length, d.length);
    });
  }, []);

  // The same retained draft and picker as ACP, with a Khor-owned transport.
  const [into,setInto]=useState<string|null>(null),[dropping,setDropping]=useState(false);
  useEffect(()=>{setInto(null);},[id]);
  const home=machines.find(row=>row.id===agent?.config?.home);
  const attachmentMachine=id==='wide/all'||home?.me?null:home?.name??agent?.config?.home??null;
  const attachments=useKhorFiles(id,into,attachmentMachine);
  const pendingFiles=composerFiles('khor:'+id),pending=attachments.items;
  useUpdateBlocker("attachments",pending.length>0);
  const dropBox=useRef<HTMLDivElement>(null),composerColumn=useRef<HTMLDivElement>(null),sendLock=useRef(false);
  const attachmentPanel=useComposerFilePicker({field:()=>box.current?.element,scope:id,active:active&&!hidden});
  const attachmentSources=pendingFileSources(pending,attachmentMachine,landsOn);
  const pendingKeyFor=(entry:Attachment)=>attachments.fileFor(entry)?.key;
  const attach=()=>{setRefused(null);attachmentPanel.show();};
  useEffect(()=>{if(pending.some(file=>file.path===null&&(!file.transfer||file.transfer.state==='awaiting'))&&!attachmentPanel.open)attachmentPanel.show();},[pending,attachmentPanel.open,attachmentPanel.show]);
  useEffect(()=>{
    if(!inApp||!active||hidden)return;
    return listenNativeDragDrop(event=>{
      const bounds=dropBox.current?.getBoundingClientRect();
      if(event.payload.type==='leave'||!bounds){setDropping(false);return;}
      const x=event.payload.position.x/devicePixelRatio,y=event.payload.position.y/devicePixelRatio;
      const over=x>=bounds.left&&x<=bounds.right&&y>=bounds.top&&y<=bounds.bottom;
      if(event.payload.type!=='drop'){setDropping(over);return;}
      setDropping(false);
      if(over&&event.payload.paths.length){attachments.addLocalPaths(event.payload.paths);setRefused(null);}
    });
    // The subscription belongs to this conversation; preparation resolves home again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  },[id,active,hidden,attachmentMachine]);

  const commandMenuId=useId();
  const [pick, setPick] = useState(0);
  const commands = agentCommands((agent?.data as {commands?: unknown} | null)?.commands);
  const commandCompletion = useAgentCommandCompletion({scope: id, commands, text: draft, onChange: setDraft, input: box,
    enabled: active && !hidden,
    references: agent?.config && !attachments.busy && !sending && !attachmentPanel.open ? {
      machine: agent.config.home, root: sessionCwd(sessions.find(row=>row.id===id)) ?? '', from: attachmentMachine,
      shown: home?.shown ?? home?.name ?? '会话所在机器', selected: attachmentSources,fileFor:attachments.fileFor, onChoose: (entry, replaced) => {
        for (const child of replaced) {const key = pendingKeyFor(child); if (key) attachments.remove(key);}
        return attachments.addSources([entry])[0];
      },onRemove:entry=>{const key=pendingKeyFor(entry);if(key)attachments.remove(key);},
    } : undefined});
  const choices = commandCompletion.choices;
  const pickerOpen = commandCompletion.open;
  const choose = (name: string) => {
    commandCompletion.choose(name); setPick(0);
  };

  const send = async ():Promise<boolean> => {
    if(sendLock.current||sending||attachments.busy)return false;
    const chosen=pendingFiles.snapshot(),text=draft.trim();
    if((!text&&!chosen.length)||!composerReady(chosen))return false;
    const agentPrompt=text.startsWith('/')||(id==='wide/all'?text.length>0&&chosen.length===0:text.length>0||chosen.length>0);
    if(agentPrompt&&!agent?.config){setRefused(gui.agent_choose_first);return false;}
    const went=new Set(chosen.map(item=>item.key));
    const editing=sessionDrafts.current(`khor:${id}`),editorToken=crypto.randomUUID();
    sessionDrafts.begin(`khor:${id}`,editorToken,editing?.text.trim()===text?editing.id:null);
    sendLock.current=true;setSending(true);setRefused(null);
    try{
      // Migrate a retained old native selection without trusting a path from
      // the viewing machine as a path on a remote agent's execution home.
      for(const item of chosen)if(!item.source&&item.path)pendingFiles.patch(item.key,{source:pathAttachment(item.path,null,landsOn),reference:false});
      const prepared=await attachments.prepare(),paths=prepared.flatMap(item=>item.path?[item.path]:[]);
      // A label arriving later cannot change a retried prompt or its receipt.
      const agentInput=withNamedAttachments(text,paths,home?.shown??'会话所在机器');
      const identity=JSON.stringify([text,paths,agent?.config?.home??null]);
      if(agentPrompt&&khorPendingRuns.get(id)?.identity!==identity)khorPendingRuns.set(id,{identity,input:agentInput,token:crypto.randomUUID()});
      const issued=khorPendingRuns.get(id);
      await (agentPrompt?khorAgent('prompt',agent!.config!.home,{text:issued!.input,token:issued!.token,session:id}):compose(text,paths));
      sessionDrafts.committed(editorToken);syncSessionDrafts();
      for(const key of went)pendingFiles.remove(key);
      if(khorPendingRuns.get(id)===issued)khorPendingRuns.delete(id);
      if(currentId.current===id){toBottom();refresh();if(chosen.length&&box.current?.element)requestAnimationFrame(()=>{if(box.current?.element)raiseKeyboard(box.current.element);});}
      return true;
    }catch(error){sessionDrafts.failed(editorToken);if(currentId.current===id)setRefused(said(error));return false;}
    finally{sendLock.current=false;if(currentId.current===id)setSending(false);}
  };
  const ready = draft.trim()!==""||pending.length>0;

  return (
    <ImageAnnotationTarget value={{id,kind:'khor',title:sessions.find(row=>row.id===id)?.title??'当前会话'}}><div ref={dropBox} data-chat-surface data-machine-chat className={cn("flex min-h-0 flex-1 flex-col",dropping&&"ring-2 ring-inset ring-ring")}
      onDragOver={event=>{if(!active||!event.dataTransfer.types.includes('Files'))return;event.preventDefault();setDropping(true);}}
      onDragLeave={event=>{if(!event.currentTarget.contains(event.relatedTarget as Node|null))setDropping(false);}}
      onDrop={event=>{setDropping(false);if(!active||!event.dataTransfer.files.length)return;event.preventDefault();try{attachments.addFiles([...event.dataTransfer.files]);setRefused(null);}catch(error){setRefused(said(error));}}}>
      <div data-scroll-viewport className="relative flex min-h-0 flex-1 flex-col">
      <ScrollArea
        ref={scroller}
        // The deck folds while the messages are read (UX-13, `lib/deck-fold`).
        data-machine-chat-scroll
        data-glisse-backdrop=""
        onScroll={onScroll}
        onClickCapture={captureDisclosure}
        // The messages are read and copied (app.css 选字与手).
        data-selectable
        viewportClassName="min-h-0 flex-1 bg-background px-4 pb-3 [overflow-anchor:none]" className="h-full min-h-0 min-w-0 flex-1" bar="var(--band-h, 0px)"
      >
        {/* The same reading column the agent conversation is set in
            (`ChatView`), and it is here because of 两端对齐的是事实
            (docs/UX.md): a message is read the same way whichever
            conversation it arrived in, so the two faces may not be two
            different sizes of type. What is *not* copied over is that
            face's controls — this one has its own.

            The measure is an em, so it and `text-read` ride together. */}
        <div ref={column} data-chat-column className="mx-auto w-full max-w-measure space-y-2 pt-3 text-read">
        {log && log.broken > 0 && (
          <div data-chat-broken className="text-center text-caption text-muted-foreground">
            {cli.broken_blocks(log.broken)}
          </div>
        )}
        {only && (
          <div data-at-only={only.name} className="flex items-center justify-center gap-in text-caption text-muted-foreground">
            <span>{gui.at_only(only.name)}</span>
            <Button size="sm" variant="ghost" data-at-only-clear onClick={() => setOnly(null)}>
              {gui.at_only_clear}
            </Button>
          </div>
        )}
        {shownMsgs.map((m, i) => (
          <MsgLine
            key={m.id}
            session={id}
            m={m}
            latestReply={m.id === latestReplyId}
            stamp={stampFor(m, i === 0 ? null : shownMsgs[i - 1])}
            machine={landsOn}
            me={machines.find((r) => r.me)?.id ?? ""}
            onOnly={(device, name) => setOnly((now) => (now?.device === device ? null : { device, name }))}
            onChanged={refresh}
            onSession={onSession}
            linked={m.command?.session ? sessions.find((row) => row.id === m.command?.session) : undefined}
          />
        ))}
        </div>
      </ScrollArea>
      </div>
      {/* The node's refusal, where the act was started (the pin's rule):
          a target not reachable names the machine, and nothing was sent. */}
      {refused && (
        <div data-post-refused className="flex-none border-t px-3 py-1 text-caption text-state-failed">
          {refused}
        </div>
      )}
      {/* Share the transcript's text edges, including when the composer
          moves into the session deck. Glass extends outside those edges. */}
      <DraftAlternatives draftKey={`khor:${id}`} />
      <ConversationComposer readingViewport={scroller}>
      <div className="flex-none px-row pt-in pb-in">
      <div ref={composerColumn} data-composer-column className="relative mx-auto flex w-full flex-col text-read">
        <AgentCommandMenu id={commandMenuId} commands={choices} files={commandCompletion.files} pick={pick} onPick={choose}
          fileState={commandCompletion.fileState} onFileToggle={commandCompletion.toggleFile} onFilePreview={commandCompletion.previewFile}
          onEnter={name=>{commandCompletion.enter(name);setPick(0);}} canGoUp={commandCompletion.canGoUp} onUp={()=>{commandCompletion.up();setPick(0);}} />
        <ComposerFilePreview entry={commandCompletion.preview} items={pending} onClose={commandCompletion.closePreview}/>
        <ComposerAttachmentPicker id={attachmentPanel.id} open={attachmentPanel.open} machine={attachmentMachine}
          initial={pending.filter(file=>file.path===null&&(!file.transfer||file.transfer.state==='awaiting')).flatMap(file=>file.source?[file.source]:[])}
          existing={pendingFileSources(pending.filter(file=>file.path!==null||file.transfer&&file.transfer.state!=='awaiting'),attachmentMachine,landsOn)}
          into={into} onInto={setInto} destinationBusy={attachments.items.some(fileTransferring)} onCancel={()=>{attachments.discardUnconfirmed();attachmentPanel.close();}}
          onConfirm={entries=>{const confirmed=attachments.confirm(entries);attachmentPanel.close();box.current?.appendFiles(confirmed);}}/>
        {runningAgent?.status === "blocked" && (
          <div data-chat-turn-progress="confirmation" className="flex items-center gap-in pb-xxs text-caption text-state-blocked">
            <IconShield className="size-4" />{gui.chat_confirmation}
          </div>
        )}
        <Composer stacked
          floating={showReturn && <ScrollToBottom data-machine-chat-bottom material="conversation" placement="composer" onClick={toBottom}/>}
          attachmentPreview={<ComposerAttachments key={id} items={pending}
            onAdd={sending||attachments.busy ? undefined : attach}
            onRemove={key=>{attachments.remove(key);if(pending.find(item=>item.key===key)?.error)setRefused(null);}}
            onRetry={key=>{attachments.retry(key);setRefused(null);}} busy={sending||attachments.busy}
            machine={home?.name??landsOn} here={attachmentMachine===null}
            destination={<AttachmentDestination showLabel className="border-0" machine={attachmentMachine} into={into} onInto={setInto} busy={sending||attachments.busy||attachments.items.some(fileTransferring)}/>}
          />}
          lead={<>
            <SessionAdd onAttach={attach} open={attachmentPanel.open} controls={attachmentPanel.id} onClose={()=>attachmentPanel.close()}/>
            <ModeSeat current="per-tool" word={gui.chat_access_per_tool} currentNote={gui.chat_access_per_tool_note}/>
          </>}
          trail={
            <>
              <KhorHeader session={id} view={agent} onChanged={setAgent} disabled={!!runningAgent} updates={agentUpdates} />
              <KhorSend session={id} record={runningAgent} onStopped={refresh} ready={ready} blocked={!composerReady(pending)} sending={sending} onSend={send} />
            </>
          }
        >
        <ComposerInput key={id}
          ref={box}
          files={pending} onReferencesChange={attachments.syncReferences} onPreview={commandCompletion.previewSource}
          data-chat-composer
          onPaste={event=>{const files=[...event.clipboardData.files];if(!files.length)return;event.preventDefault();try{attachments.addFiles(files);setRefused(null);}catch(error){setRefused(said(error));}}}
          aria-label={gui.message_text}
          role="combobox"
          aria-autocomplete="list"
          aria-haspopup="listbox"
          aria-controls={pickerOpen?commandMenuId:undefined}
          aria-activedescendant={choices.length?`${commandMenuId}-${Math.min(pick,choices.length-1)}`:undefined}
          aria-expanded={pickerOpen}
          // The same word the agent conversation's capsule wears: one
          // capsule, one invitation (the closing pass, 2026-10-03).
          placeholder="发消息…"
          // Return sends, and the soft keyboard's key says so (Shift+Enter
          // on a hardware keyboard breaks the line).
          enterKeyHint="send"
          // Command names and paths keep their spelling.
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          value={draft}
          rows={1}
          onChange={(selection) => {
            setDraft(selection.value);
            commandCompletion.track(selection);
            setPick(0);
          }}
          onSelect={selection => {if(commandCompletion.track(selection))setPick(0);}}
          onFocus={commandCompletion.focus}
          onBlur={commandCompletion.blur}
          onKeyDown={(e) => {
            if (imeKey(e)) return;
            if (e.key === 'Tab' && !e.altKey && !e.ctrlKey && !e.metaKey) {
              if (commandCompletion.tab(choices[Math.min(pick, choices.length - 1)]?.name, e.shiftKey)) {e.preventDefault();setPick(0);}
              return;
            }
            if (pickerOpen && choices.length > 0) {
              // While the picker is open the keys belong to it: Enter
              // chooses rather than sends.
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                const step = e.key === "ArrowDown" ? 1 : choices.length - 1;
                setPick((p) => (p + step) % choices.length);
                return;
              }
              if (e.key === "Enter") {
                e.preventDefault();
                choose(choices[Math.min(pick, choices.length - 1)].name);
                return;
              }
            }
            if (pickerOpen && e.key === "Escape") {
              e.preventDefault();
              commandCompletion.dismiss();
              return;
            }
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              send();
            }
          }}
          // No size of its own, for the reason the shared box gives up
          // its own (`ui/textarea`): the size belongs to the column this
          // sits in, and a person should write in the size they read in.
          data-composer-text
          className={`${COMPOSER_TEXT} w-full flex-none`}
        />
        </Composer>

      </div>
      </div>
      </ConversationComposer>
      {/* ⚠️ 墓碑 (round UX-3): the keyboard switch in the bar. The box raises
          the keyboard and a drag down over the content lowers it
          (`SessionScreen`); a third way was a second door. */}
    </div></ImageAnnotationTarget>
  );
}

/** WeChat's clustering distance: two messages further apart than this
    get a time over the later one. One constant, one home. */
const CLUSTER_GAP_MS = 5 * 60_000;

/** The viewer's civil date of a moment — the ledger is read where the
    reader sits, whatever clock the sender wrote on (`Message::at`). */
function civilDay(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

function clock(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/**
 * What stands over a message, if anything: a day line where the civil
 * day turns (今天 / 昨天 / the date itself — a ledger has dates or it
 * is not a ledger), a bare clock where the same day pauses longer than
 * one cluster. The words are the catalog's; the date and the clock are
 * data, not copy.
 */
function stampFor(m: ChatMsgRow, prev: ChatMsgRow | null): string | null {
  const day = civilDay(m.at_ms);
  if (prev === null || civilDay(prev.at_ms) !== day) {
    const now = new Date();
    const today = civilDay(now.getTime());
    const yesterday = civilDay(now.getTime() - 24 * 60 * 60_000);
    const name = day === today ? gui.today : day === yesterday ? gui.yesterday : day;
    return `${name} ${clock(m.at_ms)}`;
  }
  if (m.at_ms - prev.at_ms > CLUSTER_GAP_MS) return clock(m.at_ms);
  return null;
}

function MsgLine({
  session,
  m,
  stamp,
  latestReply,
  machine,
  me,
  onOnly,
  onChanged,
  onSession,
  linked,
}: {
  session: string;
  m: ChatMsgRow;
  stamp: string | null;
  latestReply: boolean;
  machine: string;
  /** This machine's device id: its own move is the chip's to say. */
  me: string;
  /** A target pressed: the conversation narrows to that machine. */
  onOnly: (device: string, name: string) => void;
  onChanged: () => void;
  onSession?: (id: string) => void;
  linked?: SessionRow;
}) {
  return (
    <>
      {stamp && (
        <div data-msg-stamp className="pt-1 text-center text-caption tabular-nums text-muted-foreground">
          {stamp}
        </div>
      )}
    <div data-msg={m.id} className={cn("flex", m.command?.agent ? "w-full" : m.from_me ? "justify-end" : "justify-start")}>
      <div className={m.command?.agent ? "min-w-0 w-full" : "max-w-[85%]"}>
        {/* The sender, over the bubble — the name as written, never
            re-resolved (`Sender`'s rule), and only where it informs:
            own messages sit on their own side already. */}
        {!m.from_me && !m.command?.agent && (
          <div data-msg-from className="mb-0.5 text-caption text-muted-foreground">
            {m.from}
          </div>
        )}
        {!m.retracted && m.to.length > 0 && <Targets m={m} me={me} onOnly={onOnly} />}
        {m.retracted ? (
          <div className="text-caption text-muted-foreground">{cli.retracted}</div>
        ) : m.command ? (
          <ConsoleResult session={session} command={m.command} latestReply={latestReply} onSession={onSession} linked={linked} />
        ) : m.text !== null ? (
          // **A word longer than the bubble breaks inside the bubble**
          // (afix-a; the audit's S2: a long URL ran past the bubble and
          // off a phone's screen, its tail unreadable). `anywhere`, so a
          // URL with no break of its own still wraps.
          <MessageActions text={m.text} atMs={m.at_ms} align={m.from_me?'end':'start'}><div
            data-msg-text
            className={cn(
              "whitespace-pre-wrap [overflow-wrap:anywhere] rounded-lg px-3 py-1.5 text-read-ink",
              m.from_me ? "bg-accent" : "border bg-card",
            )}
          >
            {m.text}
          </div></MessageActions>
        ) : m.files !== null ? (
          <>
            {m.note && (
              <div
                data-msg-note
                className={cn(
                  "mb-1 whitespace-pre-wrap [overflow-wrap:anywhere] rounded-lg px-3 py-1.5 text-read-ink",
                  m.from_me ? "bg-accent" : "border bg-card",
                )}
              >
                {m.note}
              </div>
            )}
            <FileChip m={m} machine={machine} onChanged={onChanged} />
          </>
        ) : (
          // A body kind this build cannot read — said out loud rather
          // than rendered blank (`MsgBody::Unknown`'s rule).
          <div className="text-caption text-muted-foreground">{cli.unknown_body(m.unknown ?? "")}</div>
        )}
      </div>
    </div>
    </>
  );
}

/**
 * A file message: the summary that travelled the conversation, and how
 * its move stands as the receiver wrote it — the same on every device.
 * While it moves: how far, and × to cancel (nothing partial stays).
 * Landed: where, pressed to open it (copy the path and 在文件视图中打开
 * are there). Failed: the receiver's sentence and 重试; cancelled: said,
 * with 重试. The receiver's own seat also wears the state word.
 */
function FileChip({
  m,
  machine,
  onChanged,
}: {
  m: ChatMsgRow;
  machine: string;
  onChanged: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const [looking, setLooking] = useState<string | null>(null);
  useEffect(() => {
    if (failed === null) return;
    const t = window.setTimeout(() => setFailed(null), YIELD_MS);
    return () => window.clearTimeout(t);
  }, [failed]);
  const size = (m.files ?? []).reduce((n, f) => n + f.size, 0);
  // An offer waits for this machine's 接收; a file pushed here is on its
  // way by itself (not started yet included); the machine that sent it
  // has nothing to move.
  const sent = m.from_me;
  const waiting = !sent && !m.pushed && !m.retracted && m.step === null;
  const moving = !sent && !m.retracted && (m.step === "moving" || (m.pushed && m.step === null));
  const pct = size > 0 ? Math.min(100, Math.floor((m.moved * 100) / size)) : 0;
  const act = (p: Promise<unknown>) => {
    setBusy(true);
    p.then(
      () => {
        setBusy(false);
        onChanged();
      },
      (e: unknown) => {
        setBusy(false);
        setFailed(String(e instanceof Error ? e.message : e));
      },
    );
  };
  return (
    <div
      data-msg-files
      data-file-step={m.step ?? "waiting"}
      className={cn(
        "flex flex-col gap-1 rounded-lg px-3 py-2 text-callout",
        m.from_me ? "bg-accent" : "border bg-card",
      )}
    >
      {/* The file leads with the family's own mark and its name at
          title weight: a document being handed over is the thing this
          message *is*, not a line in it. Size rides under the name. */}
      {(m.files ?? []).map((f) => (
        <div key={f.name} className="flex items-center gap-2">
          <FileKindIcon name={f.name} className="size-4" />
          <div className="min-w-0">
            <div data-file-name className="truncate font-title">
              {f.name}
            </div>
            <div className="text-caption tabular-nums text-muted-foreground">{fmtSize(f.size)}</div>
          </div>
        </div>
      ))}
      {sent && (
        // The sender's seat: its own offer is nothing to receive — no
        // 接收, no failure — only the count beside.
        <span data-bcast-own className="text-caption text-muted-foreground">
          {gui.bcast_own}
        </span>
      )}
      {sent && m.got !== null && m.of !== null && (
        // The sender's chip counts the machines that have it, read off
        // the records the receivers wrote.
        <span data-bcast-count={`${m.got}/${m.of}`} className="text-caption tabular-nums text-muted-foreground">
          {gui.bcast_count(m.got, m.of)}
        </span>
      )}
      {waiting && (
        <div className="flex items-center justify-between gap-2">
          <span data-bcast-waiting className="text-caption text-muted-foreground">
            {gui.bcast_waiting}
          </span>
          <Button size="sm" data-bcast-take disabled={busy} aria-busy={busy || undefined} onClick={() => act(retryTransfer(m.id))}>
            {gui.bcast_take}
          </Button>
        </div>
      )}
      {moving && !m.pushed && (
        <span data-bcast-taking className="text-caption text-muted-foreground">
          {gui.bcast_taking}
        </span>
      )}
      {moving && (
        <div className="flex items-center gap-2">
          <Progress
            data-file-progress={pct}
            aria-label={gui.bcast_taking}
            value={pct} max={100}
            className="min-w-0 flex-1"
          />
          <span className="flex-none text-caption tabular-nums text-muted-foreground">
            {fmtSize(m.moved)} / {fmtSize(size)}
          </span>
          <Button
            size="sm"
            variant="ghost"
            data-file-stop
            aria-label={gui.file_stop}
            disabled={busy}
            onClick={() => act(stopTransfer(m.id))}
          >
            ×
          </Button>
        </div>
      )}
      {m.step === "landed" && (
        // Pulled from a machine that had it rather than the sender: which.
        <span data-bcast-landed data-bcast-via={m.via ?? undefined} className="text-caption text-muted-foreground">
          {m.via ? gui.bcast_landed_via(m.via) : gui.bcast_landed}
        </span>
      )}
      {m.step === "landed" &&
        m.landed.map((p) => (
          <button
            key={p}
            type="button"
            data-file-landed={p}
            className="min-w-0 text-left text-caption text-muted-foreground"
            onClick={() => setLooking(p)}
          >
            <PathCut text={p} className="min-w-0" />
          </button>
        ))}
      {(m.step === "failed" || m.step === "stopped") && (
        <div className="flex items-center justify-between gap-2">
          <span
            data-file-why
            className={cn("min-w-0 text-caption", m.step === "failed" ? "text-state-failed" : "text-muted-foreground")}
          >
            {m.step === "failed" ? gui.file_failed(m.why ?? "") : gui.file_stopped}
          </span>
          <Button size="sm" data-file-retry disabled={busy} aria-busy={busy || undefined} onClick={() => act(retryTransfer(m.id))}>
            {/* A cancelled offer is received again; anything else that
                broke is tried again. */}
            {m.step === "stopped" && !m.pushed ? gui.bcast_take : gui.region_retry}
          </Button>
        </div>
      )}
      {failed !== null && (
        <span data-file-act-failed className="text-caption text-state-failed">
          {failed}
        </span>
      )}
      <FilePreview machine={machine} here shown="" path={looking} onClose={() => setLooking(null)} />
    </div>
  );
}

/**
 * **The machines a message was pushed to** (phase 5), over its bubble:
 * `@名字` by today's name (a renamed machine shows its new name), the
 * directory named there, and on a file, how that machine's move stands —
 * its own record, the same on every device. This machine's own move is
 * the chip's to say (the bar, the path, the sentence), not said twice.
 */
function Targets({ m, me, onOnly }: { m: ChatMsgRow; me: string; onOnly: (device: string, name: string) => void }) {
  return (
    <div data-msg-to className={cn("mb-0.5 flex flex-wrap gap-x-row gap-y-xxs text-caption", m.from_me && "justify-end")}>
      {m.to.map((t) => (
        <span key={t.device} data-msg-target={t.name} data-target-step={t.step ?? undefined} className="flex min-w-0 items-baseline gap-in">
          {/* Pressed, the conversation narrows to this machine (the
              `@机器` filter); pressed again, it opens out. */}
          <button
            type="button"
            data-msg-target-only={t.name}
            className="truncate text-left text-muted-foreground hover:text-foreground"
            onClick={() => onOnly(t.device, t.name)}
          >
            @{t.name}
            {t.path ? `:${t.path}` : ""}
          </button>
          {m.files !== null && t.step !== null && t.device !== me && (
            <span className={cn("flex-none", t.step === "failed" ? "text-state-failed" : "text-muted-foreground")}>
              {t.step === "landed"
                ? gui.at_pushed
                : t.step === "moving"
                  ? gui.at_pushing
                  : t.step === "failed"
                    ? gui.at_push_failed(t.why ?? "")
                    : gui.at_push_stopped}
            </span>
          )}
        </span>
      ))}
    </div>
  );
}
