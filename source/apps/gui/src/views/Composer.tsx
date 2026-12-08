import {ScrollArea} from '@/components/ScrollArea';
import {useComposeLayout} from '@/hooks/use-compose-layout';
import {useComposeNavigation} from '@/components/SessionBar';
import {GlassSurface} from "@/components/GlassSurface";
import {ConversationGlass, useConversationGlass} from '@/components/ConversationGlass';
/**
 * **The conversation's input: one glass capsule** (the redesign,
 * 2026-10-02, the owner after Gemini's: 「gui 的 session 会话, 输入栏现在
 * 很丑, 改成这样. 这里的 Pro 下箭头, 是权限设置. 运行中发送改为中断按钮」).
 *
 * ＋ at the left end, the text, the permission mode as a word with a
 * chevron, and at the far end send (only once there is something to
 * send) or, while a turn is running, the interrupt in the same seat.
 * Everything is inside the one capsule: `--composer-h` tall at one line,
 * its ends round at that height and kept at that radius as the text
 * grows (a rounded rectangle, not a pill of growing radius). The
 * controls stand on the last line — bottom-aligned, so typing does not
 * walk them up the screen.
 *
 * Agent conversations use two rows: the writing or confirmation
 * surface, then the controls. Machine notes keep the inline variant.
 */

import { useEffect, useLayoutEffect, useRef, useState, type ComponentType, type ReactNode } from "react";

import { IconChevronUp, IconPermission, IconPlus } from "@/components/icons";
import { arc, ARC0, SPAN } from "@/components/Face";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import {ActionMenu,type ActionMenuEntry} from '@/components/ui/action-menu';
import { gui } from "@/gen/catalog";
// `82K`, `1.2M`: a token count a person reads at a glance (K / M / B, UX-50).
import { tokensShort as compact } from "@/lib/tokens";
import { cn } from "@/lib/utils";
import { gaugeColor } from "@/lib/vitals";

/** Our glass menu (`FloatNav`'s 更多, the page field's machines). */
/** Our glass menu, as a popover wears it (the who panel): the one menu's
    material and geometry (`ui/dropdown-menu`). */
const MENU = "rounded-menu p-menu-inset text-foreground";

/** What the text keeps while typing before the who seat gives way. */
const TEXT_FLOOR_SEAT = 120;

/**
 * The capsule. One of its parts is decided by **its own width**, not the
 * window's: the who seat (`[data-composer-seat]`), which gives way while
 * there is text to send (`seatYields`) and the text would keep less
 * than `TEXT_FLOOR_SEAT` — on a 390 phone with the longest mode word.
 *
 * The stacked variant has a dedicated control row and does not need
 * this width-based decision.
 */
export function Composer({
  lead,
  children,
  trail,
  seatYields = false,
  stacked = false,
  attachments,
  attachmentPreview,
  confirmation,
  inputDuringConfirmation = false,
  floating,
}: {
  lead?: ReactNode;
  children: ReactNode;
  trail?: ReactNode;
  seatYields?: boolean;
  stacked?: boolean;
  attachments?: ReactNode;
  attachmentPreview?: ReactNode;
  confirmation?: ReactNode;
  inputDuringConfirmation?: boolean;
  floating?: ReactNode;
}) {
  const cap = useRef<HTMLDivElement>(null);
  const glass = useConversationGlass();
  const Surface = glass ? ConversationGlass : GlassSurface;
  const composeNavigation=useComposeNavigation();
  useComposeLayout(cap,composeNavigation,stacked);
  const [seatGone, setSeatGone] = useState(false);
  const seatW = useRef(0);
  const measure = useRef(() => {});
  measure.current = () => {
    const el = cap.current;
    if (!el) return;
    const cs = getComputedStyle(el);
    const gap = parseFloat(cs.columnGap) || 0;
    const inner = el.clientWidth - (parseFloat(cs.paddingLeft) || 0) - (parseFloat(cs.paddingRight) || 0);
    const seat = el.querySelector<HTMLElement>("[data-composer-seat]");
    if (seat && seat.offsetWidth > 0) seatW.current = seat.offsetWidth;
    // Controls that take space beside the text.
    const others = [...el.children].filter(
      (k): k is HTMLElement => k instanceof HTMLElement && !k.matches("[data-composer-text], [data-scroll-return], [data-composer-attachment-preview], [data-composer-attachment-details]") && !['absolute','fixed'].includes(getComputedStyle(k).position) && k.offsetWidth > 0,
    );
    const free = inner - others.reduce((n, k) => n + k.offsetWidth + gap, 0);
    // With the seat back in, what the text would keep.
    const withSeat = seatGone ? free - seatW.current - gap : free;
    const gone = seatYields && seatW.current > 0 && withSeat < TEXT_FLOOR_SEAT;
    if (gone !== seatGone) setSeatGone(gone);
  };
  useLayoutEffect(() => { if (!stacked) measure.current(); });
  useEffect(() => {
    if (stacked) return;
    const el = cap.current;
    if (!el) return;
    const ro = new ResizeObserver(() => measure.current());
    ro.observe(el);
    return () => ro.disconnect();
  }, [stacked]);
  return (
    <Surface
      ref={cap}
      data-chat-box
      data-session-glass={glass||undefined}
      data-lab-compose-input={composeNavigation||undefined}
      data-seat-gone={seatGone || undefined}
      data-chat-compose-stacked={stacked || undefined}
      className={cn("relative flex min-h-composer min-w-0 flex-1 gap-1 rounded-composer p-1.5 data-[seat-gone]:[&_[data-composer-seat]]:hidden",
        stacked ? "flex-col items-stretch" : "items-end")}
    >
      {(!confirmation || inputDuringConfirmation) && attachmentPreview}
      {stacked ? <>
        {confirmation && <ScrollArea data-chat-turn-progress="confirmation"
          viewportClassName="overscroll-contain px-in" className="min-h-0 max-h-[min(40dvh,var(--chat-box))]">{confirmation}</ScrollArea>}
        <div className={confirmation && !inputDuringConfirmation ? "hidden" : "flex min-w-0 flex-col gap-xxs"}>
          {attachments}
          {children}
        </div>
        <div data-composer-actions className="flex min-w-0 items-center gap-xxs">
          {lead}
          <span className="min-w-0 flex-1"/>
          {trail}
        </div>
      </> : <>{lead}{children}{trail}</>}
      {floating}
    </Surface>
  );
}

/** The text starts at the controls' height and scrolls once it reaches its cap. */
export const COMPOSER_TEXT =
  "min-h-composer-item min-w-0 resize-none self-center border-0 bg-transparent px-in py-[calc((var(--composer-item)-1lh)/2)] outline-none shadow-none placeholder:text-muted-foreground focus-visible:ring-0";

/** **A glyph-only seat names itself** (W-V7): its word as a tooltip,
    wrapped around whatever trigger it already is. */
export function Tip({ label, children }: { label: string; children: ReactNode }) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>{children}</TooltipTrigger>
      <TooltipContent side="top">{label}</TooltipContent>
    </Tooltip>
  );
}

/** ＋ as a plain glyph button (the menu or the picker hangs off it). */
export function PlusSeat({expanded=false,...props}: React.ComponentProps<"button">&{expanded?:boolean}) {
  return (
    <Button
      type="button"
      data-slot="button"
      aria-label={gui.chat_add}
      {...props}
      data-glass-hit
      variant="ghost" size="auto" data-composer-action
      icon={<IconPlus className={cn('transition-transform',expanded&&'rotate-45')}/>}
      className={cn("composer-icon-action flex-none text-foreground", props.className)}
    />
  );
}

/** Send: the brand's one solid circle. */
export function SendSeat({
  onSend,
  disabled,
  busy,
  keepFocus = false,
}: {
  onSend: () => void;
  disabled?: boolean;
  busy?:boolean;
  /** The press leaves the focus in the text, so the keyboard stays up
      for the next line (a 留言, P7: Messages' way). Without it the press
      takes the focus, as a button does, and the keyboard goes down. */
  keepFocus?: boolean;
}) {
  return (
    <Button
      type="button"
      data-slot="button"
      data-chat-send
      aria-label={gui.send_it}
      disabled={disabled}
      onMouseDown={keepFocus ? (e) => e.preventDefault() : undefined}
      onClick={onSend}
      loading={busy}
      variant="primary"
      size="auto" data-composer-action
      icon={<IconChevronUp />}
      className="composer-icon-action flex-none"
    />
  );
}

/** Interrupt, in send's seat while a turn runs: a filled rounded square
    on a round button, no word (the name is the tooltip's and a screen
    reader's). */
export function StopSeat({ onStop, tip }: { onStop: () => void; tip: boolean }) {
  const button = (
    <Button
      type="button"
      data-slot="button"
      data-chat-stop
      aria-label={gui.chat_stop}
      onClick={onStop}
      size="auto" variant="secondary" data-composer-action
      icon={<span aria-hidden className="size-[calc(var(--composer-item)/3)] rounded-(--stop-corner) bg-current" />}
      className="composer-icon-action flex-none"
    />
  );
  return tip ? (
    <Tooltip>
      <TooltipTrigger asChild>{button}</TooltipTrigger>
      <TooltipContent side="top">{gui.chat_stop}</TooltipContent>
    </Tooltip>
  ) : (
    button
  );
}

export type ModeChoice = {
  id: string;
  name: string;
  note: string | null;
  /** A mode the agent is in and does not offer: shown, chosen, not
      pressable (V09). */
  fixed?: boolean;
};

function permissionSymbol(mode: string) {
  switch (mode) {
    case 'per-tool':
    case 'default': return 'ask';
    case 'read-only': return 'ask';
    case 'plan': return 'plan';
    case 'workspace-write':
    case 'workspace': return 'workspace';
    case 'acceptEdits': return 'edit';
    case 'agent':
    case 'auto': return 'review';
    case 'bypassPermissions':
    case 'agent-full-access':
    case 'full-access': return 'full';
    case 'dontAsk': return 'deny';
    default: return 'custom';
  }
}

export function PermissionLabel({mode, children, note, compact = false}: {
  mode: string; children: ReactNode; note?: string | null; compact?: boolean;
}) {
  return <span data-permission-label={mode} className="inline-grid min-w-0 max-w-full grid-cols-[auto_minmax(0,1fr)] items-center gap-x-in gap-y-xxs">
    <span aria-hidden="true" className="permission-glyph"><IconPermission symbol={permissionSymbol(mode)}/></span>
    <span data-permission-title className={compact ? "truncate" : undefined}>{children}</span>
    {note && <small className="col-start-2">{note}</small>}
  </span>;
}

/** The composer shows the current mode. Agents that advertise choices also get a menu. */
export function ModeSeat({current,word,currentNote,choices,onPick,disabled=false}: {
  current: string;
  word: string;
  currentNote?: string | null;
  choices?: ModeChoice[];
  onPick?: (id: string) => void;
  disabled?: boolean;
}) {
  const quiet=useConversationGlass();
  const triggerClass = "composer-inline-trigger min-w-0";
  const triggerIcon = <IconPermission symbol={permissionSymbol(current)}/>;
  const tint = !quiet && permissionSymbol(current) === "full" ? "var(--destructive)" : undefined;
  const accessibleName = gui.chat_access_current(word);
  if (!choices?.some(choice=>!choice.fixed) || !onPick) {
    if (currentNote) return (
      <Popover>
        <PopoverTrigger asChild>
          <Button variant="ghost" data-chat-mode data-mode-id={current} aria-label={accessibleName} className={triggerClass} icon={triggerIcon} tint={tint}>{word}</Button>
        </PopoverTrigger>
        <PopoverContent align="start" side="top" aria-label={word} className="text-callout">{currentNote}</PopoverContent>
      </Popover>
    );
    return <span data-chat-mode data-mode-id={current} className={cn("flex min-w-0 items-center px-in text-body",!quiet&&permissionSymbol(current)==='full'?'text-destructive':'text-muted-foreground')}><PermissionLabel mode={current} compact>{word}</PermissionLabel></span>;
  }
  const visibleChoices = choices.some(choice=>choice.id===current) ? choices : [{id:current,name:word,note:currentNote??null,fixed:true}, ...choices];
  return <ActionMenu label={accessibleName} presentation="selection" side="top" align="start" width="var(--menu-wide)"
    trigger={<Button variant="ghost" data-chat-mode-menu data-mode-id={current} aria-label={accessibleName} disabled={disabled} className={triggerClass} icon={triggerIcon} tint={tint}>{word}</Button>}
    contentProps={{'data-chat-mode-list':true}}
    items={visibleChoices.map(choice=>({label:<PermissionLabel mode={choice.id} note={choice.note}>{choice.name}</PermissionLabel>,disabled:disabled||choice.fixed,
      checked:choice.id===current,role:'menuitemradio',description:choice.note??undefined,className:choice.note?'composer-lab-choice':undefined,
      mark:{'data-mode-option':choice.id,'data-full-access':permissionSymbol(choice.id)==='full'||undefined,'data-mode-fixed':choice.fixed||undefined,'data-on':choice.id===current||undefined},
      onSelect:()=>{if(!disabled&&choice.id!==current)onPick(choice.id);}}))}/>;
}

/** One of the agent's own settings, as the ＋ menu draws it. */
export type AddOption =
  | { kind: "switch"; id: string; name: string; category?: string | null; note: string | null; on: boolean; onToggle: () => void }
  | {
      kind: "values";
      id: string;
      name: string;
      category?: string | null;
      note: string | null;
      current: string;
      values: { value: string; name: string; note: string | null; heading: string | null }[];
      onPick: (value: string) => void;
    };

/**
 * **＋: what can go along with the line, then the agent's settings.**
 *
 * With nothing but attaching, ＋ is the file picker itself (`onAttach`);
 * with settings it opens a menu — attaching first, a hairline, then each
 * setting as it was drawn above the box: a switch, or a submenu of its
 * values. Nothing to attach and no settings: ＋ is not drawn.
 */
export function AddSeat({
  onAttach,
  onAttachMachine,
  options,
}: {
  onAttach?: () => void;
  /** A file already on the conversation's machine, by path (round CHAT):
      the item's label names the machine. */
  onAttachMachine?: { label: string; pick: () => void };
  options: AddOption[];
}) {
  if (!onAttach && options.length === 0) return null;
  if (options.length === 0 && !onAttachMachine)
    return (
      <Tip label={gui.chat_add}>
        <PlusSeat data-chat-add onClick={onAttach} />
      </Tip>
    );
  const entries:ActionMenuEntry[]=[
    ...(onAttach?[{label:gui.chat_attach,mark:{'data-chat-attach':true},onSelect:onAttach}]:[]),
    ...(onAttachMachine?[{label:onAttachMachine.label,mark:{'data-chat-attach-machine':true},onSelect:onAttachMachine.pick}]:[]),
    ...((onAttach||onAttachMachine)&&options.length?['separator' as const]:[]),
    ...options.map((option):ActionMenuEntry=>option.kind==='switch'
      ?{label:option.name,title:option.note??undefined,checked:option.on,role:'menuitemcheckbox',keepOpen:true,mark:{'data-chat-option':option.id},onSelect:option.onToggle}
      :{label:<><span className="min-w-0 flex-1">{option.name}</span><span className="text-muted-foreground">{option.values.find(v=>v.value===option.current)?.name??option.current}</span></>,title:option.note??undefined,mark:{'data-chat-option':option.id,'data-value':option.current},
        items:option.values.flatMap((value,index):ActionMenuEntry[]=>[
          ...(value.heading&&value.heading!==option.values[index-1]?.heading?[{label:value.heading,heading:true}]:[]),
          {label:value.name,title:value.note??undefined,checked:value.value===option.current,role:'menuitemradio',mark:{'data-option-value':value.value},onSelect:()=>option.onPick(value.value)},
        ])}),
  ];
  return <ActionMenu trigger={<PlusSeat data-chat-add title={gui.chat_add}/>} label={gui.chat_add} side="top" align="start" contentProps={{'data-chat-add-menu':true}} onCloseAutoFocus={event=>event.preventDefault()} items={entries}/>;
}

/** Who is answering: the agent's mark and name, the model it runs on,
    and how full its context is. Each absent when it is not known. */
export type Who = {
  Mark: ComponentType<{ className?: string }>;
  name: string | null;
  model: string | null;
  usage: { used: number; size: number } | null;
};


/**
 * **The context as a dial** (the owner, 2026-10-02: 「上下文用环表示,
 * 也就是我们额度那种环. 里面写数字」): the quota and machine dials' own
 * geometry (`components/Face`: `ARC0`, `SPAN`, `arc`), its gap at the
 * bottom, track and value with round caps, and the share as a bare number
 * inside. From 90 up the value and the number take the strain ink, as
 * those dials do (`gaugeColor`).
 */
function CtxDial({ pct }: { pct: number }) {
  const S = 28;
  const W = 2.5;
  const r = S / 2 - W;
  // The 210° arc reaches r above its centre and r·sin 15° below it:
  // centred on that extent, not on the circle it is cut from.
  const below = Math.sin((ARC0 + SPAN) * (Math.PI / 180));
  const cy = S / 2 + (r * (1 - below)) / 2;
  const ink = gaugeColor(pct >= 90 ? "critical" : null);
  const end = ARC0 + (Math.min(100, Math.max(0, pct)) / 100) * SPAN;
  return (
    // Sized to hold three digits at the caption's 11 (W-V13): 100 fits
    // the bowl.
    <span className="relative grid size-(--ctx-dial) place-items-center">
      <svg viewBox={`0 0 ${S} ${S}`} aria-hidden="true" className="absolute inset-0 size-full">
        <path d={arc(S / 2, cy, r, ARC0, ARC0 + SPAN)} fill="none" stroke="currentColor" strokeOpacity={0.2} strokeWidth={W} strokeLinecap="round" />
        {pct > 0 && (
          <path d={arc(S / 2, cy, r, ARC0, end)} fill="none" stroke={ink} strokeWidth={W} strokeLinecap="round" />
        )}
      </svg>
      <span
        className="absolute left-1/2 -translate-x-1/2 -translate-y-1/2 text-caption leading-none font-title tabular-nums"
        // In the arc's bowl: the box's middle, a pixel low, where the
        // open bottom leaves it room.
        style={{ color: ink, top: `${((S / 2 + 1) / S) * 100}%` }}
      >
        {pct}
      </span>
    </span>
  );
}

/** The three facts, as rows of a label and a value; a row whose value
    is unknown is absent. The panel and the tooltip both read these. */
function whoRows(who: Who) {
  const rows: { key: string; label: string; value: ReactNode }[] = [];
  if (who.name)
    rows.push({
      key: "agent",
      label: gui.new_session_agent,
      value: (
        <>
          <who.Mark className="size-(--who-mark) flex-none" />
          <span className="font-title">{who.name}</span>
        </>
      ),
    });
  if (who.model)
    rows.push({ key: "model", label: gui.accounts_models, value: <span className="min-w-0 truncate font-mono text-callout">{who.model}</span> });
  if (who.usage) {
    const pct = Math.round((who.usage.used / who.usage.size) * 100);
    rows.push({
      key: "context",
      label: gui.chat_who_context,
      value: (
        <>
          <span className="tabular-nums">{pct}%</span>
          <span className="text-callout text-muted-foreground tabular-nums">
            {compact(who.usage.used)} / {compact(who.usage.size)}
          </span>
        </>
      ),
    });
  }
  return rows;
}

/**
 * **Who is answering, inside the capsule** (the owner, 2026-10-02: the
 * line above it 「占用了窄屏的空间」 — 「有没有什么办法, 让这些信息显示在
 * 这个框里面? 比如窄屏是一个 i 的 icon, 点击后显示」). One seat between
 * the mode and send: the context dial once usage is known, the agent's
 * mark before. Pressing it opens a small glass panel in place with the
 * three facts — nothing in it is pressable; it closes on an outside
 * press, Escape, or the seat again. Under a mouse the same facts are the
 * seat's tooltip. No cost anywhere in the composer (「右边不写美元」).
 */
export function WhoSeat({ who, tip }: { who: Who; tip: boolean }) {
  const [open, setOpen] = useState(false);
  const pct = who.usage ? Math.round((who.usage.used / who.usage.size) * 100) : null;
  const rows = whoRows(who);
  const seat = (
    <Button
      type="button"
      data-slot="button"
      data-composer-seat
      data-glass-hit
      data-chat-who
      data-chat-usage={who.usage ? "" : undefined}
      data-usage-used={who.usage?.used}
      data-usage-size={who.usage?.size}
      aria-label={pct === null ? gui.chat_who : `${gui.chat_who}: ${gui.chat_context(String(pct))}`}
      size="auto" variant="ghost" data-composer-action
      icon={pct === null ? <who.Mark /> : <CtxDial pct={pct} />}
      className="composer-icon-action flex-none text-muted-foreground"
    />
  );
  return (
    <Popover open={open} onOpenChange={setOpen}>
      {tip && !open && rows.length > 0 ? (
        <Tooltip>
          <TooltipTrigger asChild>
            <PopoverTrigger asChild>{seat}</PopoverTrigger>
          </TooltipTrigger>
          {/* **One line, naming the seat** (W-V7): who · model ·
              context — the panel a press opens says the rest, and a
              tooltip that drew the whole panel showed it twice. */}
          <TooltipContent side="top" data-chat-who-tip>
            {[who.name, who.model, pct === null ? null : gui.chat_context(String(pct))].filter(Boolean).join(" · ")}
          </TooltipContent>
        </Tooltip>
      ) : (
        <PopoverTrigger asChild>{seat}</PopoverTrigger>
      )}
      <PopoverContent
        side="top"
        align="end"
        sideOffset={16}
        alignOffset={-6}
        data-chat-who-panel
        onOpenAutoFocus={(e) => e.preventDefault()}
        onCloseAutoFocus={(e) => e.preventDefault()}
        className={cn(MENU, "flex w-(--who-panel-w) max-w-none flex-col")}
      >
        {rows.map((r, i) => (
          <div key={r.key}>
            {i > 0 && <div className="mx-3 h-px bg-border" />}
            <div data-who-row={r.key} className="flex min-h-10 items-center gap-3 px-3 py-1">
              <span className="w-(--who-label-w) flex-none text-callout text-muted-foreground">{r.label}</span>
              <span className="flex min-w-0 flex-1 items-center gap-1.5 text-body text-foreground">{r.value}</span>
            </div>
          </div>
        ))}
      </PopoverContent>
    </Popover>
  );
}
