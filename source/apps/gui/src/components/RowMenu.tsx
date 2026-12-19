import {cloneElement,isValidElement,useState,type ReactNode} from 'react';
import {AppContextMenu} from '@/components/ui/context-menu';
import type {ActionMenuEntry} from '@/components/ui/action-menu';
import {gui} from '@/gen/catalog';
import { cn } from "@/lib/utils";

/**
 * One thing a row can be told to do.
 *
 * **The words are the caller's, all of them** — the label, the sentence
 * a destructive one has to show first, and whatever a failure left to
 * say. This file holds no vocabulary: the catalog is looked up at the
 * last moment by whoever knows what kind of row this is
 * (docs/UX.md 文案).
 */
export type RowAction = {
  /** Stable name for this action, the anchor verification asserts on —
      never the word, which belongs to the catalog. */
  key: string;
  label: string;
  /** What pressing it costs, in this row's own terms. Present means the
      action takes two presses: the first shows this, the second does
      it. Absent means one press. */
  confirm?: string;
  /** **A 删除**, and what deleting this row does, in one sentence
      (docs/SHELL.md 第四轮 第 3 条). `SideList` turns it into the one
      delete window every sidebar shares — with 不再提醒 — instead of a
      second press on the menu. */
  ask?: string;
  /** The label while that window will follow the press — the catalog's
      ellipsis form (「删除…」, docs/design-system「带省略号表示还会再问
      一次」). `SideList` wears it only while `confirm-delete` is on;
      ticked off, nothing follows and the plain `label` is the truth. */
  askLabel?: string;
  /** **It destroys something**: drawn in `destructive` ink, and put last,
      in a group of its own behind a separator — wherever the caller
      listed it (2026-09-28 audit 第 16 条, Apple HIG). Said by the
      caller rather than guessed from the word, because the word is the
      catalog's and may change. */
  destructive?: boolean;
  /** Something the caller wants said here right now — a refusal that
      came back from the node, in the node's own sentence. It is the
      caller's state, not this menu's: what failed outlives one opening
      of a menu, and the menu is not the thing that knows it. */
  note?: string;
  /** This item's last attempt did not take. It wears the failure colour
      — and the caller has already put the word for *what* failed in
      `label`, because only the caller knows which action was tried. */
  failed?: boolean;
  /** **Rejecting is how an action says it did not happen.** A rejection
      leaves the menu open, so the row's own report — a label that has
      become the failure word, a `note` — is on screen where the press
      was made, rather than behind a menu that closed on a lie
      (docs/UX.md 做了但没变化 / 失败). */
  run: () => Promise<void> | void;
};

/** The caller's order, with the destructive items moved to the end —
    stable within each half, so a column's own sequence survives. */
function ordered(items: RowAction[]): RowAction[] {
  return [...items.filter((a) => !a.destructive), ...items.filter((a) => a.destructive)];
}

/**
 * The row's actions, on right-click and on long-press.
 *
 * **One mechanism for both faces, which is the whole reason this
 * exists.** The controls it replaces appeared on hover, and hover is
 * a thing a phone does not have — a control only a pointer can summon
 * does not exist there. `contextmenu` and a 700ms press are the same
 * gesture on two kinds of screen, and Radix's trigger answers both
 * (and suppresses the touch callout that would otherwise select the
 * row's text on the way).
 *
 * **It renders no element of its own** — `asChild` puts the trigger on
 * whatever the caller hands it, and the virtual anchor Radix positions
 * the menu from is the pointer, not a box. So nothing here changes what
 * the list is made of, which matters more than it sounds: a row's
 * position is measured with `offsetTop` for the FLIP, and a wrapper
 * element would be a new offset parent.
 *
 * **Hand it something that is already a target.** The trigger carries an
 * `onPointerDown` — that is the long press — and a press handler on a
 * bare `<div>` is reachable by pointer alone, which `check-face`'s
 * section 4 asserts against. Given a control, the handler lands on
 * something focus can reach and a keyboard's Menu key can fire
 * `contextmenu` on.
 */
export function RowMenu({items,children}:{items:RowAction[];children:ReactNode}){
  const [armed,setArmed]=useState<string|null>(null);
  const entries=ordered(items).flatMap((action,index,all):ActionMenuEntry[]=>[
    ...(action.destructive&&index>0&&!all[index-1].destructive?['separator' as const]:[]),
    ...(action.confirm&&armed===action.key?[{label:action.confirm,note:true,mark:{'data-menu-confirm':action.key}}]:[]),
    {label:action.label,destructive:action.destructive,keepOpen:true,closeOnResolve:true,
      // The SDK owns destructive presence through the prop above. A custom
      // data-destructive="false" still matches its destructive CSS selector.
      mark:{'data-menu-item':action.key,'data-armed':armed===action.key},
      className:cn('min-h-touch',action.failed&&'text-state-failed'),
      onSelect:()=>{
        if(action.confirm&&armed!==action.key){setArmed(action.key);return;}
        return Promise.resolve().then(action.run).catch(error=>{setArmed(null);throw error;});
      }},
    ...(action.note?[{label:action.note,note:true,className:'text-destructive',mark:{'data-menu-note':action.key}}]:[]),
  ]);
  return <AppContextMenu aria-label={gui.rail_more} className="contents" disabled={!items.length} items={entries}
    contentProps={{'data-row-menu':true}} onOpenChange={()=>setArmed(null)}>
    {isValidElement(children)?cloneElement(children as React.ReactElement<Record<string,unknown>>,{'data-row-menu-trigger':''}):children}
  </AppContextMenu>;
}
