// The compatibility API carries business state; Glisse owns the native top
// layer, responsive panel, scroll region, spring and sheet gestures.
import * as React from "react";
import * as DialogPrimitive from "@radix-ui/react-dialog";
import { Slot } from "@radix-ui/react-slot";
import { Dialog as GlassDialog, Glass, Modal, Sheet, type SheetSnapPoint } from "glisse";
import { overlayPolicy, type OverlayOptions, type TaskPurpose } from "@/lib/overlay-policy";
import { useWindowNarrow } from "@/hooks/use-narrow";
import { gui } from "@/gen/catalog";
import { Fault } from "@/components/Fault";
import { Button } from "@/components/ui/button";
import { IconBack, IconClose } from "@/components/icons";
import { cn } from "@/lib/utils";
import { OverlayPortalContext } from "./overlay-portal";

type DialogState = {
  open: boolean;
  change: (open: boolean) => void;
  titleId: string;
  opener: React.RefObject<HTMLElement | null>;
  trigger: React.RefObject<HTMLElement | null>;
};
const DialogContext = React.createContext<DialogState | null>(null);
function useDialog() {
  const state = React.useContext(DialogContext);
  if (!state) throw new Error("Dialog parts require Dialog");
  return state;
}
function Dialog({open: controlled, defaultOpen = false, onOpenChange, children}: React.ComponentProps<typeof DialogPrimitive.Root>) {
  const [own, setOwn] = React.useState(defaultOpen);
  const open = controlled ?? own;
  const opener = React.useRef<HTMLElement | null>(null);
  const pressedTrigger = React.useRef<HTMLElement | null>(null);
  const titleId = React.useId();
  const change = React.useCallback((next: boolean) => {
    if (controlled === undefined) setOwn(next);
    onOpenChange?.(next);
  }, [controlled, onOpenChange]);
  React.useLayoutEffect(() => {
    if (!open) return;
    const at = document.activeElement;
    const menu = at instanceof HTMLElement ? at.closest<HTMLElement>('[role="menu"]') : null;
    const trigger = menu?.id ? document.querySelector<HTMLElement>(`[aria-controls="${CSS.escape(menu.id)}"]`) : null;
    opener.current = pressedTrigger.current ?? trigger ?? (at instanceof HTMLElement && at !== document.body ? at : null);
    pressedTrigger.current = null;
  }, [open]);
  const value = React.useMemo(() => ({open, change, titleId, opener, trigger:pressedTrigger}), [open, change, titleId]);
  return <DialogContext.Provider value={value}>{children}</DialogContext.Provider>;
}
function DialogTrigger({asChild, onClick, ...props}: React.ComponentProps<typeof DialogPrimitive.Trigger>) {
  const dialog = useDialog();
  const Component = asChild ? Slot : "button";
  return <Component type="button" data-slot="dialog-trigger" aria-haspopup="dialog" aria-expanded={dialog.open} {...props} onClick={event => {
    onClick?.(event);
    if (!event.defaultPrevented) {dialog.trigger.current = event.currentTarget;dialog.change(true);}
  }}/>;
}
function DialogClose({asChild, onClick, ...props}: React.ComponentProps<typeof DialogPrimitive.Close>) {
  const dialog = useDialog();
  const Component = asChild ? Slot : "button";
  return <Component type="button" data-slot="dialog-close" {...props} onClick={event => {
    onClick?.(event);
    if (!event.defaultPrevented) dialog.change(false);
  }}/>;
}

// The persistent content deck's native pageSheet pan/lifecycle has no SDK
// Sheet input API. Its Radix focus owner keeps this scrim; SDK Glass supplies
// the panel material. Ordinary task sheets use the real SDK Sheet below.
function DialogOverlay({className, ...props}: React.ComponentProps<typeof DialogPrimitive.Overlay>) {
  return <DialogPrimitive.Overlay data-slot="dialog-overlay" data-scrim onClick={() => {}}
    className={cn("fixed inset-0 z-50 bg-(--sheet-scrim)", className)} {...props}/>;
}

type TaskChrome = {title: React.ReactNode; action: React.ReactNode; footer?: React.ReactNode};
type ContentProps = React.ComponentProps<typeof DialogPrimitive.Content> & Omit<OverlayOptions,"purpose"> & {
  purpose?: OverlayOptions["purpose"];
  scrollable?: boolean;
  onRequestDismiss?: (close: () => void) => void;
  /** Internal task composition: Glisse draws the header, body and footer. */
  taskChrome?: TaskChrome;
};
function DialogContent({
  className, children, purpose = "confirmation", presentation, initialHeight, maxHeight,
  expandOnInput, dismiss: dismissMode, scrollable = false, onRequestDismiss,
  taskChrome, onOpenAutoFocus, onCloseAutoFocus, onInteractOutside,
  onEscapeKeyDown, onPointerDownOutside, onFocusOutside: _onFocusOutside,
  forceMount: _forceMount, asChild: _asChild, ref, style,
  ...props
}: ContentProps) {
  const dialog = useDialog();
  const narrow = useWindowNarrow();
  const policy = overlayPolicy({purpose, presentation, initialHeight, maxHeight, dismiss:dismissMode, expandOnInput}, narrow);
  const [root, setRoot] = React.useState<HTMLDialogElement | null>(null);
  const [content, setContent] = React.useState<HTMLDivElement | null>(null);
  const contentRef = React.useCallback((node: HTMLDivElement | null) => {
    if (node) node.setAttribute("autofocus", "");
    setContent(node);
    if (typeof ref === "function") ref(node);
    else if (ref) ref.current = node;
  }, [ref]);
  const pointerStartedHere = React.useRef(false);
  const pickerEscape = React.useRef(false);
  const source = React.useRef<"escape" | "outside" | "gesture">("gesture");
  React.useLayoutEffect(() => {
    if (dialog.open) {pointerStartedHere.current = false;source.current = "gesture";}
  }, [dialog.open]);
  // A file picker also emits a bubbling native `cancel`. Let its target
  // finish handling that event without letting the SDK dismiss this task.
  React.useEffect(() => {
    if(!content)return;
    const cancel=(event:Event)=>{if(event.target instanceof HTMLInputElement&&event.target.type==='file')event.stopPropagation();};
    content.addEventListener('cancel',cancel);
    return()=>content.removeEventListener('cancel',cancel);
  },[content]);
  const [activeSnap, setActiveSnap] = React.useState<SheetSnapPoint | null>(null);
  const measuredRest=(style as React.CSSProperties&{'--task-sheet-medium-height'?:string}|undefined)?.['--task-sheet-medium-height'];
  const points = React.useMemo<SheetSnapPoint[] | undefined>(() => {
    // Content-sized tasks use Sheet's intrinsic sizing. Numbered stops
    // belong only to tasks that asked for a viewport-height presentation.
    if (!policy.resizable || policy.initial === "fit") return undefined;
    // SDK snap lengths exclude the panel's bottom inset; a retained task
    // height measures the whole visible paper instead.
    const panel=root?.querySelector<HTMLElement>('.lg-sheet-panel');
    const inset=panel?Number.parseFloat(getComputedStyle(panel).bottom)||0:0;
    const rest=measuredRest&&Number.parseFloat(measuredRest)>0?`${Math.max(1,Number.parseFloat(measuredRest)-inset)}px`:.5;
    return policy.maximum === "medium" ? [rest] : [rest, .94];
  }, [policy.resizable, policy.initial, policy.maximum, measuredRest, root]);
  React.useEffect(() => {
    if (dialog.open) setActiveSnap((policy.initial === "large" ? points?.at(-1) : points?.[0]) ?? null);
  }, [dialog.open, points, policy.initial]);
  React.useLayoutEffect(() => {
    if (!root || (!taskChrome?.footer&&!content?.matches('[data-join-sheet]')) || policy.presentation !== 'sheet') return;
    const panel=content?.closest<HTMLElement>('.lg-sheet-panel')??root.querySelector<HTMLElement>('.lg-sheet-panel');
    const reading=panel?.querySelector<HTMLElement>('.lg-sheet-body');
    if(!panel||!reading)return;
    let frame=0;
    const measure=()=>{frame=0;const box=panel.getBoundingClientRect();const visible=Math.max(0,Math.min(box.bottom,root.getBoundingClientRect().bottom)-reading.getBoundingClientRect().top);const value=`${visible}px`;if(reading.style.getPropertyValue('--task-sheet-visible-body')!==value)reading.style.setProperty('--task-sheet-visible-body',value);};
    const schedule=()=>{if(!frame)frame=requestAnimationFrame(measure);};
    const resize=new ResizeObserver(schedule);resize.observe(root);resize.observe(panel);resize.observe(reading);
    const motion=new MutationObserver(schedule);motion.observe(panel,{attributes:true,attributeFilter:['style']});
    measure();return()=>{cancelAnimationFrame(frame);resize.disconnect();motion.disconnect();reading.style.removeProperty('--task-sheet-visible-body');};
  },[root,content,!!taskChrome?.footer,policy.presentation,policy.resizable]);
  const latest = React.useRef({onOpenAutoFocus, onCloseAutoFocus});
  latest.current = {onOpenAutoFocus, onCloseAutoFocus};
  const focusEvent = React.useCallback((name: string) => {
    const event = new Event(name, {cancelable:true});
    content?.dispatchEvent(event);
    return event;
  }, [content]);
  React.useEffect(() => {
    if (!content || !dialog.open) return;
    // Native showModal first focuses this inert heading/body, preventing an
    // unwanted keyboard on selection sheets. Business autofocus then runs.
    const frame = requestAnimationFrame(() => {
      const event = focusEvent("dialog-open-auto-focus");
      latest.current.onOpenAutoFocus?.(event);
      if (event.defaultPrevented) return;
      // Opening is deferred one frame. Preserve a field or control the user
      // has already focused, including its text selection, during that frame.
      if (document.activeElement !== content && content.contains(document.activeElement)) return;
      const field = policy.task && policy.focus ? [...content.querySelectorAll<HTMLElement>('input,textarea,[contenteditable="true"]')].find(el =>
        el.getClientRects().length > 0 && !el.matches(':disabled,[type="hidden"]') && !el.closest('[aria-hidden="true"]')) : null;
      (field ?? content).focus({preventScroll:true});
    });
    return () => cancelAnimationFrame(frame);
  }, [content, dialog.open, focusEvent, policy.task, policy.focus]);
  const requestClose = (next: boolean) => {
    if (next) return dialog.change(true);
    if (pickerEscape.current) {pickerEscape.current = false;return;}
    if (source.current === "outside") {
      // Opening from a touch menu happens on pointerup. The click that
      // follows belongs to that menu, not the new sheet's scrim. Only a
      // press that started in this top layer can dismiss it outside.
      if (!pointerStartedHere.current) return;
      pointerStartedHere.current = false;
      const event = new CustomEvent("dialog-interact-outside", {cancelable:true, detail:{originalEvent:outsideEvent.current}});
      content?.dispatchEvent(event);
      if (!policy.outside) event.preventDefault();
      onPointerDownOutside?.(event as Parameters<NonNullable<typeof onPointerDownOutside>>[0]);
      onInteractOutside?.(event as Parameters<NonNullable<typeof onInteractOutside>>[0]);
      if (event.defaultPrevented) return;
    }
    source.current = "gesture";
    if (onRequestDismiss) onRequestDismiss(() => dialog.change(false));
    else dialog.change(false);
  };
  const outsideEvent = React.useRef<Event | null>(null);
  const common = {
    ref:setRoot,
    open:dialog.open,
    onOpenChange:requestClose,
    dismissible:policy.dismissible,
    "data-khor-glisse":"",
    "data-state":dialog.open ? "open" : "closed",
    "data-glisse-component":(policy.presentation === "sheet" || policy.presentation === "actions") ? "sheet" : policy.task ? "modal" : "dialog",
    "aria-labelledby":props["aria-labelledby"] ?? dialog.titleId,
    "aria-describedby":props["aria-describedby"],
    role:policy.task ? "dialog" as const : undefined,
    onPointerDownCapture:() => { pointerStartedHere.current = true;source.current = "gesture"; },
    onClickCapture:(event: React.MouseEvent<HTMLDialogElement>) => {
      if (content && !content.contains(event.target as Node) && !(event.target as Element).closest('[role="menu"],[role="listbox"]')) {
        source.current = "outside";
        outsideEvent.current = event.nativeEvent;
      }
    },
    onKeyDownCapture:(event: React.KeyboardEvent<HTMLDialogElement>) => {
      if (event.key !== "Escape") return;
      // A retained rich picker owns the first Escape; its Radix controller
      // receives the event and closes without the native dialog cancelling.
      const target = event.target instanceof Element ? event.target : null;
      if (target?.closest('[role="combobox"][aria-expanded="true"],[role="menu"],[role="listbox"]')) {
        pickerEscape.current = true;
        window.setTimeout(() => {pickerEscape.current = false;}, 0);
        return;
      }
      source.current = "escape";
      onEscapeKeyDown?.(event.nativeEvent);
      if (!policy.dismissible || event.nativeEvent.defaultPrevented) event.preventDefault();
    },
    onClose:() => {
      const event = focusEvent("dialog-close-auto-focus");
      latest.current.onCloseAutoFocus?.(event);
      if (event.defaultPrevented || document.querySelector('dialog[open]')) return;
      const active = document.activeElement;
      // A newer nonmodal owner (for example shell search) may already have
      // focused its input after native close but before the queued close
      // event. Returning to this older opener must not steal that focus.
      if (active instanceof HTMLElement && active !== document.body && active !== root && active !== dialog.opener.current && !root?.contains(active) && active.isConnected) return;
      if (dialog.opener.current?.isConnected) dialog.opener.current.focus({preventScroll:true});
    },
    // The host already tracks the keyboard's visible viewport. The native
    // fullscreen top-layer root follows that host; SDK panel geometry and
    // its drag/spring stay untouched.
    style:{height:"var(--app-h, 100%)"} as React.CSSProperties,
  };
  const body = <div {...props} ref={contentRef} tabIndex={props.tabIndex ?? -1} data-slot="dialog-content" data-state={dialog.open ? "open" : "closed"}
      data-khor-glisse data-glisse-component={common["data-glisse-component"]}
      data-overlay-purpose={purpose} data-overlay-task={policy.task ? "" : undefined}
      data-overlay-presentation={policy.presentation} data-overlay-initial={policy.initial}
      data-overlay-max={policy.maximum} data-detent={policy.presentation === "sheet" && points ? activeSnap === points.at(-1) ? "full" : "half" : undefined}
      data-scrollable={scrollable ? "" : undefined}
      className={cn("flex min-h-0 min-w-0 flex-col gap-row outline-none", className)} style={style}
      onFocusCapture={event => {
        props.onFocusCapture?.(event);
        if (policy.expandOnInput && (event.target as Element).matches('input,textarea,[contenteditable="true"]')) setActiveSnap(points?.at(-1) ?? null);
      }}><Fault name="dialog">{children}</Fault></div>
;
  const view = (policy.presentation === "sheet" || policy.presentation === "actions") ? <Sheet {...common} snapPoints={points} activeSnapPoint={activeSnap} setActiveSnapPoint={setActiveSnap} title={taskChrome?.title} action={taskChrome?.action} closeButton={false} handle={policy.resizable || policy.dismissible}>{body}{taskChrome?.footer&&<div data-khor-task-sheet-footer>{taskChrome.footer}</div>}</Sheet> : policy.task ? <Modal {...common} title={taskChrome?.title} action={taskChrome?.action} footer={taskChrome?.footer} closeButton={false} size={narrow ? "lg" : "sm"}>{body}</Modal> : <GlassDialog {...common}>{body}</GlassDialog>;
  return <OverlayPortalContext.Provider value={root}>{view}</OverlayPortalContext.Provider>;
}

type TaskButton = React.ReactElement<React.ComponentProps<typeof Button>>;
type TaskActionSlots = {
  cancel?: TaskButton;
  back?: TaskButton;
  close?: TaskButton;
  primary?: TaskButton | false | null;
  /** Quiet document actions beside the title, before the task's close action. */
  headerTools?: React.ReactNode;
  /** The task draws its own controls, retaining common dismissal/busy routing. */
  customChrome?: boolean;
  tools?: React.ReactNode;
  /** Implicit dismissal leaves the task even when Back is a separate step. */
  dismissClosesTask?: boolean;
  /** Only uncommitted edits; never mark persisted management changes dirty. */
  dirty?: boolean;
  /** Non-cancellable write in progress. Authentication can supply a Close that aborts. */
  busy?: boolean;
};
type TaskSlots = {
  title: (title: React.ReactNode) => void;
  actions: (actions: TaskActionSlots | null) => void;
};
const TaskContext = React.createContext<TaskSlots | null>(null);

/** Semantic actions may be declared beside their state, even in a child form.
 * Only the common frame chooses where they are drawn. No label inspection. */
function TaskActions(props: TaskActionSlots) {
  const slots = React.useContext(TaskContext);
  const {cancel, back, close, primary, headerTools, customChrome, tools, dismissClosesTask, dirty, busy} = props;
  React.useLayoutEffect(() => {
    slots?.actions({cancel, back, close, primary, headerTools, customChrome, tools, dismissClosesTask, dirty, busy});
  }, [slots, cancel, back, close, primary, headerTools, customChrome, tools, dismissClosesTask, dirty, busy]);
  React.useLayoutEffect(() => () => slots?.actions(null), [slots]);
  return null;
}

/** Reuse form-owned TaskActions in an ordinary pane. The containing pane
 * owns scrolling and the header; no dialog or second task surface is mounted. */
function InlineTask({children,header,className,...props}:React.ComponentProps<'div'>&{header?:(state:{busy:boolean})=>React.ReactNode}){
 const [actions,setActions]=React.useState<TaskActionSlots|null>(null);
 const slots=React.useMemo<TaskSlots>(()=>({title:()=>{},actions:setActions}),[]);
 return <TaskContext.Provider value={slots}><div {...props} className={cn('flex min-w-0 flex-col gap-group',className)}>
  {header?.({busy:actions?.busy===true})}{children}
  {actions&&(actions.tools||actions.primary||!header&&(actions.back??actions.cancel??actions.close))&&<div data-inline-task-actions className="flex min-w-0 flex-wrap items-center justify-end gap-in">
   {actions.tools}{!header&&(actions.back??actions.cancel??actions.close)}{actions.primary}
  </div>}
 </div></TaskContext.Provider>;
}

/** Persistent decks opt out explicitly; all tasks share semantic chrome. */
function TaskOverlay({layout = "task", ...props}: Omit<React.ComponentProps<typeof DialogContent>, "purpose"> & {purpose: TaskPurpose; layout?: "task" | "content"}) {
  return layout === "content" ? <TaskContext.Provider value={null}><DialogContent {...props}/></TaskContext.Provider> : <TaskFrame {...props}/>;
}
function TaskFrame({children, ...props}: Omit<React.ComponentProps<typeof DialogContent>, "purpose"> & {purpose: TaskPurpose}) {
  const [title, setTitle] = React.useState<React.ReactNode>(null);
  const [actions, setActions] = React.useState<TaskActionSlots | null>(null);
  const [discarding, setDiscarding] = React.useState(false);
  const [body, setBody] = React.useState<HTMLDivElement | null>(null);
  const nativeClose = React.useRef<() => void>(() => {});
  const slots = React.useMemo<TaskSlots>(() => ({title:setTitle, actions:setActions}), []);
  const role = actions?.back ? "back" : actions?.cancel ? "cancel" : "close";
  const source = actions?.back ?? actions?.cancel ?? actions?.close;
  const leave = () => {
    if (actions?.dismissClosesTask) {
      nativeClose.current();
      return;
    }
    const button = body?.closest("dialog")?.querySelector<HTMLButtonElement>('[data-task-action="leading"] button');
    if (button) {
      // Sheet suppresses the click following a drag until this event turn
      // ends. Run the real business button after that guard is released;
      // otherwise its cancellation/back callback is swallowed as a drag click.
      const fallback = nativeClose.current;
      window.setTimeout(() => {if (button.isConnected) button.click();else fallback();}, 0);
    } else nativeClose.current();
  };
  const requestDismiss = (fallback: () => void) => {
    nativeClose.current = fallback;
    if (!body) { fallback(); return; }
    if (actions?.busy) return;
    if (actions?.dirty) setDiscarding(true);
    else leave();
  };
  const dialog = useDialog();
  const leading = source ?? <Button onClick={() => dialog.change(false)}>{gui.close}</Button>;
  const ActionGroup=props.presentation === 'fullscreen' ? Glass : 'div';
  const action = actions?.customChrome?<div style={{display:'none'}} data-task-action="leading">{leading}</div>:<ActionGroup {...(props.presentation === 'fullscreen' ? {'data-image-lightbox-actions':'','data-image-floating-controls':'','data-khor-glisse':'control-group'} : {})} className={cn("flex items-center gap-in",props.presentation === 'fullscreen' && 'h-glass-btn rounded-full px-glass-pad')}>
    {actions?.headerTools && <div data-task-action="tools" className="flex items-center">{actions.headerTools}</div>}
    <div data-task-action="leading" data-task-role={role}>
      {React.cloneElement(leading, {
        type:"button", disabled:actions?.busy || leading.props.disabled,
        variant:role === "close" ? "ghost" : "default",
        className:cn(leading.props.className,props.presentation === 'fullscreen' && 'khor-glass-item'),
        "aria-label":role === "close" ? gui.close : leading.props["aria-label"],
        children:role === "close" ? <IconClose className="size-icon-mark"/> : role === "back" ? <><IconBack className="size-icon-mark"/>{leading.props.children}</> : leading.props.children,
      })}
    </div>
    {actions?.primary && <div data-task-action="primary">{React.cloneElement(actions.primary, {variant:"primary", compactTouch:true, disabled:actions.busy || actions.primary.props.disabled, "aria-busy":actions.busy || actions.primary.props["aria-busy"]})}</div>}
  </ActionGroup>;
  return <>
    <DialogContent {...props} scrollable data-task-frame data-task-leading-role={role} data-task-footer={actions?.tools ? "" : undefined} onRequestDismiss={requestDismiss}
      taskChrome={{title, action, footer:actions?.tools && <div data-task-tools className="flex min-w-0 flex-wrap gap-in">{actions.tools}</div>}}>
      <div ref={setBody} data-slot="dialog-body" inert={actions?.busy || undefined} aria-busy={actions?.busy || undefined} className="flex min-h-0 min-w-0 flex-col gap-row">
        <Fault name="task"><TaskContext.Provider value={slots}>{children}</TaskContext.Provider></Fault>
      </div>
    </DialogContent>
    <Dialog open={discarding} onOpenChange={setDiscarding}>
      <DialogContent data-task-discard>
        <DialogTitle>{gui.watch_unsaved}</DialogTitle>
        <DialogFooter>
          <Button onClick={() => setDiscarding(false)}>{gui.tab_close_keep}</Button>
          <Button variant="destructive" onClick={() => {setDiscarding(false); leave();}}>{gui.tab_close_drop}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </>;
}

/** One scrolling content region in a long dialog, between its fixed title
 * and actions. min-height:0 lets it yield to the keyboard and short windows. */
function DialogBody({ className, ...props }: React.ComponentProps<"div">) {
  const task = React.useContext(TaskContext);
  if (task) return <div data-task-content className={cn("flex min-w-0 flex-col gap-row", className)} {...props}/>;
  return <div data-slot="dialog-body" className={cn("flex min-h-0 min-w-0 flex-1 flex-col gap-row overflow-x-hidden overflow-y-auto overscroll-contain", className)} {...props} />;
}

function DialogHeader({ className, ...props }: React.ComponentProps<"div">) {
  const task = React.useContext(TaskContext);
  if (task) return <>{props.children}</>;
  return (
    <div
      data-slot="dialog-header"
      className={cn("flex flex-col gap-row text-left", className)}
      {...props}
    />
  );
}

function DialogFooter({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="dialog-footer"
      // The in-content control height, as the fields beside them (W-V17):
      // 28 under a mouse, 44 under a finger (`app.css`).
      className={cn("mt-xxs flex flex-row flex-wrap justify-end gap-in", className)}
      {...props}
    />
  );
}

function DialogTitle({className, children, ref, tabIndex, id, ...props}: React.ComponentProps<typeof DialogPrimitive.Title>) {
  const task = React.useContext(TaskContext);
  const dialog = useDialog();
  React.useLayoutEffect(() => {
    if (!task) return;
    // The SDK supplies the h2 in its own header. This focusable span is the
    // title's compatibility ref, without putting one heading in another.
    task.title(<span data-slot="dialog-title" id={id ?? dialog.titleId} className={cn("text-title-md font-title", className)} ref={ref as React.Ref<HTMLSpanElement>} tabIndex={tabIndex}>{children}</span>);
  }, [task, children, className, ref, tabIndex, id, dialog.titleId]);
  if (task) return null;
  return <h2 data-slot="dialog-title" id={id ?? dialog.titleId} className={cn("text-title-md font-title", className)} ref={ref} tabIndex={tabIndex} {...props}>{children}</h2>;
}
function DialogDescription({className, ...props}: React.ComponentProps<typeof DialogPrimitive.Description>) {
  return <p data-slot="dialog-description" className={cn("text-body text-muted-foreground", className)} {...props}/>;
}

export {
  Dialog,
  DialogClose,
  DialogContent,
  TaskOverlay,
  TaskActions,
  InlineTask,
  DialogBody,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogOverlay,
  DialogTitle,
  DialogTrigger,
};
