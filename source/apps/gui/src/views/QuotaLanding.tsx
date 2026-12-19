import {useFocusedPage} from "@/lib/focused-page";
import {ScrollArea} from '@/components/ScrollArea';
import type { KhorAgentAccount } from "@/gen/bindings/KhorAgentAccount";
import { PiAccountForm } from "@/views/PiAccount";
import {SubscriptionDiscovery} from "@/views/SubscriptionDiscovery";
import type {AccountPreview} from '@/lib/account-draft';
// 额度: the API accounts a person registered, each as a dial.
//
// **One dial is one account, and the account is on one machine.** The
// key never leaves the machine it was registered on; that machine reads
// the provider and every other machine shows what it last read, with
// how long ago (`khor_node::accounts`). So a reading here is never "this
// screen asked the provider" — it is "the home machine last read this",
// and the age beside it is part of the reading, not decoration.
//
// **The drawing is the machine card's** (2026-09-07:「环全部和机器卡对
// 齐」): the same 210° `Face`, one size down in a row. A subscription's
// arc is **the window that speaks for the whole plan** (the node's
// `whole_plan_fill`) and
// every window is a pip on the rim, one for one with the lines listed
// beside it; an account has one reading and no parts, so it has no
// pips.
//
// **The fraction and the ink are the node's.** `fill` and `strain`
// arrive decided (a new-api token fills against its own quota, the two
// vendors against the registered budget, no budget is no fraction);
// this page turns「no fraction」into a full arc or bare track by the
// rule in `arcOf`, and paints in the strain ink the disks wear, never a
// ramp of its own.
//
// Registration happens here too, and the form says the two things a
// person cannot guess: the key stays on this machine, and the two
// vendors' usage is an **admin** key's to read.
import { useCallback, useContext, useEffect, useRef, useMemo, useState, type ReactNode } from "react";

import {
  fetchQuotaBoard,
  khorAgent,
  pinAccount,
  removeAccount,
  type AccountRing,
  type DeviceRow,
  type QuotaCredits,
  type QuotaWindow,
  type Strain,
} from "@/api";
import { EmptyState, RegionState } from "@/components/RegionState";
import { DetailFrame } from "@/components/DetailFrame";
import { Bar } from "@/components/Bar";
import { IconBack, IconReload } from "@/components/icons";
import { GlassCircle } from "@/components/Glass";
import { ListPane } from "@/components/ListPane";
import { type OmniAxis } from "@/components/Omnibox";
import { PaneBar, type FilterOption } from "@/components/PaneBar";
import { PageAvatar, PageSubtitle, Region } from "@/components/Region";
import { FlushInk } from "@/hooks/use-flush-ink";
import { NarrowHead, SideSeat, HEAD_IN_ROW } from "@/components/SideHead";
import {HeaderTitle} from '@/components/HeaderIdentity';
import {FaceMark} from '@/components/FaceMark';
import { SeatPick } from "@/components/SeatTitle";
import { useKept } from "@/lib/kept";
import { type ListAxis, listAxes, listOptions, sieve } from "@/lib/list-filter";
import { type RowAction } from "@/components/RowMenu";
import { sessionMark } from "@/components/BrandIcons";
import { MachineFace,providerKind } from "@/components/SessionFace";
import { EditableName } from "@/components/EditableName";
import { SideList, type SideRow } from "@/components/SideList";
import { rowWindow } from "@/lib/row-facts";
import { DIAL_CARD_RATIO, DIAL_CARD_SIZE, DIAL_CARD_STROKE, Face, type Pip } from "@/components/Face";
import { Dialog, TaskOverlay, InlineTask, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { PopupButton } from "@/components/ui/popup-button";
import { gui, state } from "@/gen/catalog";
import { HIDDEN_MS, useHidden } from "@/hooks/use-hidden";
import type { PaneWidth } from "@/hooks/use-list-width";
import { cn } from "@/lib/utils";
import { SubscriptionUsage } from "@/views/SubscriptionUsage";
import { UsageHalf, fromReading } from "@/views/UsageHalf";

import { QUOTA_AXES, agoOf, groupLabel, markOfCode, money, moneyIn, until, untilBare } from "@/words";

/** How often the board is asked for. The node caches every reading for
    five minutes and cools a failed account for ten (`accounts` module
    head), so this beat costs the providers nothing — it is the beat at
    which a fresh reading from another machine reaches this screen. */
const POLL_MS = 10_000;

/** Which providers a registered budget means anything for: those that
    report a spend (the vendors' cost reports, OpenRouter's monthly
    usage). A prepaid wallet reports what is left, and a budget over a
    balance would be a fraction of two different things. */
const BUDGETED: readonly string[] = ["claude", "openai", "openrouter"];

/** The tool whose login a subscription reads, by provider word, and the
    command that logs it in again — the two blanks in the sentences that
    send a person to fix a login (khor never renews one). */
function vendorOf(p: string): { name: string; command: string } {
  switch (p) {
    case "codex":
      return { name: gui.accounts_provider_codex, command: "codex" };
    default:
      return { name: gui.vendor_claude, command: "claude" };
  }
}

function providerWord(p: string): string {
  switch (p) {
    case "newapi":
      return gui.accounts_provider_newapi;
    case "claude":
      return gui.accounts_provider_claude;
    case "openai":
      return gui.accounts_provider_openai;
    case "deepseek":
      return gui.accounts_provider_deepseek;
    case "moonshot":
      return gui.accounts_provider_moonshot;
    case "moonshot-cn":
      return gui.accounts_provider_moonshot_cn;
    case "openrouter":
      return gui.accounts_provider_openrouter;
    case "codex":
      return gui.accounts_provider_codex;
    default:
      return p;
  }
}

/** The trouble key's sentence (`khor_node::accounts::trouble`). A key
    this face has never heard of is shown as itself — a reason is still
    a reason, and hiding it would paint 问不出来 with no why. */
function troubleWord(key: string, provider: string): string {
  switch (key) {
    case "query-failed":
      return state.failed;
    case "key-refused":
      return gui.accounts_trouble_key_refused;
    case "unreachable":
      return gui.accounts_trouble_unreachable;
    case "unreadable":
      return gui.accounts_trouble_unreadable;
    case "cooling":
      return gui.accounts_trouble_cooling;
    case "usage-not-configured":
      return gui.agent_usage_not_configured;
    case "no-key":
      return gui.accounts_trouble_no_key;
    case "no-reading":
      return gui.accounts_trouble_no_reading;
    case "gateway-too-old":
      return gui.accounts_trouble_gateway_too_old;
    case "unknown-provider":
      return gui.accounts_trouble_unknown_provider;
    // A subscription's two, and they are two because the remedies are:
    // log in over there, or run the vendor's command once over there.
    case "no-login":
      return gui.accounts_trouble_no_login(vendorOf(provider).name);
    case "login-stale":
      return gui.accounts_trouble_login_stale(vendorOf(provider).name, vendorOf(provider).command);
    default:
      return key;
  }
}

/**
 * How many characters the middle of a ring may hold.
 *
 * 2026-09-07:「保持在 4 位字符以内吧。比如,百分比最长是 `100%`。」
 *
 * **A count, not a width, and that is what makes it a rule.** The gate
 * that came before this measured the string against the ring's inner
 * diameter — true, but it drifts: change the face, the size or the
 * stroke and yesterday's safe string overflows with nothing to say so.
 * **A character count does not drift.** The width check stays as well,
 * because four *wide* characters can still overflow — the count is the
 * rule and the width is the outcome.
 */
const RING_CHARS = 4;

/* ⚠️ **Tombstone: `sign()` is gone, 2026-09-07 — a table from currency
   codes to marks (`USD→$`, `CNY|RMB→¥`), one day old when it was
   pulled.**

   **It is not that the table was incomplete. It is that no table can be
   complete, and that its input was never trustworthy.** The user's
   words on both halves:「不要去识别,不然各种货币符号我们识别不完,
   用户也可能说的不对」——

   - **there is no closed set to recognise.** Every entry khor adds is
     a promise about a world that keeps adding currencies, and the
     branch that catches the rest cannot say anything true. Yesterday's
     shape answered an unknown code with no mark at all, which is
     honest and also useless to the person reading it;
   - **and the code being translated is itself a guess.** The gateways
     report a code the account may not be billed in — that is why
     [`AccountRing.unit`] exists at all. A perfect table over a wrong
     input produces a confident wrong mark.

   So khor stopped reading codes. **The mark is the characters the
   person typed**, carried to the screen untranslated, and where they
   have typed nothing it is [`DEFAULT_MARK`]. Nothing in this file maps
   one string to another one, and nothing should be added that does. */

/**
 * What a figure wears when nobody has said otherwise.
 *
 * 2026-09-07:「默认是 $」.
 *
 * ⚠️ **It has a cost, and the cost was accepted knowingly**: an account
 * really billed in renminbi — Moonshot's China site is the one khor
 * has met — reads `$` until somebody opens 编辑 and types `¥`. That is
 * a change of judge, not an oversight. Yesterday khor decided from the
 * endpoint's code and drew nothing when it could not tell; today the
 * person decides, and **a default they can see and change is worth
 * more than a guess khor makes on their behalf** — the guess is the
 * thing they cannot argue with.
 *
 * ⚠️ **Applied when drawing, never when storing.** An account with no
 * override stores `null`, not `"$"`. Writing it down would turn a
 * default into a decision nobody made — the same reason the edit box
 * shows this as a placeholder rather than a value, and the same reason
 * the node still carries the endpoint's own answer untouched
 * (`AccountReading::currency`).
 */
const DEFAULT_MARK = "$";


/** The mark an account's figures wear: what its owner typed, else
    [`DEFAULT_MARK`]. **One source for the ring and the column** — they
    used to reach for `sign(currency)` and `currency`, which is how one
    of them could say `124$` while the other said `124 USDT`. */
function markOf(unit: string | null): string {
  // `??` alone would let an empty string through as「no mark at all」.
  // The node already stores blank as absent, so this only ever fires on
  // a wire that broke that promise — and the one thing the default
  // exists to prevent is a figure standing there with no unit.
  return unit === null || unit.trim() === "" ? DEFAULT_MARK : unit;
}

/**
 * A reading as it goes **inside a ring**: at most [`RING_CHARS`].
 *
 * - a share is already short — `100%` is the longest one there is;
 * - money is rounded to whole units and wears its sign: `124$`;
 * - and past what fits, `1.2k` / `1.2m`.
 *
 * ⚠️ **The rounding is not new here.** `money` has always dropped the
 * decimals above 100 (`123.75` has been drawing as `124` since before
 * this rule), so what this adds is the sign and the k/m step — and the
 * only band it changes is 10–99.99, which used to draw `12.34` and now
 * draws `12$`.
 */
/* ⚠️ 墓碑 (WORDS-1008 → UX-53): `ringWord`, this page's own short money
   for the dial's middle. It is `words.ts` `moneyIn` now. */

/**
 * The figure a column shows, with its unit spelled out in full.
 *
 * **`unit` is whatever string its caller holds, and this function does
 * not interpret it**: for an account that is the mark its owner typed
 * (or [`DEFAULT_MARK`]); for the subscription's credits it is the code
 * the endpoint reported. Nothing here maps one to the other — see the
 * tombstone above `DEFAULT_MARK` for why khor stopped doing that.
 *
 * ⚠️ **Why credits are not defaulted to `$` like an account is.** The
 * default exists because a person can open 编辑 and correct it. The
 * subscription has no such box, so a `$` there would be a mark nobody
 * could argue with — the exact thing the default was chosen over. Its
 * figures wear the endpoint's own code, or nothing.
 *
 * # The space, and why it is conditional
 *
 * 2026-09-07:「右栏要读起来像钱」. A mark that is a **symbol** sits
 * against its figure (`124$`, `1235¥`); one that starts with a
 * **letter** is a word and takes a word gap (`124 USDT`). Measured on
 * the page before choosing: `124 $` reads as a typo and `124USDT` as
 * one token.
 *
 * **This is typography, not recognition.** It does not decide *what*
 * the unit is — that is the thing khor stopped doing — only whether
 * the two things beside each other need air between them. A person who
 * types `£` and a person who types `GBP` both get their own string back.
 *
 * ⚠️ **This and [`ringWord`] round differently on purpose**: above 100
 * both drop the decimals, below it a ring says `12$` where this says
 * `12.34$` — the ring has four characters, this line has as many as it
 * needs. What they may **never** differ on is the unit itself.
 *
 * ⚠️ **The unit is a label, never a rate.** An account may carry a
 * `unit` its owner typed, because a gateway can stamp 「USD」 on
 * renminbi (「他说 usd,但可能是 rmb。同样的数字,单位不同而已」) — the
 * node swaps the *name* before the board is sent and touches no digit.
 * **Nothing here may grow into a conversion**: no rates, no sources,
 * no arithmetic. That is a different feature and a different ruling.
 */
/* ⚠️ 墓碑 (WORDS-1008 → UX-53): `money`, this page's own; `words.ts`
   `money` is the one formatter (「$457 / $1,000」). */

/* ⚠️ **Tombstone: `SPAN_MINUTES` and `ringWindows` are gone,
   2026-09-07 — and with them the rule 「一个模型的份额不是第三个长度,
   所以它不上环」.**

   That rule was right about *concentric arcs*: stacking a week's
   Fable share inside the week it is a share of made two radii mean
   two different things. The drawing changed, and the rule did not
   survive the change. On a dial there are no radii to confuse — every
   window is a mark on one rim, at the angle of its own number — and
   the user's judgment is that all of them belong there:
   「你绘制的只有两个外环线段。但它有四个环。如果是两两重叠就没关系」.

   **The replacement is a counting rule, not a filter**: the rim
   carries exactly as many pips as the spread has dials, one per
   window, and two windows at the same percent are two pips on one
   spot. A window khor has no length for still gets a pip, because the
   endpoint still gave it a number — where the old code needed a
   `SPAN_MINUTES` entry to draw anything at all.

   `windowId` stayed: it is an identity, not an ordering. */

/** One window's identity, for a React key and for the gate's selector:
    the span, plus the model it is limited to where there is one. The
    same pair the node merges on (`QuotaWindow::scope`). */
function windowId(w: QuotaWindow): string {
  const span = typeof w.span === "string" ? w.span : `other:${w.span.other}`;
  return w.scope ? `${span}:${w.scope}` : span;
}

/** 订阅 or 计费. */
function kindWord(k: string): string {
  switch (k) {
    case "sub":
      return gui.quota_kind_sub;
    case "bill":
      return gui.quota_kind_bill;
    // A kind from a newer khor, shown as itself — `providerWord`'s
    // default and the same bargain. 计费 over a row that is not billed
    // would be khor claiming; the other khor's own word is visibly not
    // khor's.
    default:
      return k;
  }
}

/** The machine a subscription was read on, or 「khor 登记」 for an
    account. **The machine's own name, not 「本机」** — 2026-09-02:
    「本机不用写一个括号在机器名旁边」. */
function fromWord(from: string): string {
  return from === "" ? gui.quota_from_khor : from;
}

/**
 * A window's name — the same string on the row and in the detail. No
 * short form: a second spelling of one window is the drift this page's
 * whole vocabulary is built to avoid.
 *
 * **Three sources, in this order, and only the first is khor's.** A
 * window limited to a model wears that model's name exactly as the
 * endpoint spelled it (「Fable」) — khor has no word for a model it may
 * not have heard of, and inventing one is how a page ends up naming
 * something the vendor renamed last week. A whole-plan window of a
 * length khor can order gets the catalog's word. A length khor cannot
 * order wears the endpoint's own group word, which may not be a human
 * sentence — that is the endpoint talking, not khor claiming.
 */
function windowWord(w: QuotaWindow): string {
  const span = typeof w.span !== "string"
    ? w.span.other
    : w.span === "five_hour"
      ? gui.quota_five_hour
      : gui.quota_seven_day;
  // **Both halves, joined by a separator that is not copy.** 「名字从
  // payload 来」 (2026-09-06) forbids khor spelling the *model*; it does
  // not say to throw the length away, and 「Fable」 alone leaves a
  // reader with no idea what period they are 35% through. The `·` is
  // punctuation, not a word, so it stays out of `zh.toml`.
  return w.scope ? `${span} · ${w.scope}` : span;
}

/**
 * One line of the 额度 list, whichever of the two things it is.
 *
 * **The subscription is a row, not a band at the foot** (2026-09-06:
 * 「不要有现在下方单独一个订阅的横条」). It had a strip of its own
 * because it is the one reading khor does not get from a registered
 * key — but that is a fact about *where it comes from*, which is now
 * what the 来源 axis says, and a page that lists what you have should
 * list all of it.
 */
type Row = {
  id: string;
  name: string;
  /** `sub` or `bill` — see `zh.toml`'s note: it answers both 「按什么计」
      and 「这一行怎么来的」. */
  kind: string;
  provider: string;
  /** The machine whose Claude Code was read, or `""` for 「khor 登记」 —
      **not** the machine holding an account's key, which is a property
      of the account and lives in its detail. */
  from: string;
  /** The plan behind this row, where the row has one —「Max 20x」 for
      the subscription, nothing for a registered account. Read from the
      stored credential by the node (`Quota::plan`), which is why it is
      a product name rather than a catalog word. */
  plan: string | null;
  account: AccountRing | null;
  windows: QuotaWindow[];
  credits: QuotaCredits | null;
  /**
   * How full this row is, `0..=1`, or `null` for 「no fraction」 — the
   * arc of its dial and the number in the middle.
   *
   * **Always the node's** (`Quota::fill` probed, `AccountReading::fill`
   * registered), and that is the point of the field. A subscription is
   * drawable two ways now — probed and registered — and if each worked
   * its own share out of the windows, 「the two draw the same arc」
   * would be a property somebody had to keep true. One number makes it
   * a property nothing can break.
   *
   * ⚠️ **Tombstone: `headline()` decided this here until 2026-09-07.**
   * The rule is unchanged and it was right; it lives in
   * `khor_node::quota::whole_plan_fill` now, with its reasoning.
   */
  fill: number | null;
  /**
   * How old this reading is, in ms, and `null` for 「taken just now」.
   *
   * ⚠️ **The subscription had no such field until 2026-09-07, and that
   * is what 2026-08-28 actually removed.** The tombstone in `zh.toml`
   * says 「同一刀去掉的还有读数年龄」 and reads as a display that was
   * dropped; what was dropped was the number ever reaching this file.
   * `Quota::as_of` has been on the wire the whole time (「`None` means
   * just now, this call」), and the cache it distinguishes is five
   * minutes deep — so the screen could be five minutes stale with
   * nothing on it saying so, which is the sentence that tombstone's own
   * last paragraph ends on.
   */
  age_ms: number | null;
};

function accountRow(a:AccountRing):Row { return {
      id: a.reading.account,
      name: a.reading.name,
      kind: a.kind,
      provider: a.reading.provider,
      // **来源 is where the reading came from.** A subscription is read
      // through a login on its home machine, so it names that machine —
      // the same answer the probed row gives, which is what lets one
      // replace the other. A billed account's reading comes from a key
      // somebody filled in, which is 「khor 登记」 and not a machine.
      from: a.kind === "sub" ? a.home_name : "",
      plan: a.reading.plan,
      account: a,
      windows: a.reading.windows,
      credits: a.reading.credits,
      fill: a.reading.fill,
      // The node answers 0 for a reading this machine took itself.
      //
      // ⚠️ **A subscription read here is the exception, because it is
      // replacing a row that already told the truth.** The probed row
      // shows its reading's real age (`Quota::as_of`), and that reading
      // comes out of a machine-wide cache up to five minutes deep — so
      // a registered row claiming 「刚刚」 would be a step backwards on
      // the one row a person can compare against yesterday. Its own
      // `at_ms` is that same age, carried by the node.
      //
      // **A billed account read here has the same cache and is left
      // alone**: nothing on that row has ever said otherwise, and
      // changing it is a ruling about the age axis, not about
      // subscriptions.
      age_ms:
        a.mine && a.kind === "sub" ? Date.now() - a.reading.at_ms : a.mine ? null : a.age_ms,

}; }

/** The same account identity in its list row and opened detail header. */
function accountIdentity(row:Row,devices:readonly DeviceRow[]){
  return {
    face:{machine:devices.find(device=>device.id===row.account?.reading.home)?.face??null},
    mark:providerKind(row.provider),
  };
}

/**
 * Credits as a share of something, or `null` when it is not one.
 *
 * **A dial needs a denominator and credits only sometimes has one.**
 * The endpoint reports a `monthly_limit` on some accounts and not on
 * others (the capture this was written against reports a spend and no
 * ceiling at all), so credits joins the pips **only when it has a
 * fraction of its own** — 2026-09-07:「Credits 只有在有分母时才是一个
 * 环」. With no ceiling it is a line of facts beside the dial, not an
 * empty track on it: an empty track is the picture of *nothing used*,
 * which is the opposite of what a spent-out balance means.
 *
 * `enabled` is `extra_usage.is_enabled` (`khor_node::quota`), which is
 * the switch that decides whether this money can be spent at all — off,
 * and there is no window to be a fraction of either.
 */
function creditsPct(c: QuotaCredits | null): number | null {
  if (c === null || !c.enabled) return null;
  if (c.used == null || c.monthly_limit == null || c.monthly_limit <= 0) return null;
  return Math.min(100, (c.used / c.monthly_limit) * 100);
}

/**
 * Whether the subscription's extra usage has a real reading to draw.
 *
 * **Switched on, and at least one figure the endpoint stated** (owner,
 * 2026-10-07:「额外用量和已用，没有真实读数就不画」). Off, unreadable or
 * unknown, the whole block is absent — no 「不可用」, no reason, no 「—」:
 * a block that only says 「there is nothing here」 is a line a person
 * reads to learn nothing.
 */
function creditsShown(c: QuotaCredits | null): c is QuotaCredits {
  return c !== null && c.enabled && (c.used != null || c.balance != null || c.monthly_limit != null);
}

/** One thing a subscription's dial is made of: a window, or credits
    when credits has a ceiling.

    **`window` is not decoration.** Credits is a part of this dial and
    it is still not a window — it is money, it does not refill, it has
    no reset — so what is drawn from this list carries the two names
    apart, and only a real window answers to 「window」. */
type Dial = { id: string; word: string; pct: number; resets_at: number | null; window: boolean };

/**
 * Everything the subscription's dial is made of — **one list, feeding
 * the rim, the row and (later) the spread**, so their counts cannot
 * disagree.
 *
 * That is the rule that replaced `ringWindows`'s filter: 「轮缘卡点数 =
 * 展开后的表盘数,一一对应」. A window this build has no length word for
 * is still a pip, because the endpoint still gave it a number.
 */
function subDials(r: Row): Dial[] {
  const out: Dial[] = r.windows.map((w) => ({
    id: windowId(w),
    word: windowWord(w),
    pct: w.used_pct,
    resets_at: w.resets_at,
    window: true,
  }));
  const credits = creditsPct(r.credits);
  // Never a reset: credits is money, it does not refill by itself.
  if (credits !== null) {
    out.push({ id: "credits", word: gui.quota_credits, pct: credits, resets_at: null, window: false });
  }
  return out;
}

/* ⚠️ **Tombstone: `headline()` lived here until 2026-09-07.**

   It answered 「which window speaks for the whole plan」 — the longest
   unscoped one — and it answered it correctly. **What changed is not
   the rule, it is how many places could ask.** A subscription used to
   reach this file exactly one way, probed off this machine; it can now
   also arrive as a registered account, whose reading comes back over
   the mesh with a share already in it. Two sources for one picture, and
   「the probed row and the registered row draw the same arc」 becomes a
   property somebody has to keep true — a shape this page has paid for
   before.

   So the rule moved **whole**, its reasoning with it, to
   `khor_node::quota::whole_plan_fill`: why the longest *unscoped*
   window rather than the fullest, why `is_active` is not a trustworthy
   signal, why nothing is drawn when no window covers the plan. Both
   readers carry the node's one number in `Row.fill` now, and the two
   rows cannot disagree because there is nothing left to disagree with.

   `subDials` stayed here on purpose: its pips are the windows
   themselves, one mark per reading, and no choosing happens in it. */

/**
 * What sits in the dial's centre: the share when there is one, the
 * spend when there is a number but no denominator, what is left when
 * the provider reports a wallet rather than a spend, nothing else.
 *
 * **Everything here is at most [`RING_CHARS`]** — see `ringWord`. It is
 * the same function on the card and on the row: one seat, one rule, and
 * the card's larger ring does not get a longer string just because it
 * would fit. Two spellings of one figure on one screen is what this
 * page keeps coming back to.
 */
function centre(r: AccountRing): string {
  const { reading } = r;
  if (reading.trouble) return "";
  if (reading.fill != null) return `${Math.round(reading.fill * 100)}%`;
  // **`r.unit`, not `reading.currency`.** The reading carries the
  // endpoint's own code, which is not a mark and is not khor's to
  // translate into one; the mark is the person's, defaulted here and
  // nowhere upstream.
  const mark = markOf(r.unit);
  if (reading.spent != null) return moneyIn(reading.spent, mark, RING_CHARS);
  if (reading.remaining != null) return moneyIn(reading.remaining, mark, RING_CHARS);
  return "";
}

/* ⚠️ **Tombstone: `share()` is gone, 2026-09-07** — it drew the card's
   dial with a percentage or **nothing**, and the nothing was wrong.

   User:「说过的没有额度的环,显示金额,你也没有做到」. A reading with no
   denominator (不限量, a prepaid wallet) now shows its **money** in the
   middle, the same thing the list row has always shown — the card and
   the row say one thing, not two.

   ⚠️ **What went here before was a note explaining why the mock was not
   followed, and that note was wrong.** It argued that the mock printed
   the money twice — under the dial and again in the facts — so the
   dial's copy was a draft's blemish. **The mock was right.** The two
   figures are not one sentence said twice: the middle of the dial is
   「what this account has spent」, and the list beside it is
   「已用 / 上限 / 重置」. One is a reading, the other is its parts.

   **This is written down rather than quietly deleted** because the old
   note told the next person that a missing line in the mock was
   deliberate. Somebody comparing the mock to this file has now been
   misled once; they should not be misled twice.

   The subscription's dial is **not** this case and keeps its empty
   middle: with no whole-plan window there is no number to put there —
   not a money figure either, because a subscription has no 「spent」.
   That one is bare track and nothing, ruled separately (`headline`). */


/**
 * How much arc to draw for an account.
 *
 * **A ring with no ceiling is a full ring, not an empty one**
 * (2026-09-06 user ruling). An 不限量 plan and a prepaid wallet both
 * have a reading and no denominator, and the old code drew them as bare
 * track — which is the picture of *nothing used*, the opposite of what
 * is true. There is nothing to be a fraction *of*, so the honest arc is
 * the whole circle in neutral ink: the ring says「this is fine」and the
 * centre says the number.
 *
 * **Only 问不出来 leaves track showing**, and that is the point of the
 * distinction: an empty ring now means one thing — khor could not get
 * an answer — instead of meaning that *or* an unlimited plan.
 *
 * **This is a drawing rule and it lives here**, in the face. The node's
 * `fill` stays `None`: it is the honest answer to「what fraction」, and
 * turning it into 1.0 up there would put a number on the wire that the
 * provider never reported.
 */
function arcOf(r: Row): number | null {
  if (r.account?.reading.trouble) return null;
  // ⚠️ **A share that is neither a number nor `null` is left to draw
  // `NaN`, and that is a decision.** 2026-09-07 the replica stopped
  // supplying `fill` and this drew `A57.6 57.6 0 0 0 NaN NaN`. A guard
  // here would have turned the gate's message — which carries that
  // `NaN` and so names its own cause — into a generic 「no reading」:
  // **a failure that says what happened, traded for one that does
  // not.**
  //
  // ⚠️ **It is not invisible, which is the opposite of what this
  // comment first said.** The first draft argued 「the browser ignores
  // a NaN path, so the screen is identical either way」. **A screenshot
  // that day showed the subscription's ring drawn as a broken arc with
  // stray strokes, while every account's ring beside it was whole** —
  // and the geometry gate was **green** through it, because NaN
  // segments never enter a bounding box. So the true cost of this
  // choice is not 「a worse message」, it is 「a visibly broken ring」,
  // and it is only ever paid where the reading comes from a replica.
  //
  // ⚠️ **It rests on one thing, and that thing is a rule somebody could
  // break next week: the node always sends `fill`.** `khor_node::proto`
  // bans `skip_serializing_if` and gives tail fields `serde default`, so
  // an `Option` crosses as `null` and never as an absent key —
  // `undefined` is a state only a hand-written replica can reach. **Put
  // `skip_serializing_if` on `Quota::fill` or `AccountReading::fill` and
  // this stops being gate-only evidence and starts drawing NaN in front
  // of people**, with nothing anywhere to say so.
  // **A subscription with no whole-plan window draws bare track, never
  // a full ring.** A full ring says 「nothing caps this」 about an
  // account; about a subscription it would say 「your week is gone」.
  // The two things a full ring can mean are opposite here, which is why
  // the `?? 1` below is deliberately not shared with this branch.
  if (r.kind === "sub") return r.fill;
  return r.fill ?? 1;
}

/** The middle of a row's dial. A registered row says what its reading
    says (`centre`); a probed subscription has no reading object, so its
    share is spelled here — the same rounding, on the same number. */
function centreOf(r: Row): string {
  if (r.account) return centre(r.account);
  return r.fill == null ? "" : `${Math.round(r.fill * 100)}%`;
}

/**
 * **Near and over, by the node's two steps** — 90 and 95, `khor_core`'s
 * `Fill::strain`, said once more here because a window's share arrives as
 * a percentage with no strain of its own (the account's `strain` is its
 * whole-plan fill's). The gauge, the bar and the number of one window read
 * it the same way (UX-53).
 */
function pctStrain(pct: number): Strain | null {
  return pct >= 95 ? "critical" : pct >= 90 ? "tight" : null;
}

/** A wallet's top-right: what it has left, or what it has spent when
    that is all the endpoint says (the lead, 2026-10-08: no ring, the
    balance). */
function walletWord(r: Row): string | null {
  const a = r.account;
  if (!a) return null;
  if (a.reading.remaining != null) return money(a.reading.remaining, markOf(a.unit));
  if (a.reading.spent != null) return money(a.reading.spent, markOf(a.unit));
  return null;
}

/** One line of the account page's lead: a window, the budget, extra usage. */
type Line = Dial;
/** One figure under the lines: a word and its money. */
type Figure = { key: string; word: string; value: ReactNode };

/** Extra usage, as figures: what was spent against its ceiling, and what
    is left. Drawn only with a real reading (`creditsShown`). */
function creditFigures(c: QuotaCredits): Figure[] {
  // The endpoint says `USD`; the figure wears `$` (`markOfCode`).
  const mark = markOfCode(c.currency);
  const out: Figure[] = [];
  if (c.used != null) {
    out.push({
      key: "credits-used",
      word: gui.quota_credits,
      value: c.monthly_limit != null ? gui.accounts_of(money(c.used, mark), money(c.monthly_limit, mark)) : money(c.used, mark),
    });
  } else if (c.monthly_limit != null) {
    out.push({ key: "credits-monthly", word: gui.quota_credits_monthly, value: money(c.monthly_limit, mark) });
  }
  if (c.balance != null) out.push({ key: "credits-balance", word: gui.accounts_remaining, value: money(c.balance, mark) });
  return out;
}

/** An API account's money, as figures: every fact the old two-column
    list held, one line (UX-53: 「去掉重复和次要的字」 — the labels it
    shared with the bar are gone, the facts are not). */
function billFigures(acc: AccountRing): Figure[] {
  const r = acc.reading;
  const mark = markOf(acc.unit);
  const out: Figure[] = [];
  if (r.spent != null) {
    const spent = r.limit != null ? gui.accounts_of(money(r.spent, mark), money(r.limit, mark)) : money(r.spent, mark);
    out.push({ key: "spent", word: gui.accounts_spent, value: r.unlimited ? `${spent} · ${gui.accounts_unlimited}` : spent });
  }
  if (r.remaining != null) {
    out.push({ key: "remaining", word: gui.accounts_remaining, value: money(r.remaining, mark) });
    // The wallet's one line: the endpoint answers a balance and nothing
    // else — said as what the provider gave, never what khor cannot draw.
    if (r.spent == null) out.push({ key: "balance-only", word: gui.accounts_balance_only, value: "" });
  }
  if (BUDGETED.includes(r.provider) && r.limit == null && !r.unlimited) {
    out.push({ key: "no-budget", word: gui.accounts_budget, value: gui.accounts_no_budget });
  }
  // A reset with no line to ride (no fraction) is a figure of its own.
  if (r.fill == null && r.resets_at != null) out.push({ key: "resets", word: gui.accounts_resets, value: <Resets at={r.resets_at} /> });
  // 到期, only where there is one (a token that never expires is `null`).
  if (r.expires_at != null) out.push({ key: "expires", word: gui.accounts_expires, value: until(r.expires_at * 1000) });
  // **本月 and 累计 only beside each other** — one alone is the ambiguity
  // of which 「已用」 it is again.
  if (r.spent_this_month != null && r.spent_all_time != null) {
    out.push({ key: "month", word: gui.accounts_this_month, value: money(r.spent_this_month, mark) });
    out.push({ key: "all-time", word: gui.accounts_all_time, value: money(r.spent_all_time, mark) });
  }
  return out;
}

/**
 * **↻ and the time** — a reset, beside a window's name and at the row's
 * left-bottom (UX-53, the owner 2026-10-08: 「重制用一个刷新 icon，不必写
 * 俩字」): `IconReload` at the text's size in the secondary ink, then the
 * two units bare (`untilBare`); the glyph carries the direction, and the
 * whole sentence stays for a reader that cannot see it (「2 小时 14 分后
 * 重置」, `gui.quota_resets(until(…))`).
 */
function Resets({ at, mark }: { at: number; mark?: Record<string, string> }) {
  const said = gui.quota_resets(until(at * 1000));
  return (
    <span
      data-quota-resets={at}
      {...mark}
      role="img"
      aria-label={said}
      title={said}
      // `align-top`: an inline-flex box on its baseline grew the row's
      // second line by 2 px (1.5 under a finger), and the gauge beside the
      // two lines is cut to their leading (ux-q3, `check-face` quota a).
      className="inline-flex min-w-0 items-center gap-xxs align-top text-callout text-muted-foreground tabular-nums"
    >
      <IconReload className="size-[1em] flex-none" />
      <span aria-hidden="true" className="truncate">
        {untilBare(at * 1000)}
      </span>
    </span>
  );
}

/* ⚠️ 墓碑 (2026-10-12): `RowGauge` は去掉了。list 行里的百分比已经在右上角
   corner 里，一行只需要一种读法；card 页才是 dial 合适的地方。
   `ROW_GAUGE_H` 和 `RowGauge` 随之删除。 */

// ⚠️ 墓碑: `SUB_ID` (「sub:local」), the probed subscription row's id,
// retired 2026-09-22 with the row (docs/SHELL.md 第七轮 第 3 条).

/**
 * What a row answers on each of the three axes, **in the axis's own
 * terms** — the same strings the filter ticks and the group headings
 * are made of.
 *
 * There is exactly one of these, and everything that narrows or groups
 * this list reads it. The alternative (a `switch` in the filter and
 * another in the grouper) is what `words.ts` calls the drift: two
 * places deciding what 来源 means, agreeing until the day one of them
 * is edited.
 *
 * **One value per axis, never a list.** 来源 is where this row's
 * reading came from — a subscription's machine, or 「khor 登记」 for
 * an account you filled a key in for. It is deliberately *not* the
 * machine holding the key: that is a property of the account, it lives
 * in the detail, and a row that belonged to two 来源 groups at once
 * would make「按来源分组」 draw the same row twice.
 */
function answersOf(r: Row): Record<string, string> {
  return { "kind:": r.kind, "by:": r.provider, "from:": r.from };
}

/** The word for one axis value. **The filter's tick and the group's
    heading print this same call**, so a value cannot be spelled two
    ways on one screen. */
function valueWord(axis: string, value: string): string {
  switch (axis) {
    case "kind:":
      return kindWord(value === "sub" ? "sub" : "bill");
    case "by:":
      return providerWord(value);
    case "from:":
      return fromWord(value);
    default:
      return value;
  }
}

/** The axis's own name, for the heading over its ticks and over its
    group. */
// ⚠️ 墓碑 (UX-48): `whatOf` (「Claude 订阅」, the row's aside), `pctWord`
// and `resetWord` (「剩 40% · 周三 14:00 重置」, its second line).

/**
 * The line under a row's name — **类型 · 提供商**, the same pair on
 * every row.
 *
 * # Why the name cannot carry any of this
 *
 * 2026-09-07:「标题是用户可以自己起的。我们要有个统一的类型模型,订阅/
 * 计费、厂商。写在副标题。」 **The title is free text somebody typed**,
 * so it classifies nothing — and a list still has to let a reader see,
 * at a glance, what each row *is*. There is exactly one place left for
 * that, and this is it.
 *
 * **「统一的类型模型」 is the judgment, not a description.** Every row is
 * described by the same pair — kind, then provider — whichever kind of
 * thing it is. The version this replaces was `r.plan ?? provider`: a
 * subscription wore its plan and an account wore its provider, **two
 * kinds of row speaking two different languages**, which is precisely
 * what a 「unified model」 rules out.
 *
 * # ⚠️ This line has been three segments, then one, and is now two
 *
 * Each change had a reason and none of them was style:
 *
 * - **Three** (类型 · 提供商 · 来源) was the first shape. At this
 *   column's 288 the third was drawn as 「khor 登…」 — an axis you can
 *   filter by and cannot read.
 * - **One** came when 来源 moved to the group heading (the page opens
 *   grouped by it) and the plan moved to a chip beside the name. The
 *   row then said the plan, or the provider.
 * - **Two, now**, because that one word was not a *model*: it said a
 *   different kind of fact depending on the row. 来源 stays on the
 *   heading; the plan goes back to the card's head, where it has room.
 *
 * The plan is off the row entirely — it is a product name for one
 * vendor's one product, and a row's job here is to say what *kind* of
 * thing this is.
 */
function subLine(r: Row): string {
  // A subscription names the product (「订阅 · Claude」), not the API the
  // same vendor sells (`quota-sub-provider-claude`, 2026-10-03).
  const who = r.kind === "sub" && r.provider === "claude" ? gui.quota_sub_provider_claude : providerWord(r.provider);
  return [kindWord(r.kind), who].join(" · ");
}

/* ⚠️ **Tombstone: `creditWord` is gone, 2026-10-07.** It turned
   `disabled_reason` into a status word beside 「不可用」; the owner ruled
   that extra usage which is off draws nothing at all (`creditsShown`),
   so there is no reason left to word. */

function axisWord(axis: string): string {
  switch (axis) {
    case "kind:":
      return gui.quota_kind;
    case "by:":
      return gui.quota_by;
    default:
      return gui.quota_from;
  }
}

/**
 * What a row answers on one axis, as the filter reads it — `answersOf`,
 * one axis at a time. Never `null`: every row answers all three.
 */
const quotaPick =
  (axis: string) =>
  (r: Row): string =>
    answersOf(r)[axis] ?? "";
/** The three axes as the sieve reads them: keys and answers, no words. */
const QUOTA_SIEVE = QUOTA_AXES.map((key) => ({ key, pick: quotaPick(key) }));
/** …and with their headings and words, for the menu and the box. A
    function, not a constant: the words are catalog reads (批 D3). The
    tick and the group heading print the same `valueWord`. */
const quotaAxes = (): ListAxis<Row>[] =>
  QUOTA_AXES.map((key) => ({
    key,
    heading: axisWord(key),
    pick: quotaPick(key),
    label: (v) => valueWord(key, v),
  }));

/**
 * Which rows the bar's search and filter leave standing — the same
 * shape `visibleSessions` has, and the same two decisions:
 *
 * **AND across axes, OR within one.** Ticking 订阅 and 计费 means
 * 「either」; ticking 订阅 and a provider means 「the subscription, and
 * from that provider」. That half is `lib/list-filter`'s `sieve`, the
 * one every list with a filter uses (moved there 2026-09-29; this page
 * carried its own copy of the same loop until then).
 *
 * **Search reads what the *page* shows** — which stopped being the
 * same as what the row shows on 2026-09-07, when the sub-line was cut
 * to one word.
 *
 * The rule it replaces was 「search reads the words on the row」, and
 * its reason was that a hit you cannot see on the row it matched reads
 * as the search being broken. That reason survives; what changed is
 * where the words are. 来源 is the heading over the group this page
 * opens on, 类型 and 提供商 are the ticks in the bar and the headings
 * you get by choosing those axes — **all three are on the glass, none
 * of them is on every row.** So typing 「turing」 still lands you
 * somewhere you can see why, and searching a field the page never
 * prints is still not a thing this box does.
 */
export function visibleQuota(rows: Row[], query: string, ticked: string[]): Row[] {
  const q = query.trim().toLowerCase();
  return sieve(rows, ticked, QUOTA_SIEVE, QUOTA_AXES).filter((r) => {
    if (q === "") return true;
    const on = answersOf(r);
    const said = [r.name, r.plan ?? "", ...QUOTA_AXES.map((a) => valueWord(a, on[a] ?? ""))].join(" ");
    return said.toLowerCase().includes(q);
  });
}

/** How the list is cut into groups. `none` is a real choice, not a
    missing one: three axes and no way back to a flat list would be a
    control you cannot undo. */
const GROUP_NONE = "none";

/**
 * **来源 is the default, and that is not a preference about ordering.**
 *
 * 2026-09-07 cut the sub-line down to one word — the plan for a
 * subscription, the provider for an account — because three segments in
 * a 288-wide column truncate. 来源 was one of the three that left. It is
 * still an axis you can filter by and still an axis you can group by,
 * and with neither of those switched on it would be **an axis you can
 * sieve with and cannot see**: the exact shape this repo keeps being
 * bitten by (an axis you can tick but cannot read off the row).
 *
 * Grouping by it puts it back where it can be read — as the heading over
 * the rows it describes, which is also where the mock has it. The other
 * two axes are one press away and neither was ever visible on the row
 * for free.
 */
const GROUP_DEFAULT = "from:";

/**
 * ⚠️ **A new key, on purpose** (`…group` → `…group.v2`, 2026-09-07).
 *
 * The default moved from 「不分组」 to 来源, and the old key holds
 * literally `"none"` on every machine that has ever opened this page —
 * including one where nobody chose it, because the old default was
 * written down the first time the control was touched. Reading it back
 * would mean the ruling above lands on no screen that has ever seen
 * this page, which is the same as not making it.
 *
 * **The storage cannot tell 「he chose flat」 from 「he never chose」**,
 * and that is why this is a rename rather than a migration: with one
 * string there is no answer to distinguish, so the honest move is to
 * start the question over rather than infer an answer nobody gave.
 * A person who wants a flat list is one press from it and that press is
 * remembered.
 *
 * # ⚠️ This is not a general move, and here is its expiry date
 *
 * **Renaming the key throws away everybody's setting.** It is allowed
 * this once because of a fact with a date on it: the axis being
 * defaulted to was *itself* added at 18:15 on 2026-09-06 (`3e9b4d9`,
 * 「额度那栏接上搜索、三条轴的过滤和分组」), seven hours before this
 * change — and in those seven hours the only sessions that opened this
 * page on any machine were development and acceptance. **Every stored
 * value is a leftover from building it, not a choice anybody made**, so
 * 「respect the explicit choice」 is protecting something that does not
 * exist.
 *
 * The next person changing this default will very likely **not** have
 * that fact. If the axis has been in real hands for months, renaming
 * the key is throwing away other people's settings, and the honest fix
 * is the one this note keeps pointing at: **make the storage able to
 * tell 「chose flat」 from 「never chose」** — a second value, or an
 * absent key meaning absent — and then a default can move without
 * touching anybody's answer. That work is not done here; it is what
 * this shortcut is borrowed against.
 */
const GROUP_KEY = "khor.quota.group.v2";

function accountSideRow(account:AccountRing,devices:readonly DeviceRow[]):SideRow {
  const r=accountRow(account),win=rowWindow({windows:r.windows,fill:r.fill,resets_at:account.reading.resets_at});
  const pct=win?Math.round((1-win.left)*100):null,wallet=pct===null&&!account.reading.trouble?walletWord(r):null;
  return {id:r.id,group:'',pinned:account.pinned,...accountIdentity(r,devices),title:r.name,name:r.name,
    sub:<span className="flex min-w-0 items-center gap-in"><span className="truncate">{subLine(r)}</span>{win?.resets_at!=null&&<Resets at={win.resets_at}/>}</span>,
    corners:{top:account.reading.trouble?<span data-quota-state>{gui.day_unreachable}</span>:pct!==null?<span data-quota-pct={pct} data-corner-keep className={cn("inline-block w-[4.6em] flex-none text-right",pct>=100?"font-title text-strain":"text-foreground")}>{`${pct}%`}</span>:wallet?<span data-quota-balance data-corner-keep className="text-foreground">{wallet}</span>:undefined,
      bottom:r.age_ms===null?undefined:<span data-quota-age-cell className="inline-block min-w-[4.6em] text-right">{agoOf(r.age_ms)}</span>},
    find:`${r.name} ${subLine(r)}`,menu:[]};
}

function storedGroup(): string {
  try {
    const raw = window.localStorage.getItem(GROUP_KEY);
    return raw && (raw === GROUP_NONE || QUOTA_AXES.includes(raw as never)) ? raw : GROUP_DEFAULT;
  } catch {
    return GROUP_DEFAULT;
  }
}

export function QuotaLanding({
  narrow,
  pane,
  query,
  onQuery,
  words,
  onToggleWord,
  screen = "list",
  onOpen,
  onBack,
  landOn = null,
  bare = false,
  stale = false,
  devices,
}: {
  /** **Drawn inside the session's 附栏** (UX-37 §2, the owner's 「额度页面
      布局有问题，有背景」): the rows alone, edge to edge on the column's or
      the sheet's own ground — the seat's head over them, not the
      landing's (the filter, ＋ and the search are the 额度 landing's), and the account
      opens as a card with no ground of its own, as the machine does. */
  bare?: boolean;
  /** The shell cannot reach khor: what is on the board is the last
      answer, and R0's caption says so (components/RegionState). */
  stale?: boolean;
  /** Only for the faces (UX-32): a row's base is its account's home
      machine, and the device table is where faces live. */
  devices: DeviceRow[];
  narrow: boolean;
  /**
   * The list column's width, **the shell's and not this landing's**
   * (2026-09-20 第 6 条 / 第 4 条).
   *
   * It was `w-72`: a fixed number, no seam, no way to put it away, and
   * — the thing the user actually saw — no ground, so this one column
   * sat on `--background` while every other pane in the app sat on
   * `--card`. 「这看起来没有用统一的逻辑进行编写」. All four of those
   * are `ListPane`'s now, and this prop is the one of them a landing
   * cannot supply for itself: the rail is what puts a list away, so the
   * rail has to be holding the same object.
   */
  pane: PaneWidth | null;
  /** The bar's search text and its ticked filter keys. **Held by the
      shell, like every other pane's** (`App`'s `queries` / `words`,
      keyed by landing): the query is per pane so switching landings is
      not a way of clearing a search, and the ticks are remembered on
      this device under `khor.filter.quota`. This landing draws its own
      bar because it is its own region — but the state it drives is the
      same state, in the same place, spelled the same way. */
  query: string;
  onQuery: (q: string) => void;
  words: string[];
  onToggleWord: (key: string) => void;
  /** **The narrow face's half of `App`'s one-screen-at-a-time pair**,
      and it is the shell's state rather than this file's on purpose:
      the entrance animation is keyed off `screen` up there
      (`data-screen`), and a second copy down here would be a landing
      that slides on its own schedule. Wide passes none of the three —
      there the list never leaves, so there is nothing to go back
      from, which is the same rule `DetailPane`'s back button follows. */
  screen?: "list" | "detail";
  onOpen?: () => void;
  onBack?: () => void;
  /** Lands on the first account of this provider once the rows are in
      (UX-30 §2: the session's 附栏 opens 额度 on the session's agent's
      quota) — once, and only while nothing is picked yet. */
  landOn?: string | null;
}) {
  // Inside the 附栏 the account's page has no ‹ (UX-39 §3: 「都不可返回」).
  const inSide = useContext(SeatPick) !== null;
  // **Both outlive a remount.** The narrow face keys its screen box on
  // `screen` (`App`, for the entrance slide), so opening a row mounts
  // this landing afresh: with the board back at null the dead-end guard
  // below saw no rows and sent the detail screen straight back, and the
  // pick was gone besides — pressing any row drew nothing. The probed
  // subscription row hid it, being drawn from `App`'s own state; it went
  // on 2026-09-22 (第七轮 第 3 条) and every row on a phone stopped
  // opening.
  //
  // Kept in `lib/kept` since 第十六轮 (it was a module-level object
  // here), beside the machine card's answers and this page's details.
  const [board, setBoard] = useKept<AccountRing[] | null>("quota.board", null);
  const [picked, setPicked] = useKept<string | null>("quota.picked", null);
  const [groupBy, setGroupBy] = useState<string>(storedGroup);
  // The landing's one act, and its one home: ＋ in L0, pressed straight
  // through (2026-09-30, the owner: 「订阅页右上角不要有登记按钮，这个功能
  // 属于搜索框旁边的 ＋」; ⚠️ 墓碑: it stood at R0's right end as well).
  // The action keeps its plain name even when it opens a dialog.
  const quotaActions = [{ key: "register", label: gui.agent_account_add, onSelect: () => {setModelAccount(undefined);setRegistering(true);} }];
  const [registering, setRegistering] = useState(false);
  useFocusedPage(registering&&!bare&&!inSide);
  const [preview,setPreview]=useState<AccountPreview|null>(null),[previewing,setPreviewing]=useState(false);
  const showAccountPreview=useCallback((value:AccountPreview|null)=>{setPreview(value);if(!value)setPreviewing(false);else if(value.status==='loading')setPreviewing(true);},[]);
  const closeRegistration=(open:boolean)=>{setRegistering(open);if(!open){setPreview(null);setPreviewing(false);}};
  const [modelAccount, setModelAccount] = useState<KhorAgentAccount | undefined>();
  /** Rows whose last pin attempt did not take — the same shape `App`
      keeps for the machine list, and for its reason: what failed
      outlives one opening of a menu. */
  const [pinFailed, setPinFailed] = useState<Set<string>>(() => new Set());
  /** The node's own sentence for a removal it refused, by row. Cleared
      the moment a later attempt on that row gets anywhere. */
  const [removeRefused, setRemoveRefused] = useState<Map<string, string>>(() => new Map());
  /** The account being edited, or null. The row, not the id: the dialog
      fills itself from what the list already knows, so opening it costs
      no round trip. */
  const [error, setError] = useState<string | null>(null);
  const hidden = useHidden();

  useEffect(() => {
    let live = true;
    const tick = () => {
      fetchQuotaBoard()
        .then((rows) => {
          if (!live) return;
          setBoard(rows);
          setError(null);
        })
        .catch((e) => live && setError(String(e instanceof Error ? e.message : e)));
    };
    tick();
    const t = setInterval(tick, hidden ? HIDDEN_MS : POLL_MS);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [hidden]);

  // The board contains admitted accounts only. Discovery and temporary
  // registration live in the import page until the explicit batch is applied.
  const rows: Row[] = (board??[]).map(accountRow);
  // The seat's landing (`landOn`): the first account of that provider,
  // opened once the board has answered, only while nothing is picked —
  // in the 附栏 whatever is picked: the seat lands on the account this
  // session uses each time it is entered (UX-37 §1).
  const landed = useRef(false);
  useEffect(() => {
    if (landOn === null || landed.current || board === null) return;
    landed.current = true;
    if (picked !== null && !bare) return;
    const r = rows.find((x) => x.provider === landOn);
    if (!r) return;
    setPicked(r.id);
    onOpen?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [landOn, board]);
  const shown = visibleQuota(rows, query, words);
  // **Grouped by re-ordering, not by nesting.** The rows stay one flat
  // list and a heading is drawn where the group changes between
  // neighbours — the same mechanism `SessionsList` uses, and for the
  // same reason: a group that no row falls into cannot draw a heading
  // over nothing, with no special case to remember.
  const grouped = useMemo(() => {
    // **Pinned first, under their own heading, in every grouping** — the
    // pinned group every sidebar has (docs/SHELL.md 第四轮 第 1 条); the
    // chosen axis groups the rest.
    const pinned = shown.filter((r) => r.account?.pinned);
    const rest = shown.filter((r) => !r.account?.pinned);
    if (groupBy === GROUP_NONE) return [...pinned, ...rest];
    const order: string[] = [];
    const bins = new Map<string, Row[]>();
    for (const r of rest) {
      const g = answersOf(r)[groupBy] ?? "";
      if (!bins.has(g)) {
        bins.set(g, []);
        order.push(g);
      }
      bins.get(g)!.push(r);
    }
    return [...pinned, ...order.flatMap((g) => bins.get(g)!)];
    // `shown` is rebuilt every render (it is a filter over `rows`), so
    // the deps that matter are the three inputs behind it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rows, query, words, groupBy]);
  // **The pick follows what is on screen.** A row filtered away must
  // not keep the detail: the pane would be showing an account the list
  // no longer offers, with no row lit to say which one it is.
  const current = registering&&!modelAccount?(preview?.ring?accountRow(preview.ring):null):grouped.find((r) => r.id === picked) ?? grouped[0] ?? null;

  // **A detail screen with nothing to show is a dead end**: narrowing
  // the list can take the picked row away (search, a tick), and the
  // shell would still be on the detail half with no row and no way but
  // the back button. Same shape as `App`'s own rule for a session that
  // has gone.
  useEffect(() => {
    // Only once the board has answered: before that there is nothing
    // to judge by, and 「no row」 would be a guess.
    if (screen === "detail" && board !== null && !current) onBack?.();
  }, [screen, board, current, onBack]);

  const chooseGroup = (key: string) => {
    setGroupBy(key);
    try {
      window.localStorage.setItem(GROUP_KEY, key);
    } catch {
      /* the list still groups; only the memory of it is lost */
    }
  };

  // The ticks, gathered from the rows that exist — never enumerated
  // here. **Plus any key already ticked that matches nothing**, or the
  // tick becomes impossible to undo (which also covers a tick restored
  // from storage before the first board has arrived). Both halves are
  // `listOptions`', the one gathering every list uses.
  const options = useMemo<FilterOption[]>(
    () => listOptions(rows, words, quotaAxes(), QUOTA_AXES),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [rows, words],
  );

  // The same options read as the search box's axes — derived from the
  // one list above rather than gathered a second time, so a chip and a
  // tick cannot come back with different answers (`listAxes`). No
  // faces: none of the three values is a machine.
  const axes = useMemo<OmniAxis[]>(() => listAxes(options, QUOTA_AXES), [options]);

  /**
   * The row's own actions — **the same gesture the machine and session
   * lists answer** (2026-09-07:「右键列表里的条目弹 置顶 / 编辑 / 删除」).
   *
   * They were a button on the card until now, which is a control a
   * phone has no room for and a card has no business carrying: the card
   * is the reading, the row is the thing. `RowMenu` gives one mechanism
   * for right-click, long-press and the keyboard's Menu key.
   *
   * **Only a registration has these**, which since 2026-09-07 includes
   * a registered subscription: it has a name somebody chose, a place in
   * the order and a row to remove, so it gets the same three. Since
   * 2026-09-22 every row is a registration — the probed row that had no
   * menu is retired (docs/SHELL.md 第七轮 第 3 条) — so every row has
   * all three.
   *
   * **Each action rejects when it did not take**, which is how the menu
   * learns to stay open: `RowMenu` closes on a resolve and keeps the
   * sentence on screen on a reject, so a failure is reported where the
   * press was made.
   */
  const actionsFor = (r: Row): RowAction[] => {
    const acc = r.account;
    if (!acc) return [];
    const id = acc.reading.account;
    return [
      {
        key: "pin",
        // The word is what pressing it *does*, so it is the opposite of
        // the row's state — which is also what makes this item say what
        // the state is. The failure word rides the item that was
        // pressed (docs/UX.md 做了但没变化 / 失败).
        label: pinFailed.has(id)
          ? acc.pinned
            ? gui.unpin_failed
            : gui.pin_failed
          : acc.pinned
            ? gui.unpin
            : gui.pin,
        failed: pinFailed.has(id),
        run: () =>
          pinAccount(id, !acc.pinned)
            .then(() => {
              setPinFailed((was) => {
                const next = new Set(was);
                next.delete(id);
                return next;
              });
              return fetchQuotaBoard().then(setBoard);
            })
            .catch((e) => {
              setPinFailed((was) => new Set(was).add(id));
              // Rethrown, not swallowed: the menu reads the rejection
              // to decide between closing and staying open.
              throw e;
            }),
      },
      { key: "edit", label: gui.accounts_edit, run: async () => {
        const view = await khorAgent("read"), account = view.accounts.find((a) => a.id === id);
        if (!account) throw new Error(gui.agent_provider_missing);
        setModelAccount(account); setRegistering(true);
      } },
      // 删除 last, behind a line — every sidebar's menu opens on 置顶 and
      // closes on 删除 (2026-09-28 audit 第 16 条, Apple HIG). It was the
      // second item from docs/SHELL.md 第二轮 until then, and 撤掉 and
      // third before that.
      {
        key: "remove",
        label: gui.delete,
        askLabel: gui.delete,
        destructive: true,
        ask: gui.accounts_remove_confirm,
        note: removeRefused.get(id),
        run: () => remove(id),
      },
    ];
  };

  const remove = (id: string) =>
    removeAccount(id)
      .then(() => {
        setBoard((was) => (was ? was.filter((r) => r.reading.account !== id) : was));
        if (picked === id) setPicked(null);
        setRemoveRefused((was) => {
          const next = new Map(was);
          next.delete(id);
          return next;
        });
      })
      .catch((e) => {
        const said = String(e instanceof Error ? e.message : e);
        // **On the menu, not in the error strip.** The press was made
        // there; a refusal that appeared at the top of the pane would
        // leave the person looking at an open menu that said nothing.
        setRemoveRefused((was) => new Map(was).set(id, said));
        throw e;
      });

  // **The rows are `SideList`'s** (docs/SHELL.md 第四轮): the heading
  // where the group changes, its fold, the face with its corner. The
  // box's rule stays `visibleQuota` above, because the pick has to
  // follow what is on screen (`current`) and it is read off the same
  // filtered list.
  const groupOf = (r: Row): string =>
    r.account?.pinned ? "pin" : groupBy === GROUP_NONE ? "" : `${groupBy}${answersOf(r)[groupBy] ?? ""}`;
  const side:SideRow[]=grouped.map(r=>({
    ...accountSideRow(r.account!,devices),group:groupOf(r),selected:current?.id===r.id,
    title:<span data-quota-name className="block min-w-0"><EditableName kind="account" id={r.id} title={r.name} className="block" inputClassName="w-full text-body" nested/></span>,
    menu:actionsFor(r),onOpen:()=>{setPicked(r.id);onOpen?.();},
    openData:{'data-quota-row':r.id,'data-on':current?.id===r.id,'data-provider':r.provider,'data-quota-kind':r.kind,'data-quota-from':r.from||'khor','data-quota-pinned':r.account?.pinned,'data-pinned':r.account?.pinned,'data-trouble':r.account?.reading.trouble??undefined},
  }));
  const list = registering ? <RegisterDialog inline account={modelAccount} accounts={board??[]} devices={devices} open onOpenChange={closeRegistration} presentAccount={ring=>accountSideRow(ring,devices)} onPreview={showAccountPreview}
    onRegistered={(id,fresh)=>{setPicked(id);if(fresh)setBoard(fresh);else void fetchQuotaBoard().then(setBoard).catch(()=>{});}}/> : (
    <SideList
      rows={side}
      // Not read yet: the list's skeleton under its own title row.
      loading={board === null}
      mark={{ "data-quota-list": "" }}
      label={(g) => (g === "pin" ? groupLabel(g) : valueWord(groupBy, g.slice(groupBy.length)))}
      headData={(g) => (g === "pin" ? {} : { "data-quota-group": g })}
      // An empty list is a filter — said the same way either road —
      // unless there is nothing at all (a machine with no login read and
      // nothing registered, 2026-10-01): then the wide face's list is
      // blank and its board says so, and the narrow face's list screen,
      // which has no board, says it here with the way to the ＋ above.
      empty={
        rows.length > 0 ? (
          <span data-quota-none>{gui.no_matches}</span>
        ) : narrow ? (
          <span data-quota-empty>{gui.accounts_empty}</span>
        ) : null
      }
      emptyHow={rows.length === 0 && narrow ? <span data-quota-empty-how>{gui.accounts_empty_how}</span> : undefined}
      none={<span data-quota-none>{gui.no_matches}</span>}
    />
  );

  // **The strip where a title would have sat.** This landing used to
  // print 「额度」 across the top, which no other pane does
  // (docs/UX.md): the pane's name rides its `aria-label`, and the room
  // holds the work — search, the three axes, the grouping, and 登记.
  const bar = registering ? null : (
    <PaneBar
      seat="side"
      title={gui.accounts_tab}
      searchLabel={gui.search_quota}
      query={query}
      onQuery={onQuery}
      filterLabel={gui.filter}
      filter={{ options, chosen: words, onToggle: onToggleWord }}
      axes={axes}
      arrange={{
        label: gui.quota_group,
        options: [
          { key: GROUP_NONE, label: gui.quota_group_none },
          ...QUOTA_AXES.map((a) => ({ key: a, label: axisWord(a) })),
        ],
        chosen: groupBy,
        onChoose: chooseGroup,
      }}
      actions={quotaActions}
    />
  );

  // **Two details, because there are two kinds of row.** The
  // subscription's leads with the same dial its row wears, one size up:
  // the row answers 「什么最先卡住我」 at a glance and the card answers
  // 「每个窗口各是多少」 in words beside it — one drawing, read twice,
  // instead of a second vocabulary on the second screen.
  const acc = current?.account ?? null;
  // **By kind, and that is the whole change here.** 「Has an account」
  // used to mean 「is not a subscription」; a registered subscription
  // has one, so asking the old question would draw *both* cards for it
  // — the windows card and the money card, one under the other.
  const isSub = current?.kind === "sub";
  const dials = current && isSub ? subDials(current) : [];
  // **Every model id on the board**, every account's: the series colours
  // are handed out over it, so one id is one colour on every page (UX-53,
  // `lib/model-band`). **The board alone**, which is in hand before any
  // page draws: a model only a subscription's transcripts carry takes the
  // slot after the board's on that chart (`bandsFor`'s `strangers`).
  // ⚠️ 墓碑 (ux-q3): the transcripts' models folded in too — they arrive
  // only once a subscription is opened (`fetchUsage`), so every API
  // account's colours moved the moment one was (`check-face` quota d).
  const boardModels = useMemo(() => (board ?? []).flatMap((a) => a.reading.model_tokens.map((m) => m.model)), [board]);
  /** **The account page's lead** (UX-53, the owner 2026-10-08: 「窗口简洁
      一点」「点击去不要环和 bar 换行」「重置写在 5H 这种左侧的标题旁边」
      「重制用一个刷新 icon」): one line per window — its name and ↻ the
      time, the bar, the percentage — beside the dial on the wide face;
      **no dial on a phone** (the lead's A), where each line carries its
      own number and the dial's room is the bars'. Nothing wraps: the bar
      gives way, never a word.
      ⚠️ 墓碑: the dial over a column of 「name · N 小时后重置 / bar / %」
      that stacked under it on a phone (F4.4), and before that per-window
      dials (2026-09-07). */
  const lead = (fraction: number | null, strain: Strain | null, pips: Pip[], centreWord: string, lines: Line[], figures: Figure[]) => (
    <div data-quota-lead className="flex flex-nowrap items-center gap-x-group">
      {!narrow && (
        // On the page's left line (`FlushInk`): the dial's first mark,
        // not its box (the redesign, 2026-10-02).
        <FlushInk>
          <Face size={DIAL_CARD_SIZE} stroke={DIAL_CARD_STROKE} ratio={DIAL_CARD_RATIO} crop fraction={fraction} strain={strain} pips={pips}>
            {centreWord}
          </Face>
        </FlushInk>
      )}
      <div className="flex min-w-0 flex-1 flex-col gap-row">
        {lines.length > 0 && (
          <div data-quota-parts className="grid min-w-0 grid-cols-[auto_minmax(1.5rem,1fr)_auto] items-center gap-x-in gap-y-in">
            {lines.map((l) => (
              // `contents`, so the three cells line up in the grid while
              // the line still has an element of its own to be named by.
              <div key={l.id} data-quota-part={l.id} data-quota-window={l.window ? l.id : undefined} className="contents">
                <span data-quota-part-title className="flex min-w-0 items-baseline gap-in whitespace-nowrap">
                  <span data-quota-window-name className="text-body">
                    {l.word}
                  </span>
                  {l.resets_at !== null && <Resets at={l.resets_at} />}
                </span>
                {/* The machine card's bar, the same component; the strain
                    ink from 90%, as the gauge (a window, never money). */}
                <Bar pct={l.pct} strain={l.window ? pctStrain(l.pct) : null} />
                <span
                  data-quota-window-pct
                  className={cn("min-w-[4ch] text-right text-body tabular-nums", l.window && l.pct >= 100 && "font-title text-strain")}
                >
                  {`${Math.round(l.pct)}%`}
                </span>
              </div>
            ))}
          </div>
        )}
        {figures.length > 0 && (
          // **The money, one line of figures under the bars**: what a bar
          // cannot say (已用 $142.30 / $200 · 剩余 $57.70 …), a word in the
          // secondary ink and its figure in the ink.
          <p data-quota-figures className="flex flex-wrap gap-x-base gap-y-xxs text-callout text-muted-foreground tabular-nums">
            {figures.map((f) => (
              <span key={f.key} data-quota-figure={f.key} className="whitespace-nowrap">
                {f.word} <span className="text-foreground">{f.value}</span>
              </span>
            ))}
          </p>
        )}
      </div>
    </div>
  );
  const subDetail = current && isSub && (
    <DetailFrame data-quota-detail={current.id} className="flex flex-col gap-row py-row">
      {/* No head: the name is R0's, the plan and the age are R0's caption
          (`ReadCaption`). The dial's arc is the window that speaks for the
          whole plan (`Row.fill`), its pips one per line beside it. */}
      {lead(
        arcOf(current),
        current.account?.strain ?? null,
        dials.map((d): Pip => ({ word: d.word, v: d.pct })),
        centreOf(current),
        dials.map((d) => ({ id: d.id, word: d.word, pct: d.pct, resets_at: d.resets_at, window: d.window })),
        creditsShown(current.credits) ? creditFigures(current.credits) : [],
      )}
      {acc && <SubscriptionUsage
        key={JSON.stringify([acc.reading.home, current.id, current.provider])}
        account={acc} board={boardModels} hidden={hidden}
      />}
    </DetailFrame>
  );

  const detail = acc && current && !isSub && (
    <DetailFrame data-quota-detail={acc.reading.account} className="flex flex-col gap-row py-row">
      {/* No head: the name is R0's, the plan and the age are R0's caption
          (`ReadCaption`). The same lead as the subscription's: one line
          for the fraction where there is one — the budget, or a new-api
          token's own quota — with ↻ its reset, and the money under it.
          **No pips**: an account is one reading and has no parts. */}
      {acc.reading.trouble ? (
        <p data-quota-trouble={acc.reading.trouble} className="text-body">
          {troubleWord(acc.reading.trouble, acc.reading.provider)}
        </p>
      ) : (
        lead(
          arcOf(current),
          acc.strain,
          [],
          centre(acc),
          acc.reading.fill != null
            ? [
                {
                  id: "fill",
                  word: BUDGETED.includes(acc.reading.provider) ? gui.accounts_budget : gui.accounts_spent,
                  pct: acc.reading.fill * 100,
                  resets_at: acc.reading.resets_at,
                  window: true,
                },
              ]
            : [],
          billFigures(acc),
        )
      )}
      {/* **The models the key is limited to, where a limit is in force**
          — the parser decided it; an empty list draws nothing. */}
      {acc.reading.models.length > 0 && (
        <p data-quota-models className="flex flex-wrap items-baseline gap-1 text-callout text-muted-foreground">
          {gui.accounts_models}
          {acc.reading.models.map((m) => (
            <span key={m} className="rounded bg-secondary px-1.5 font-mono text-caption text-foreground">
              {m}
            </span>
          ))}
        </p>
      )}
      {(() => {
        const u = fromReading(acc.reading);
        return (
          <>
            {/* A log the provider truncated truncates this chart too —
                「看图的人不能以为自己看的是 7 天」 (2026-09-07). */}
            {acc.reading.log_capped != null && u.rows !== null && (
              <div data-quota-days-capped className="text-caption text-muted-foreground">
                {gui.accounts_log_capped(acc.reading.log_capped)}
              </div>
            )}
            <UsageHalf rows={u.rows} why={u.why} today={null} cacheKnown={u.cacheKnown} source="vendor" board={boardModels} />
          </>
        );
      })()}
    </DetailFrame>
  );

  /** 过期 / 离线: the last board stays and R0's right end says so. */
  const staleSay =
    stale || (error && board !== null) ? (
      <span data-quota-stale title={error ?? undefined}>
        {stale ? gui.backend_unreachable : error}
      </span>
    ) : undefined;
  /** The narrow face's head has one line, so it keeps both at its end. */
  const caption = staleSay ?? (current ? <ReadCaption row={current} /> : undefined);
  /** **R0's second line on the wide face** (2026-09-30, the A pages
      「和工作区看齐」): the plan and when the reading was taken, under
      the account's name — moved from R0's right end, which keeps only
      the stale note above. Nothing with no account on the board: an
      empty landing has no reading to date. */
  // **R0's avatar** (2026-10-01, the owner: 「额度页就是厂商的 icon 呀」):
  // the vendor's mark — the one this account's row opens its title with
  // (`sessionMark`), drawn itself at `--avatar` 32, two lines tall, on
  // nothing — no disc, no ring (`PageAvatar`); an account has no face.
  // Never the dial. Nothing with no account open: the landing's name alone
  // heads an empty board. The board under it opens on the dial: the
  // account's name, plan and vendor are R0's, said once.
  const VendorMark = current ? sessionMark("agent", current.provider) : null;
  const subtitle = current && VendorMark && (
    <>
    <PageAvatar kind={current.provider}>
      <VendorMark className="block size-head-ctl" />
    </PageAvatar>
    <PageSubtitle>
      <span
        data-quota-head-sub
        className="min-w-0 truncate text-callout text-muted-foreground tabular-nums"
      >
        <ReadCaption row={current} />
      </span>
    </PageSubtitle>
    </>
  );

  // Never answered and refused: the machine's own sentence where the
  // empty state sits, and 重试 (components/RegionState `error`).
  const empty =
    board === null && error ? (
      <RegionState
        state="error"
        message={error}
        onRetry={() => {
          fetchQuotaBoard()
            .then((rows) => {
              setBoard(rows);
              setError(null);
            })
            .catch((e) => setError(String(e instanceof Error ? e.message : e)));
        }}
      />
    ) : board === null ? (
      <RegionState state="loading-never" />
    ) : (
      // **The sentence, and where the one act lives — no button**
      // (2026-10-01, the owner: 「空状态不加添加工作区和登记」). 登记… has
      // one home, the ＋ beside the search box (10-layout D9); the empty
      // board points at it rather than being a second door.
      // ⚠️ 墓碑 (2026-09-28 → 10-01): 「登记…」 stood here as the empty
      // state's one button (`data-quota-register`), D9's named exception.
      <EmptyState data-quota-empty-state hint={<span data-quota-empty-how>{gui.accounts_empty_how}</span>}>
        <span data-quota-empty>{gui.accounts_empty}</span>
      </EmptyState>
    );

  const previewBody=preview?.status==='loading'?<RegionState state="loading-never"/>:preview?.status==='error'?<RegionState state="error" message={preview.error}/>:preview?<>{detail}{subDetail}</>:<EmptyState>{gui.account_preview_choose}</EmptyState>;
  const previewReading=<ScrollArea data-quota-reading bar="var(--band-h)" className="h-full min-h-0">{subtitle}{previewBody}</ScrollArea>;
  const previewIdentity={face:{machine:devices.find(device=>device.id===preview?.home)?.face??null},mark:providerKind(preview?.provider??'')};
  return (
    <section data-quota-landing aria-label={gui.accounts_tab} className="flex h-full min-h-0 min-w-0 flex-col">
      {/* ⚠️ 墓碑 (2026-09-27): a red strip (`data-quota-error`) stood
          here over the whole landing whenever a poll was refused. With
          a board already read that is 过期 — the last answer stays and
          R0's caption says so (`caption` below); with none it is the
          error state in the board (`empty`). Never a banner
          (components/RegionState). */}
      {registering&&!modelAccount?(narrow?<>
        <div className={previewing?"hidden":"flex min-h-0 flex-1 flex-col"} inert={previewing||undefined} aria-hidden={previewing||undefined}>
          <ListPane mark="data-quota-pane" name={gui.account_import_title} pane={null} narrow seat="side" head={null}>{list}</ListPane>
        </div>
        {previewing&&<div data-account-preview className="flex min-h-0 flex-1 flex-col">
          <NarrowHead>{seated=><header data-detail-header className={seated?"flex min-w-0 flex-1 items-center gap-row self-stretch":"flex min-h-ctl-lg items-center gap-row px-group py-in"}>
            <GlassCircle size="head" data-back aria-label={gui.back} onClick={()=>setPreviewing(false)}><IconBack/></GlassCircle>
            <FaceMark {...previewIdentity} size="head"/><div className="min-w-0 flex-1"><HeaderTitle>{preview?.name}</HeaderTitle>{current&&<p className="truncate text-callout text-muted-foreground"><ReadCaption row={current}/></p>}</div>
          </header>}</NarrowHead>{previewReading}
        </div>}
      </>:<div className="flex min-h-0 flex-1 flex-col">
        <ListPane mark="data-quota-pane" name={gui.account_import_title} pane={pane} narrow={false} seat="side" head={null} seam={{'data-list-seam':''}}>{list}</ListPane>
        <Region kind="detail" title={preview?.name??gui.account_import_title} capped><div data-account-preview className="h-full min-h-0">{previewReading}</div></Region>
      </div>):registering&&narrow?<ListPane mark="data-quota-pane" name={gui.accounts_edit} pane={null} narrow seat="side" head={null}>{list}</ListPane>:rows.length === 0 && (board === null || !narrow) ? (
        // Never read (the skeleton, or the refusal and 重试), or read and
        // empty on the wide face. **The list column and its bar stay**
        // (2026-10-01): the empty state has no button any more, so the
        // ＋ beside the search box is the one way to register the first
        // account, and it has to be there to be pointed at. ⚠️ 墓碑
        // (→ 10-01): an empty landing drew no list column and no bar —
        // 「a search box over an empty list is a control with nothing to
        // do」 — because the board's button was the door. **Still a page
        // with an R0** on the wide face (第十五轮 第 5 条).
        // **A loading list keeps its title row** (the audit fix plan F3.4;
        // W06): the bar is there before the first answer, so nothing
        // jumps when it lands. ⚠️ 墓碑: the column (and on the narrow face
        // the screen's head) was drawn only once the board had been read.
        narrow ? (
          board === null && !error ? (
            <ListPane mark="data-quota-pane" name={gui.accounts_tab} pane={null} narrow seat="side" head={bare ? null : bar}>
              {list}
            </ListPane>
          ) : (
            empty
          )
        ) : (
          <div className="flex min-h-0 flex-1 flex-col">
            {(board !== null || !error) && (
              <ListPane
                mark="data-quota-pane"
                name={gui.accounts_tab}
                pane={pane}
                narrow={false}
                seam={{ "data-list-seam": "" }}
                seat="side"
                head={bar}
              >
                {list}
              </ListPane>
            )}
            <Region kind="detail" title={gui.accounts_tab} caption={stale ? gui.backend_unreachable : undefined}>
              {empty}
            </Region>
          </div>
        )
      ) : narrow ? (
        // **One screen at a time, with a way back** — the same pair the
        // sessions landing draws (2026-09-06: 额度 became an inbox, so
        // it takes the inbox posture). It was a list and a detail
        // stacked in one scroller, which reads as「everything at once」
        // on a phone: no exit, and the thing you pressed opens below
        // the fold you are already looking at.
        screen === "detail" && current ? (
          <div className="flex min-h-0 flex-1 flex-col">
            {/* In the window's first row, not a second bar under it
                (`NarrowHead`, 2026-09-28). */}
            {inSide ? (
              // **Inside the 附栏 the first line is the account's name**
              // (UX-39 §3), the reading's caption at its end; no ‹ and no
              // mark — the 附栏's head above says 额度 with the seat's
              // icon. ⚠️ 墓碑 (lab draft 78801891): the seat's picker
              // drawn a second time here, saying 额度 for the name.
              <div data-head-name className="flex min-h-ctl-lg flex-none items-baseline gap-in border-b px-(--page-inset) py-in">
                <span className="min-w-0 flex-1 truncate text-body font-label">{current.name}</span>
                <span data-region-caption className="flex-none text-callout text-muted-foreground tabular-nums">
                  {caption}
                </span>
              </div>
            ) : (
            <NarrowHead>
            {(seated) => (
            <header
              data-detail-header
              className={seated ? "flex min-w-0 flex-1 items-center gap-row self-stretch" : "flex min-h-ctl-lg flex-none items-center gap-row border-b px-3"}
            >
              {/* **The only exit from this screen**, so it carries the
                  finger floor outright — the rule `DetailPane`'s back
                  button was rewritten for. */}
              <GlassCircle size="head" aria-label={gui.back} data-back onClick={onBack}>
                <IconBack />
              </GlassCircle>
              {/* Reuse this account's list identity: its home machine's
                  face and provider mark, following the avatar setting. */}
              <span data-quota-head-avatar className="flex flex-none"><FaceMark {...accountIdentity(current,devices)} size="head"/></span>
              {/* **The name, said once, here** — the narrow face's R0.
                  ⚠️ Rewritten 2026-09-27: this bar used to hold the way
                  back and nothing else, because the card's first line
                  titled the card and a name here was the same word
                  twice. The card lost that line (「身份只出现一次」,
                  components/Toolbar), so the one place left to say it
                  is this bar, as wide R0 does — with the reading's
                  caption at its right end. */}
              <span className="flex min-w-0 flex-1 flex-col">
                <HeaderTitle>{current.name}</HeaderTitle>
                <span data-region-caption className="min-w-0 truncate text-callout text-muted-foreground tabular-nums">
                  {caption}
                </span>
              </span>
            </header>
            )}
            </NarrowHead>
            )}
            <ScrollArea data-quota-reading bar="var(--band-h)" className="min-h-0 flex-1">
              {detail}
              {subDetail}
            </ScrollArea>
          </div>
        ) : (
          <ListPane mark="data-quota-pane" name={gui.accounts_tab} pane={null} narrow seat="side" head={bare ? null : bar}>
            {list}
          </ListPane>
        )
      ) : (
        <div className="flex min-h-0 flex-1 flex-col">
          {/* The bar belongs to the list column, not to the landing:
              what it narrows is the list, and a bar spanning the detail
              too would say it narrows that as well. Same seat it has on
              the sessions pane — **and since 2026-09-20 it is literally
              the same component** (第 6 条): the ground, the head's
              height, the scroller and the seam all come from
              `ListPane`, and what is left here is the bar and the rows.
              **Both are drawn in the left block** (第十三轮), written
              here: the column beside the rail, the bar in the block's
              first row. What stays on this side is the card, on the
              region's board. */}
          <ListPane
            mark="data-quota-pane"
            name={gui.accounts_tab}
            pane={pane}
            narrow={false}
            seam={{ "data-list-seam": "" }}
            seat="side"
            head={bar}
          >
            {list}
          </ListPane>
          {/* 详情 (A): R0 names the account on the board, the board
              reads it. */}
          <Region
            kind="detail"
            title={current?.name ?? gui.accounts_tab}
            caption={staleSay}
            capped
          >
            <ScrollArea data-quota-reading bar="var(--band-h)" className="h-full min-h-0">
            {subtitle}
            {detail}
            {subDetail}
            </ScrollArea>
          </Region>
        </div>
      )}
      {/* ⚠️ **Tombstone: the subscription band is gone from the foot.**
          2026-09-06:「不要有现在下方单独一个订阅的横条」. It had a strip
          of its own because it is the one reading khor does not get
          from a key you registered — but that is a fact about *where it
          comes from*, and 来源 is now an axis of the list. It is a row
          (`SUB_ID`), its windows are the nested ring on that row, and
          each window is a single ring in its detail. `QuotaRings` had
          no reader left and went with it. */}

    </section>
  );
}


/**
 * What R0 says under the account's name: its plan, and **when it was
 * read** (`PageSubtitle` on the wide face since 2026-09-30; before that
 * R0's right end, which the narrow face's one-line head still is).
 *
 * # Why the age is here, and why the tombstone that removed it stands
 *
 * `zh.toml` carries a tombstone from 2026-08-28: the line naming whose
 * login the reading came through was taken off, and 「同一刀去掉的还有
 * 读数年龄」. **That judgment was true of the thing it was about** — a
 * small grey sentence explaining khor's own plumbing, under a number.
 * The age came back on 2026-09-06 because the machine card said how old
 * its reading was in the same seat, and two cards disagreeing about
 * whether age is a fact worth having is not restraint. What the two
 * share is the seat and the age, not the pair of keys — khor's version
 * says nothing about a vendor's reading, so it is not copied.
 *
 * ⚠️ 墓碑 (2026-09-27): **the seat moved from the card's head to R0.**
 * The card had a first line of its own — the account's name in
 * `title-md`, the plan as a bordered chip, the age at the far end —
 * while R0 above already carried the name. 「身份只出现一次… 板里不许再
 * 有第二个标题」 (components/Toolbar, Board): the name went, and what it
 * carried went to R0's right end, where a reading's age is said on every
 * page (「3 分钟前的读数」, components/RegionState). The plan rides
 * with it because nobody chose it — it comes off the login — so it is a
 * fact about the reading, not something the list row already said.
 *
 * The words are the ones the figures list was already using
 * (`accounts-read-here` / `accounts-read-from`), moved, not rewritten.
 */
function ReadCaption({ row }: { row: Row }) {
  // Who took it: the machine holding an account's key, or the machine
  // whose login the subscription was read through.
  const reader = row.account ? row.account.home_name : fromWord(row.from);
  return (
    <>
      {row.plan && (
        <>
          <span data-quota-plan>{row.plan}</span>
          <span aria-hidden="true"> · </span>
        </>
      )}
      <span data-quota-age={row.age_ms ?? 0}>
        {row.age_ms === null ? gui.accounts_read_here : gui.accounts_read_from(reader, agoOf(row.age_ms))}
      </span>
    </>
  );
}


/** The existing sidebar owns scrolling and task actions. Machine/provider
 * become immutable after connection; both capabilities keep the exact ID. */
export function RegisterDialog({devices,accounts=[],open,onOpenChange,onRegistered,inline=false,account,presentAccount,onPreview}:{
  inline?:boolean;open:boolean;onOpenChange:(open:boolean)=>void;onRegistered:(id:string,board?:AccountRing[])=>void;
  devices:DeviceRow[];accounts?:AccountRing[];account?:KhorAgentAccount;presentAccount?:(account:AccountRing)=>SideRow;onPreview?:(preview:AccountPreview|null)=>void;
}){
 const machines=devices.filter(device=>device.hosts&&!device.sponsor);
 const defaultHome=machines.find(device=>device.me)?.id??machines[0]?.id??'';
 const [filterHome,setFilterHome]=useState<string|null>(null),[discoveryQuery,setDiscoveryQuery]=useState('');
 const [home,setHome]=useState(account?.home??defaultHome),[locked,setLocked]=useState(!!account);
 useEffect(()=>{if(!locked&&!home)setHome(defaultHome);},[defaultHome,locked,home]);
 const back=()=>onOpenChange(false);
 if(inline&&!account)return <SubscriptionDiscovery devices={devices} accounts={accounts} machine={filterHome??defaultHome} onMachineChange={setFilterHome} query={discoveryQuery} onQueryChange={setDiscoveryQuery}
  onBack={back} presentAccount={presentAccount??(row=>accountSideRow(row,devices))} onPreview={onPreview??(()=>{})} onImported={onRegistered}/>;
 const content=<PiAccountForm key={account?.id??'new'} account={account} home={home} hideHome allowUsage onSourceLockChange={setLocked} onConnected={()=>setLocked(true)}
   onCancel={back} onDone={(_view,id)=>{onOpenChange(false);onRegistered(id);}}/>;
 const header=(busy=false)=><SideSeat><div data-quota-register-header className={`${HEAD_IN_ROW} py-in`}>
   <GlassCircle aria-label={gui.back} disabled={busy} onClick={back}><IconBack/></GlassCircle>
   <div className="min-w-0 flex-1"><HeaderTitle>{account?gui.accounts_edit:gui.agent_account_add}</HeaderTitle></div>
   <PopupButton look="glass" label={gui.agent_credential_home} value={home} onPick={setHome} disabled={busy||locked} mark={{'data-account-home':true}}
    choices={machines.map(device=>({value:device.id,label:device.name,preview:<MachineFace face={device.face} system={device.vitals?.vitals.system??null} size="tab"/>}))}/>
 </div></SideSeat>;
 if(inline)return <InlineTask data-quota-register-page className="px-group pt-in pb-nav-room" header={({busy})=>header(busy)}>{content}</InlineTask>;
 return <Dialog open={open} onOpenChange={onOpenChange}><TaskOverlay purpose="edit" scrollable data-quota-dialog><DialogHeader><DialogTitle>{gui.agent_account_add}</DialogTitle></DialogHeader>{content}</TaskOverlay></Dialog>;
}
