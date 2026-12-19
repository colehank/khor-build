/**
 * **The lower half of an account's detail: what it spent in tokens.**
 *
 * The upper half is the dial and the bars — money, or a share of a
 * window. This half is the same account cut a different way, and it is
 * split into two zones for the same reason `MachineCard`'s `Busy` is:
 * **the trend zone answers 「when」 and the stats zone answers 「who and
 * how much」.** Two questions, two pictures, and neither one is asked
 * to do the other's job.
 *
 * # Where the numbers come from, and the one comparison nobody may make
 *
 * Two roads, and which one an account is on is not a detail:
 *
 *   - a subscription uses the owning machine's transcript report. Older
 *     reports contain vendor totals per day without the model breakdown.
 *   - an **API account** is read from the provider
 *     (`AccountReading::model_tokens`) — what they billed.
 *
 * `khor_core::ModelTokenDay`'s head says it outright and it is worth
 * repeating where the drawing happens: **the two are supposed to
 * disagree**, and a check asserting they match would be a check written
 * to go red. A provider bills per request through one key over its own
 * window; a transcript records what an agent wrote on this machine — a
 * different population on a different clock.
 *
 * ⚠️ **The provider road is three roads, and only one of them has ever
 * carried real numbers.** This comment said 「the provider road has
 * never been walked with a real admin key」 until 2026-09-08 — a true
 * sentence written as a universal, and it read as 「nothing here has
 * ever run」, which is false for the one road people actually see:
 *
 *   - **new-api** (`fetch_newapi`) reads `{base}/api/log/token` with
 *     the account's **own** bearer token — `TokenAuthReadOnly`, no
 *     admin anything. It is walked every time somebody opens such an
 *     account, and it is the only one of the three with a test against
 *     a real socket.
 *   - **claude** and **openai** (`claude_model_tokens`,
 *     `openai_model_tokens`) are organisation-level usage reports on an
 *     admin key, and **those** have never been met with a real one; the
 *     shapes come from documentation. `khor_node::accounts` says so at
 *     each of them, precisely — it was this file that over-generalised.
 *
 * # Three faces, and the empty one is never drawn
 *
 * `Busy`'s rule, and it lands harder here. An account that cannot be
 * read draws **no chart** — because an empty chart is not 「no reading」,
 * it is the picture of **an account that spent nothing**, and that is a
 * fact nobody established. There are three states and the sentences say
 * which:
 *
 *   - **still asking** — nothing at all. The first pass over a machine's
 *     transcripts is 18.5 s cold (`khor_node::usage::Meters::tally`),
 *     so this is a state a person really sits in, not a theoretical one.
 *   - **cannot tell** — a sentence in the chart's seat. These
 *     cases include a provider with no token report, an empty window,
 *     or an unavailable source. A days-only report still has a trend.
 *   - **have it** — the two zones.
 */
import { useEffect, useMemo, useRef, useState } from "react";

import type { AccountReading } from "@/gen/bindings/AccountReading";
import type { Usage } from "@/gen/bindings/Usage";
import { cli, gui } from "@/gen/catalog";
import { AxisLabel, PlotSettings } from "@/components/PlotControls";
import { PLOT, dotRadius, dotSpan, everyRowHas, labelSeat, tickFractions, usePlotBox, xTickY } from "@/lib/plot";
import { SectionHead } from "@/components/SectionHead";
import { bandsFor } from "@/lib/model-band";
import { ruler, tickSet, type Ruler } from "@/lib/ruler";
import { SideCut } from "@/components/SideCut";
import { useNarrow } from "@/hooks/use-narrow";
// A token count: K / M / B (UX-50), base 1000.
import { tokens as count } from "@/lib/tokens";
import { cn } from "@/lib/utils";

/** One (day, model) reading, in whichever road's spelling. */
export type UsageRow = {
  /** Civil date `YYYY-MM-DD`, **in the answering machine's zone** — see
      `Usage::today` for why this face must not cut days its own way. */
  day: string;
  /** `null` is 「the source did not record which model」, which is a row
      and not a silence (`UsageModelDay::model`). */
  model: string | null;
  input: number;
  output: number;
  cached_input: number;
  cache_write: number;
};

/**
 * **The four quantities either scatter axis can be, and how each is
 * read off a row and written on a tick.**
 *
 * The same set the table has columns for — `MachineCard`'s `AXES` says
 * why, and the reason carries over word for word: those are the
 * quantities a person is already looking at when they decide they want
 * to see two of them against each other.
 *
 * A tick's precision is decided beside its neighbours by `tickSet`, not
 * here: `tick(v, d)` writes the reading with `d` decimals and `tickSet`
 * picks the fewest that keep every label on the axis apart **and keep a
 * reading above zero from printing as zero**.
 */
const AXES = {
  total: { word: () => gui.usage_axis_total, of: (r: Agg) => total(r), tick: count },
  input: { word: () => gui.usage_axis_input, of: (r: Agg) => r.input, tick: count },
  output: { word: () => gui.usage_axis_output, of: (r: Agg) => r.output, tick: count },
  read: { word: () => gui.usage_axis_read, of: (r: Agg) => r.cached_input, tick: count, cache: true },
  write: { word: () => gui.usage_axis_write, of: (r: Agg) => r.cache_write, tick: count, cache: true },
  rate: { word: () => gui.usage_axis_rate, of: (r: Agg) => r.rate, tick: pct, cache: true },
  reuse: { word: () => gui.usage_axis_reuse, of: (r: Agg) => r.reuse, tick: (v: number, d: number) => `${v.toFixed(d)}×`, cache: true },
  days: { word: () => gui.usage_axis_days, of: (r: Agg) => r.days, tick: (v: number) => String(Math.round(v)) },
} as const;
type AxisKey = keyof typeof AXES;
const AXIS_KEYS = Object.keys(AXES) as AxisKey[];

/**
 * **总量 is all four kinds**: new input, output, cache reads and cache
 * writes (owner, 2026-10-07:「我们的总量也要等于新读入、输出、读缓存、写缓存
 * 四项之和」). One function, so the axis, the columns, the bars, the
 * table and the sum under it cannot add up different things.
 *
 * ⚠️ **Tombstone: it was input plus output until that day**, on the
 * argument `khor_core::Tokens` used to make — that cache reads are most
 * of the sum. They still are, and that is what the four columns beside
 * it are for.
 *
 * Where the source does not report the cache (`cacheKnown` false) the
 * two cache kinds arrive as 0, so the total is what was reported and
 * nothing is invented for the rest.
 */
function total(r: { input: number; output: number; cached_input: number; cache_write: number }): number {
  return r.input + r.output + r.cached_input + r.cache_write;
}

function pct(v: number, d = 1): string {
  return `${(100 * v).toFixed(d)}%`;
}

/** One model over the window — what the table lists and the scatter draws. */
type Agg = {
  model: string | null;
  /** The name as drawn: the vendor prefix is dropped because every row
      on one account carries the same one, and a column of identical
      prefixes is a column of nothing. */
  word: string;
  input: number;
  output: number;
  cached_input: number;
  cache_write: number;
  /** Cache reads as a share of everything that went in. `null` where the
      source does not report the cache — **never 0, which would be the
      claim that nothing was cached** (`ModelTokenDay::cache_split`). */
  rate: number;
  reuse: number;
  /** Days this model actually ran, not days in the window. */
  days: number;
};

/* ⚠️ **Tombstone: the 「首 → 末」 column is gone, 2026-09-08** — the user
   did not want it. **`from` and `to` went with it**, which is the half
   of a removal that gets left behind: they were computed on every row
   of every window and read by nothing else, so keeping them would have
   been a fact this file goes on working out for a reader who no longer
   exists. `live` still decides `days`; only its two ends stopped being
   carried. The word `gui.usage-col-span` went too, and its key has a
   tombstone of its own in `zh.toml`. */

/** How many days back each window reaches; 0 is 「all of them」. */
const WINDOWS = [7, 30, 0] as const;

/**
 * **The days the window covers — calendar days, not 「days that have a
 * row」.**
 *
 * A day nobody spent anything on has no row at all (`UsageDay`'s head
 * says so), so slicing the *rows* would make 「7 天」 mean 「the last
 * seven days that had spend」 — which reads as seven consecutive days
 * and can silently span a month. The axis is therefore built from the
 * calendar and the gaps are drawn as the empty days they are.
 *
 * The end of the axis is the answering machine's own today where it
 * said one (`Usage::today`), falling back to the newest day present.
 * **Not this browser's today**: the rows were cut in the other
 * machine's zone, and a face that used its own would be right about the
 * box it runs on and off by a day about every other one.
 *
 * ⚠️ **The start is clamped to the first day the source knows about,
 * and that is not the same rule as the gaps.** Inside the record, a day
 * with no row is a day nothing was spent — that is what `UsageDay`
 * promises, and it is drawn as the empty column it is. **Before the
 * record there is no such promise**: a transcript directory only
 * reaches as far back as the files on disk, so 30 天 over ten days of
 * transcripts would draw twenty columns saying 「nothing was spent」
 * about days nobody has any reading for. So a window is 「at most this
 * many days back」 and the axis never starts before the data does.
 */
function dayAxis(rows: UsageRow[], today: string | null, back: number): string[] {
  const seen = [...new Set(rows.map((r) => r.day))].sort();
  if (seen.length === 0) return [];
  const last = today && today > seen[seen.length - 1] ? today : seen[seen.length - 1];
  const wanted = back === 0 ? seen[0] : step(last, -(back - 1));
  const out: string[] = [];
  for (let d = wanted > seen[0] ? wanted : seen[0]; d <= last; d = step(d, 1)) out.push(d);
  return out;
}
/**
 * **Which civil day a bucket's instant belongs to.**
 *
 * One place, because more than one reader turns the same instants into
 * days: this half draws the token rows, and the 額度 card names the day
 * a reading was cut on — off the same `at` from the same pass over the
 * same log.
 *
 * ⚠️ **The money chart that used to share this is gone** (2026-09-10,
 * `QuotaLanding`'s tombstone). What is left of it here is that the two
 * readings still come out of one `/api/log/token` answer, which is why
 * a truncated log is said out loud beside *this* chart now.
 *
 * **An instant does not name a day on its own.** 2026-09-08 00:00 in
 * Asia/Shanghai is 2026-09-07 16:00Z, so the zone that *cut* the bucket
 * has to come with it — `AccountReading::zone`, filled on all three
 * roads (the two vendors answer UTC buckets of their own; new-api's are
 * cut by khor at the reading node's local midnight).
 *
 * ⚠️ **Until 2026-09-09 this read every instant as UTC, and on the
 * new-api road that was a day early — measured on real accounts, seven
 * rows out of seven.** The old spelling read like a decision: a comment
 * here said the boundary 「was cut upstream by whoever billed it」, which
 * is true of the two vendors and false of the road most people are on.
 *
 * `zone` missing is an older peer, and then this falls back to UTC —
 * **which is the old bug, silently, for that one account**. Nothing on
 * the screen says so; `AccountReading::zone` carries when that stops
 * being a transition and becomes a fault.
 */
export function civilDay(at: number, zone: string | null | undefined): string {
  const t = new Date(at * 1000);
  if (!zone) return t.toISOString().slice(0, 10);
  try {
    //   `en-CA` is `YYYY-MM-DD` — the same shape the transcript road's
    //   civil dates already come in, so both roads' days compare as
    //   strings without a second format anywhere.
    return new Intl.DateTimeFormat("en-CA", { timeZone: zone, year: "numeric", month: "2-digit", day: "2-digit" }).format(t);
  } catch {
    //   An unknown zone name is not a reason to draw nothing: fall back
    //   the way a missing one does, and be wrong the same way rather
    //   than in a new one.
    return t.toISOString().slice(0, 10);
  }
}

/** `YYYY-MM-DD` plus `n` days, through UTC so the arithmetic cannot
    inherit this browser's zone — these strings are another machine's
    civil dates and are being counted, not converted. */
function step(day: string, n: number): string {
  const t = Date.parse(`${day}T00:00:00Z`);
  return new Date(t + n * 86_400_000).toISOString().slice(0, 10);
}

/**
 * Every model's totals over `days`.
 *
 * **The window decides which days are summed and nothing else.** The
 * per-(day, model) readings are the ones that came off the wire, so two
 * windows that overlap report the same numbers for the days they share
 * — 「switch the range」 is a question about days, never a recalculation.
 */
function aggregate(rows: UsageRow[], days: string[], cacheKnown: boolean): Agg[] {
  const inWindow = new Set(days);
  const by = new Map<string | null, Agg>();
  const ran = new Map<string | null, string[]>();
  for (const r of rows) {
    if (!inWindow.has(r.day)) continue;
    const got =
      by.get(r.model) ??
      {
        model: r.model,
        word: r.model === null ? cli.usage_model_unnamed : r.model.replace(/^claude-/, ""),
        input: 0,
        output: 0,
        cached_input: 0,
        cache_write: 0,
        rate: 0,
        reuse: 0,
        days: 0,
      };
    got.input += r.input;
    got.output += r.output;
    got.cached_input += r.cached_input;
    got.cache_write += r.cache_write;
    by.set(r.model, got);
    // **A day counts as 「ran」 when something came out of it**, not when
    // a row exists: a row of four zeroes is a day the source mentioned,
    // not a day the model worked. All four kinds, the same `total` the
    // columns stack: a model whose day was only a cache write is in the
    // column, so it has to be in the table under it.
    if (total(r) > 0) {
      const list = ran.get(r.model) ?? [];
      if (!list.includes(r.day)) list.push(r.day);
      ran.set(r.model, list);
    }
  }
  const out: Agg[] = [];
  for (const [model, a] of by) {
    const live = (ran.get(model) ?? []).sort();
    if (live.length === 0) continue;
    const went = a.input + a.cached_input + a.cache_write;
    out.push({
      ...a,
      // `NaN` rather than 0 where the source does not report the cache:
      // it fails every comparison, so a row that reaches for it gets
      // 「—」 wherever it is drawn instead of a zero that reads as a
      // measurement. See `cacheKnown`.
      rate: cacheKnown && went > 0 ? a.cached_input / went : NaN,
      reuse: cacheKnown && a.cache_write > 0 ? a.cached_input / a.cache_write : NaN,
      days: live.length,
    });
  }
  return out.sort((x, y) => total(y) - total(x));
}

/**
 * Where the ticks go on an axis.
 *
 * **A flat axis gets one**, not five. Every reading on it is the same
 * number, so `at` answers the middle for all of them — five ticks would
 * be five identical labels drawn over each other on one line, which
 * reads as a rendering fault rather than as the one thing that axis has
 * to say. `tickSet`'s de-duplication is not the tool for this: it folds
 * only where a formatter's unit ladder makes two readings share a word,
 * and on an axis with decimals two ticks under one label is a broken
 * formatter it is meant to expose rather than hide.
 */
const steps = (r: Ruler): number[] => (r.kind === "flat" ? [0.5] : tickFractions());

const RULER_WORD: Record<Ruler["kind"], () => string> = {
  linear: () => gui.usage_ruler_linear,
  sqrt: () => gui.usage_ruler_sqrt,
  log: () => gui.usage_ruler_log,
  flat: () => gui.usage_ruler_flat,
};

/**
 * The half.
 *
 * `rows === null` is 「still asking」 and draws nothing at all; `why`
 * draws that sentence in the chart's seat. See this file's head for why
 * neither of those may become an empty chart.
 */
export function UsageHalf({
  rows,
  why,
  today,
  cacheKnown,
  source,
  board,
  dailyOnly = false,
}: {
  rows: UsageRow[] | null;
  dailyOnly?: boolean;
  why: string | null;
  today: string | null;
  /** Whether `cached_input` and `cache_write` are figures the source
      **stated**. `false` is not 「zero」 (`ModelTokenDay::cache_split`),
      so the four quantities that rest on them leave the page rather
      than being drawn as nothing. */
  cacheKnown: boolean;
  source: "transcript" | "vendor";
  /** Every model id on the whole 额度 board, every account's: the series
      colours are handed out over it, so one id is one colour on every
      page (UX-53, `lib/model-band`). Absent, this account's own. */
  board?: (string | null)[];
}) {
  // **30D first** (UX-53, the owner 2026-10-08: 「默认 30D，而非现在的全部」).
  const [win, setWin] = useState<number>(30);
  const [view, setView] = useState<"day" | "model">("day");
  /** Which row the scatter last asked for, and how many times it has
      asked — the machine card's shape, and for its reason: pressing the
      same point twice has to be two answers rather than one. **What
      travels is the model's name**, never a row index: the table's
      order changes under the reader's hand. */
  const [hot, setHot] = useState<{ model: string; n: number } | null>(null);
  const [sort, setSort] = useState<{ key: string; dir: 1 | -1 }>({ key: "total", dir: -1 });
  //   **Days across, total up, total as the area** (the user,
  //   2026-09-10). The three it opened on were `write` / `read` /
  //   `total` — two cache quantities, which most providers do not even
  //   report, so the figure a reader met first was often all floor-sized
  //   dots on two empty axes. Days and total are the two every source
  //   fills.
  const [axes, setAxes] = useState<{ x: AxisKey; y: AxisKey; z: AxisKey }>({
    x: "days",
    y: "total",
    z: "total",
  });

  // **Colours are worked out over every model the account has, never
  // over the window's** — see `lib/model-band`. Fed the window's, a
  // model changes colour when somebody presses 7 天.
  const bands = useMemo(() => bandsFor([...new Set((rows ?? []).map((r) => r.model))], board), [rows, board]);
  const days = useMemo(() => dayAxis(rows ?? [], today, win), [rows, today, win]);
  const agg = useMemo(() => aggregate(rows ?? [], days, cacheKnown), [rows, days, cacheKnown]);

  if (why) {
    return (
      // **The sentence sits on the same card the chart would have.**
      // The machine card's refusal keeps its panel and loses only the
      // rows, and the reason carries: a block that changes *shape*
      // when it has nothing to report reads as a block that failed to
      // load, on top of whatever it is actually saying.
      // ⚠️ What does **not** carry is that card's other half — it
      // keeps its column heads because pressing one is the way out of
      // the refusal. Nothing here is a way out, and an empty table
      // head is a control that answers with nothing. **If this half
      // ever grows something to press, that ruling has to be looked at
      // again.**
      // (2026-09-28: the same section the chart would have had — a
      // hairline, its heading row, and the sentence where the figure
      // would be; the card the sentence sat on retired with the boxes.)
      <div data-usage-half data-usage-mute data-usage-source={source} className="flex flex-col border-t pt-row">
        <SectionHead title={gui.usage_title} mark={{ "data-usage-title": "" }} />
        <p className="text-callout text-muted-foreground">{why}</p>
      </div>
    );
  }
  // Still asking. **Nothing**, not a frame with no bars in it.
  if (rows === null) return null;
  // A caller that says 「have it」 with nothing in it is a caller bug,
  // and the answer to a bug is still not an empty chart.
  if (rows.length === 0) return null;

  const shown = AXIS_KEYS.filter((k) => cacheKnown || !("cache" in AXES[k]));

  return (
    <div data-usage-half data-usage-source={source} className="flex flex-col gap-row">
      {/* **Two sections on the board, the machine card's shape**
          (2026-09-28): each a hairline, a small heading row with its
          figure's ••• at the right end (`components/SectionHead`), and
          what it draws. The first one's name is this half's one title,
          「token 用量」 — **measured 2026-09-08**, the subscription's
          detail pane is the account's identity line, the dial with its
          windows, and this; the block above is **money** and this is
          tokens, and without the name the only thing between the two
          quantities would be a rule.
          ⚠️ 墓碑 (2026-09-28): the two zones stood in one
          `components/Panel` (a bordered card on the board) from
          2026-09-08, the machine card's then; that card's boxes went,
          so these did — 「一个产品」 either way. */}
      <>
        <Trend days={days} agg={agg} rows={rows} bands={bands} dailyOnly={dailyOnly} view={dailyOnly ? "day" : view} win={win} onView={setView} onWin={setWin} />
        {/* ⚠️ **The stats zone goes when the window is empty; the trend
            zone stays.** Not because one is above the other:
            **the window picker is the way out of this state and the
            axis pickers are not** — a window with no rows in it draws
            nothing whichever quantity the scatter is set to, while
            changing the window is what makes the rows come back. A
            control may only disappear with its content when it could
            not have changed that content.

            ⚠️ **The picker that is the way out lives in the trend
            zone's settings button, together with 「按天 / 按模型」** —
            two rows, one button, so keeping the whole button is right
            today. **If those two rows are ever split into two buttons,
            this is the line to read**: the window one has to stay and
            the view one does not.

            Before 2026-09-09 this whole half returned `null` here, and
            that had a worse shape than a missing sentence: the picker
            went with it, `win` kept its value, and **the only way back
            was to leave the account and come in again.** */}
        {!dailyOnly && agg.length > 0 && (
        <Stats
          agg={agg}
          days={days}
          bands={bands}
          axes={axes}
          shown={shown}
          cacheKnown={cacheKnown}
          hot={hot}
          sort={sort}
          onAxes={setAxes}
          onHot={(model) => setHot({ model, n: (hot?.n ?? 0) + 1 })}
          onSort={setSort}
        />
        )}
      </>
    </div>
  );
}

/** The machine day strip draws its hairlines at 0.6 in ink; a coloured
    line needs about 1.8× that to read as the same weight
    (`day/day-core.js`). */
const HAIR = 1.1;

/**
 * **趋势 — one stacked column per day.** The column's height is that
 * day's total and the bands inside it are who spent it, so both
 * questions are answered off one shape with nothing to add up by eye.
 *
 * **Columns rather than an area or a line.** A day's usage is a
 * discrete event, and both of those draw a continuous curve between two
 * days that never happened. The area form also loses the total's own
 * shape into its top edge; the line form asks the reader to sum five
 * coloured lines by eye.
 *
 * ⚠️ **This axis is linear and may never be bent.** The bands are
 * summed to make the column, so a square root would draw segments that
 * do not add up to the shape they are inside — it would break the one
 * thing a stack promises. That is why `ruler` is not called here and
 * why the median rule below exists instead: without it 「an ordinary
 * day」 has no position on a chart whose height belongs to the peak.
 */
function Trend({
  dailyOnly,
  days,
  agg,
  rows,
  bands,
  view,
  win,
  onView,
  onWin,
}: {
  dailyOnly: boolean;
  days: string[];
  agg: Agg[];
  rows: UsageRow[];
  bands: Map<string | null, string>;
  view: "day" | "model";
  win: number;
  onView: (v: "day" | "model") => void;
  onWin: (w: number) => void;
}) {
  // **Smallest at the bottom.** The order has to be the same on every
  // column or a model jumps layers and two columns stop comparing, so
  // one rule has to be picked — and the small bands are the ones that
  // need an exact read, since a big one can be estimated off the
  // column's height. Sitting on the zero line gives them a fixed
  // baseline. The legend still runs largest first, like the table.
  const stack = [...agg].reverse();
  const cell = useMemo(() => {
    const m = new Map<string, number>();
    for (const r of rows) m.set(`${r.day}\u0000${r.model}`, (m.get(`${r.day}\u0000${r.model}`) ?? 0) + total(r));
    return m;
  }, [rows]);
  const at = (day: string, model: string | null) => cell.get(`${day}\u0000${model}`) ?? 0;
  const totals = days.map((d) => stack.reduce((a, b) => a + at(d, b.model), 0));
  const peak = Math.max(...totals, 1);
  const live = totals.filter((v) => v > 0).sort((a, b) => a - b);
  const median = live.length > 2 ? live[live.length >> 1] : null;

  // **The same drawing method the scatter uses** (`lib/plot`): one unit
  // is one pixel, and the padding, tick ink and tick words are the
  // machine card's. This chart has no counterpart over there, but it
  // sits beside one that does — two figures on one card drawn to two
  // conventions is the same complaint one screen smaller.
  const { box: canvas, w: W, h: H } = usePlotBox({ w: 900, h: 232 });
  const iw = W - PLOT.padL - PLOT.padR;
  const ih = H - PLOT.padT - PLOT.padB;
  const y = (v: number) => PLOT.padT + ih - (ih * v) / peak;
  const stepW = iw / Math.max(days.length, 1);
  const bw = Math.min(34, Math.max(2, stepW * 0.74));
  const cx = (i: number) => PLOT.padL + stepW * (i + 0.5);
  const busiest = totals.reduce((a, v, i) => (v > totals[a] ? i : a), 0);

  const modelRuler = ruler(agg.map(total));

  return (
    <section data-usage-zone="trend" className="flex flex-col gap-in border-t pt-row">
      {/* **The section's heading row, and the figure's ••• at its right
          end** (2026-09-28, the machine card's shape): 「按天 / 按模型」
          and the window, one button, where a section keeps its control.
          It sat in the figure's top-right corner (`labelSeat`'s
          settings seat) until then. */}
      <SectionHead title={gui.usage_title} mark={{ "data-usage-title": "" }}>
        <PlotSettings
          rows={[
            ...(dailyOnly ? [] : [{
              key: "view",
              word: gui.usage_view_day,
              chosen: view,
              options: [
                { key: "day", word: gui.usage_view_day },
                { key: "model", word: gui.usage_view_model },
              ],
            }]),
            {
              key: "window",
              word: gui.usage_window,
              chosen: String(win),
              // 「全部」 is the catalog's one word for it (`sessions-all`):
              // one text, one key (ux-q3; ⚠️ 墓碑 `usage-window-all`).
              options: WINDOWS.map((w) => ({ key: String(w), word: w === 0 ? gui.sessions_all : gui.usage_window_days(w) })),
            },
          ]}
          onPick={(row, k) => (row === "view" ? onView(k === "model" ? "model" : "day") : onWin(Number(k)))}
        />
      </SectionHead>
      {/* ⚠️ **No control strip** (the heading row above is the
          section's name and one button, the machine card's shape —
          not this). A strip was here until
          2026-09-08: a title beside a row of chips, above the figure.
          The machine card puts every control **on the thing it
          controls** — sorting on the column heads, an axis's quantity
          on that axis — and has no strip at all, so a reader arriving
          from that card met a second idea of 「where the controls are」
          on this screen.
          These two are the figure's x axis: 「按天 / 按模型」 is **what
          that axis is**, and the window is **how far it reaches**. So
          they sit under it — the axis says both words, and one settings
          button changes them, which is the shape the machine card's
          figure wears too (`components/PlotControls`). */}
      {/* **The box the figure is measured into.** Its height is this
          page's own — a stack of ten days needs less air than a scatter
          of labelled models — while everything inside it is
          `lib/plot`'s. */}
      {/* h-52 again (2026-09-28 evening): the head strip went back to 22 when the ••• left it; it was h-58 while the strip was a finger tall
          (`PLOT.padT`, 2026-09-28) and the bars kept their room. */}
      <div ref={canvas} className="relative h-52 w-full">
      {/* **The window has nothing in it, and that is a sentence, not an
          empty chart.** This concerns the selected window, and
          until 2026-09-09 it had no words at all: the half returned
          nothing, which is exactly what 「still asking」 looks like.
          A reading that has arrived and says 「nothing here」 must not
          wear the face of one that has not arrived.

          ⚠️ **No gate reaches this state, and that is a property of the
          fixture, not an oversight I can fix here.** `dayAxis` ends the
          axis at the newest row unless the answering machine names a
          later 「today」 — so on the account road (`today` is `null`
          there) **every window contains the last row** and this face is
          unreachable. It needs a subscription whose machine says a
          today more than a window away from its last row: a fixture
          with that shape would also move 「7 天窗口 7 天」 and the range
          readings next to it, so it is one to build deliberately rather
          than to bolt on. **Until then this is written, not tested.** */}
      {days.length === 0 ? (
        <p data-usage-empty className="flex h-full items-center text-callout text-muted-foreground">
          {gui.usage_window_empty}
        </p>
      ) : view === "day" ? (
        <svg
          data-usage-chart="day"
          // **Printed, and it is not decoration**: the bands add up to
          // the column, so this is the one axis on the page that is not
          // allowed to be anything else, and a gate reads it here.
          data-usage-scale="linear"
          data-usage-peak={peak}
          viewBox={`0 0 ${W} ${H}`}
          width={W}
          height={H}
          className="overflow-visible text-foreground"
        >
          {[0, 1, 2, 3].map((k) => (
            //   Marked the way both scatters mark theirs, so the gate
            //   that holds 「one drawing method」 can read this figure
            //   too — it could not before 2026-09-09, and that is part
            //   of why this one drifted.
            <g key={k} data-usage-tick-y={(peak * k) / 3}>
              <line x1={PLOT.padL} x2={W - PLOT.padR} y1={y((peak * k) / 3)} y2={y((peak * k) / 3)} stroke="currentColor" strokeOpacity={PLOT.frameInk} />
              <text x={PLOT.padL - 6} y={y((peak * k) / 3) + 3} fontSize={PLOT.tick} textAnchor="end" fill="currentColor" fillOpacity={PLOT.tickWordInk}>
                {k === 0 ? "0" : count((peak * k) / 3)}
              </text>
            </g>
          ))}
          {days.map((d, i) => {
            let base = y(0);
            return (
              <g key={d} data-usage-day={d} data-usage-day-total={totals[i]}>
                <title>
                  {dailyOnly ? `${d} · ${count(totals[i])}` : `${d} · ${count(totals[i])}\n` +
                    stack
                      .filter((b) => at(d, b.model) > 0)
                      .map((b) => `  ${b.word} ${count(at(d, b.model))}`)
                      .join("\n")}
                </title>
                {stack.map((b) => {
                  const v = at(d, b.model);
                  if (v === 0) return null;
                  const h = y(0) - y(v);
                  base -= h;
                  return (
                    <rect
                      key={String(b.model)}
                      data-usage-band={b.model ?? ""}
                      data-usage-band-value={v}
                      x={cx(i) - bw / 2}
                      y={base}
                      width={bw}
                      // **A band never rounds to nothing.** A model that
                      // ran is a model that has to be visible: a segment
                      // drawn 0px tall and a model that never ran are
                      // the same screen.
                      height={Math.max(h, 0.6)}
                      fill={bands.get(b.model)}
                      stroke="var(--card)"
                      strokeWidth={bw > 6 ? 0.8 : 0}
                    />
                  );
                })}
              </g>
            );
          })}
          {days.map((d, i) =>
            i % Math.max(1, Math.ceil(days.length / 6)) === 0 || i === days.length - 1 ? (
              <text
                key={d}
                data-usage-tick-x={d}
                x={cx(i)}
                y={xTickY(H)}
                fontSize={PLOT.tick}
                textAnchor="middle"
                fill="currentColor"
                fillOpacity={PLOT.tickWordInk}
              >
                {d.slice(5)}
              </text>
            ) : null,
          )}
          {median !== null && (
            <g data-usage-median={median}>
              {/* **The ink on a halo of the paper** (UX-53, 「中位颜色看不
                  清」): whatever band it crosses, the rule and its word
                  read at ink-on-paper (`--chart-median`). ⚠️ 墓碑:
                  `currentColor` at 0.45, its word at 0.6 — lost on the
                  dark bands. */}
              <line data-usage-median-halo x1={PLOT.padL} x2={W - PLOT.padR} y1={y(median)} y2={y(median)} stroke="var(--card)" strokeWidth={3.5} />
              <line data-usage-median-rule x1={PLOT.padL} x2={W - PLOT.padR} y1={y(median)} y2={y(median)} stroke="var(--chart-median)" strokeWidth={1.4} strokeDasharray="5 3" />
              <text data-usage-median-word x={W - PLOT.padR} y={y(median) - 5} fontSize={PLOT.tick} fontWeight={600} textAnchor="end" fill="var(--chart-median)" stroke="var(--card)" strokeWidth={3} paintOrder="stroke" strokeLinejoin="round">
                {gui.usage_median(count(median))}
              </text>
            </g>
          )}
          {/* The peak day, named — the machine card marks its CPU day
              the same way, and for the same reason: the tallest thing
              on a chart is the one reading people want in words. */}
          {totals[busiest] > 0 && (
            <text
              data-usage-peak-day={days[busiest]}
              x={cx(busiest) + (busiest > days.length * 0.75 ? -4 : 4)}
              y={y(totals[busiest]) - 5}
              // On the type scale's floor, like every tick word here
              // (`PLOT.tick`, caption 11) — it drew at 8.5, under it
              // (2026-09-28, `check-face` 8a ⓪).
              fontSize={PLOT.tick}
              fontWeight={600}
              textAnchor={busiest > days.length * 0.75 ? "end" : "start"}
              fill="currentColor"
            >
              {`${days[busiest].slice(5)} · ${count(totals[busiest])}`}
            </text>
          )}
        </svg>
      ) : (
        <svg
          data-usage-chart="model"
          data-usage-scale={modelRuler.kind}
          viewBox={`0 0 ${W} ${H}`}
          width={W}
          height={H}
          className="overflow-visible text-foreground"
        >
          {tickSet(modelRuler, { tick: count }, steps(modelRuler)).map(({ v, label }) => (
            <g key={v}>
              <line x1={PLOT.padL} x2={W - PLOT.padR} y1={PLOT.padT + ih - ih * modelRuler.at(v)} y2={PLOT.padT + ih - ih * modelRuler.at(v)} stroke="currentColor" strokeOpacity={PLOT.frameInk} />
              <text x={PLOT.padL - 6} y={PLOT.padT + ih - ih * modelRuler.at(v) + 3} fontSize={PLOT.tick} textAnchor="end" fill="currentColor" fillOpacity={PLOT.tickWordInk}>
                {label}
              </text>
            </g>
          ))}
          {agg.map((r, k) => {
            const step2 = iw / agg.length;
            const bx = PLOT.padL + step2 * (k + 0.5);
            const v = total(r);
            const top = PLOT.padT + ih - ih * modelRuler.at(v);
            return (
              <g key={String(r.model)} data-usage-bar={r.model ?? ""} data-usage-bar-value={v}>
                <rect x={bx - Math.min(46, step2 * 0.62) / 2} y={top} width={Math.min(46, step2 * 0.62)} height={Math.max(PLOT.padT + ih - top, 0)} fill={bands.get(r.model)} rx={2} />
                <text x={bx} y={PLOT.padT + ih + 12} fontSize={PLOT.tick} textAnchor="middle" fill="currentColor" fillOpacity={0.6}>
                  {r.word.length > 13 ? `${r.word.slice(0, 12)}…` : r.word}
                </text>
                <text x={bx} y={top - 4} fontSize={PLOT.tick} fontWeight={600} textAnchor="middle" fill="currentColor">
                  {count(v)}
                </text>
              </g>
            );
          })}
          {/* **A bent axis that does not say so is a chart that lies
              quietly.** The day view has no such line because it cannot
              bend; this one can, so it says which ruler it is on. */}
          <text x={W - PLOT.padR} y={H - 2} fontSize={PLOT.tick} fontWeight={600} textAnchor="end" fill="currentColor" fillOpacity={PLOT.tickWordInk}>
            {RULER_WORD[modelRuler.kind]()}
          </text>
        </svg>
      )}
      {/* **The x axis says what it is; one button changes it**
          (2026-09-08:「都做成一个小的设置按钮,点击后进行选择」). The two
          words were controls until that day — press 「按天」 and the
          candidates replaced it in place. What the axis keeps is the
          half of the 2026-09-05 ruling that still holds: **an axis
          carries one word, and it is the right one.**

          ⚠️ **And since 2026-09-09 they sit in the figure's own seats,
          not in a row under it** (the user:「为什么机器和余量页三个点
          的位置还不一样」). They were outside because they could not
          fit inside: this chart wrote its day labels at `H - 6`, 14px
          lower than either scatter, straight through the strip
          `labelSeat("x")` reserves. **The fix was to make the two
          figures agree about where a tick's word goes** (`xTickY`),
          which freed the same strip here — not to invent a second
          place for these controls.

          The label goes in the **x** seat because that is what it
          names: 「按天 / 按模型」 is what this axis *is*, and the window
          is how far it reaches. There is no y label — this axis is a
          count, and a word saying so would be a word saying nothing. */}
      <span className="pointer-events-none absolute inset-0">
        <span className="pointer-events-auto absolute" style={labelSeat("x")}>
          <AxisLabel
            which="view"
            word={view === "model" ? gui.usage_view_model : gui.usage_view_day}
            rulerWord={win === 0 ? gui.sessions_all : gui.usage_window_days(win)}
          />
        </span>
      </span>
      </div>
      {/* **The legend sits under the drawing, not over it** (2026-09-08,
          the user: 「模型 legend 写在柱状图的下方」). It is the same list
          the table is, in the same order, so a colour looked up in one
          place means the same in the other — and under the figure it is
          read *after* the shape rather than as a preamble to it.
          **Below the axis row on purpose**: that row is the x axis, and
          an axis belongs against the drawing it measures.

          ⚠️ **Tombstone: the sentence 「柱高是当天的输入加输出,柱里的
          分段是各个模型」 was here and is gone** (2026-09-08, the user
          did not want it). Its key went with it — see `zh.toml`. */}
      {dailyOnly ? <>
        <p data-usage-daily-only className="text-callout text-muted-foreground">{gui.usage_no_models}</p>
        {agg[0] && <dl className="grid grid-cols-2 gap-in text-callout">
          {[AXES.input, AXES.output, AXES.read, AXES.write].map(axis => (
            <div key={axis.word()} className="flex flex-wrap justify-between gap-in">
              <dt className="text-muted-foreground">{axis.word()}</dt>
              <dd className="tabular-nums">{axis.tick(axis.of(agg[0]))}</dd>
            </div>
          ))}
        </dl>}
      </> : <ul data-usage-key className="flex flex-wrap gap-x-3 gap-y-0.5 text-callout text-muted-foreground">
        {/* **A square swatch, with no corner of its own.** It carried
            an arbitrary 2px corner until 2026-09-08, and the type gate
            was red on it for as long (it reads that class as a radius
            literal — including one written inside a comment, which is
            why this sentence spells the number out instead):
            `tokens.css` owns every radius, and the ladder's smallest
            rung is 6px — on an 8px chip that is a
            circle, which is a different mark, not a softer one. So it
            wears none: the swatch is the colour, and a colour does not
            need a corner. */}
        {agg.map((r) => (
          <li key={String(r.model)} data-usage-key-model={r.model ?? ""} className="flex items-center gap-1.5">
            <i className="size-2" style={{ background: bands.get(r.model) }} />
            {r.word}
          </li>
        ))}
      </ul>}
    </section>
  );
}

/* ⚠️ **Tombstone: `Chip` was here until 2026-09-08, and with it the two
   control strips it filled.** It was a capsule — `rounded-full`, a
   shape nothing else in this app wears — and the machine card's own
   `PlotControls` head says why that is the wrong thing to be first at: a
   bordered capsule says 「button」 louder than anything else on the
   surface, and this card had no such box before.
   The controls did not go, they moved onto the things they control. */

/* ⚠️ **Tombstone: `R_MIN` 5 / `R_MAX` 19 were constants here until
   2026-09-08.** They were fine for ten models and would have tiled the
   machine card's two hundred processes — the same range cannot serve
   both figures, and 「the same drawing method」 has to mean one rule
   rather than one number. `lib/plot`'s `dotSpan` is that rule: the
   range is a function of how many points there are and how much room
   they have. **`radius()` went with them** — the square root that made
   the area carry the value is `lib/plot`'s `dotRadius`, and its head
   still says why a radius read straight off the number makes a 4×
   value look 16× big. */

/**
 * **统计 — who and how much.** A scatter over the same rows the table
 * lists, and pressing either one lights the other: the machine card's
 * pairing, for the machine card's reason — a point that cannot be
 * named is a dot, and a row that cannot be placed is a number.
 */
function Stats({
  agg,
  days,
  bands,
  axes,
  shown,
  cacheKnown,
  hot,
  sort,
  onAxes,
  onHot,
  onSort,
}: {
  agg: Agg[];
  days: string[];
  bands: Map<string | null, string>;
  axes: { x: AxisKey; y: AxisKey; z: AxisKey };
  shown: AxisKey[];
  cacheKnown: boolean;
  /** The row a point asked for, with a counter so the same point
      pressed twice is two answers. */
  hot: { model: string; n: number } | null;
  sort: { key: string; dir: 1 | -1 };
  onAxes: (a: { x: AxisKey; y: AxisKey; z: AxisKey }) => void;
  /** **One way only: a point asks for a row.** The table does not ask
      for a point back — see the effect below for what this is and is
      not. */
  onHot: (model: string) => void;
  onSort: (s: { key: string; dir: 1 | -1 }) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  // **Locate, not select** — the machine card's gesture, copied whole
  // because half of it is a different gesture. Three parts:
  //
  //   - the row is **brought into view**, stopping below the head
  //     rather than under it (a sticky head would otherwise hide the
  //     row that was just asked for);
  //   - it is marked for **a moment** and the mark clears itself. A
  //     highlight that stays is a selection, and a selection is a state
  //     the reader then has to undo;
  //   - **reduced motion keeps the mark and drops the fade**, holding
  //     it longer instead. What that setting asks to remove is the
  //     movement, not the answer.
  //
  // ⚠️ This half had the other gesture until 2026-09-08: pressing a
  // point *or* a row toggled a lasting tint. Two directions and a
  // sticky state, against the machine card's one direction and a
  // flash — the same table, two ideas of what pressing it means.
  useEffect(() => {
    if (!hot) return;
    const b = box.current;
    const row = b?.querySelector(`[data-usage-row="${CSS.escape(hot.model)}"]`);
    if (!b || !row) return;
    const head = b.querySelector("thead");
    const sticky = head && getComputedStyle(head).position === "sticky" ? head.getBoundingClientRect().height : 0;
    // The nearest thing that actually scrolls — on the wide face that
    // is the detail column, not this block.
    let port: HTMLElement | null = b;
    while (port && port.scrollHeight <= port.clientHeight) port = port.parentElement;
    if (port) port.scrollTop += row.getBoundingClientRect().top - port.getBoundingClientRect().top - sticky - 4;
    row.setAttribute("data-hot", "");
    const still = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    const t = window.setTimeout(() => row.removeAttribute("data-hot"), still ? 2400 : 1200);
    return () => {
      window.clearTimeout(t);
      row.removeAttribute("data-hot");
    };
  }, [hot]);
  // An axis the source cannot answer is not offered; if the stored
  // choice was one of those, it falls back to a quantity every source
  // has rather than drawing an axis with no readings on it.
  const ax = AXES[shown.includes(axes.x) ? axes.x : "total"];
  const ay = AXES[shown.includes(axes.y) ? axes.y : "output"];
  const az = AXES[shown.includes(axes.z) ? axes.z : "total"];
  const pts = agg
    .map((r) => ({ r, x: ax.of(r), y: ay.of(r), z: az.of(r) }))
    .filter((p) => Number.isFinite(p.x) && Number.isFinite(p.y));
  const off = agg.length - pts.length;
  const rx = ruler(pts.map((p) => p.x));
  const ry = ruler(pts.map((p) => p.y));
  const zmax = Math.max(...pts.map((p) => (Number.isFinite(p.z) ? p.z : 0)), 0);
  // **One unit is one pixel here too, since 2026-09-08.** This figure
  // was drawn into a scaled `viewBox`, which is why its axis labels sat
  // at `6.59%` and `2.05%` — a pixel offset divided by a viewBox width,
  // because on a scaling canvas a pixel means nothing. The geometry is
  // `lib/plot`'s now, and it is the machine card's.
  const { box: canvas, w: W, h: H } = usePlotBox({ w: 900, h: 280 });
  const iw = W - PLOT.padL - PLOT.padR - 2 * PLOT.inset;
  const ih = H - PLOT.padT - PLOT.padB - 2 * PLOT.inset;
  const span = dotSpan(pts.length, W - PLOT.padL - PLOT.padR, H - PLOT.padT - PLOT.padB);
  // **Which quantities may be an area here** — the same data-driven
  // rule the machine card uses. On this page every quantity a source
  // reports is reported for every model, so this usually equals
  // `shown`; when it does not (a model with no input has no cache rate)
  // the offer shrinks rather than a dot landing on the floor for a
  // reading nobody took.
  //
  // ⚠️ **This call has no gate of its own, and that was measured, not
  // assumed** (2026-09-08): tearing `everyRowHas` open reddens the
  // machine card twice and this half not at all, because the browser
  // gate's fixture gives every model every figure, so `areaKeys` there
  // is always `shown`. The rule is guarded over there (显存 is on 2 of
  // 23 rows); what is unguarded is that **this** page still asks it.
  // To give it an arm the fixture needs a model with no input tokens —
  // the one shape that makes a cache rate unreadable on a page whose
  // source does report the cache.
  const areaKeys = everyRowHas(shown, agg, (k, r) => AXES[k].of(r));
  const X = (v: number) => PLOT.padL + PLOT.inset + iw * rx.at(v);
  const Y = (v: number) => H - PLOT.padB - PLOT.inset - ih * ry.at(v);

  const cols: { key: string; word: string; of?: (r: Agg) => number; text?: (r: Agg) => string }[] = [
    { key: "model", word: gui.accounts_models, text: (r) => r.word },
    { key: "input", word: gui.usage_axis_input, of: (r) => r.input },
    { key: "output", word: gui.usage_axis_output, of: (r) => r.output },
    { key: "total", word: gui.usage_axis_total, of: total },
    ...(cacheKnown
      ? [
          { key: "read", word: gui.usage_axis_read, of: (r: Agg) => r.cached_input },
          { key: "write", word: gui.usage_axis_write, of: (r: Agg) => r.cache_write },
          { key: "rate", word: gui.usage_axis_rate, of: (r: Agg) => r.rate },
          { key: "reuse", word: gui.usage_axis_reuse, of: (r: Agg) => r.reuse },
        ]
      : []),
    { key: "days", word: gui.usage_axis_days, of: (r) => r.days },
  ];
  // **A phone draws three columns, whole** (UX-53: the table was cut at
  // the right edge and the names broke over three lines): the model, its
  // total and its days; the rest is the wide face's, and the sort still
  // answers to whichever column was pressed there.
  const narrow = useNarrow();
  const drawn = narrow ? cols.filter((c) => PHONE_COLS.includes(c.key)) : cols;
  const listed = [...agg].sort((a, b) => {
    const c = cols.find((x) => x.key === sort.key);
    if (!c) return 0;
    if (c.of) {
      const [p, q] = [c.of(a), c.of(b)];
      // A row that has no reading on this column sorts to the bottom
      // whichever way the column is pointed — 「did not say」 is not a
      // small number.
      if (!Number.isFinite(p) || !Number.isFinite(q)) return Number.isFinite(p) ? -1 : Number.isFinite(q) ? 1 : 0;
      return (p - q) * sort.dir;
    }
    return (c.text?.(a) ?? "").localeCompare(c.text?.(b) ?? "") * sort.dir;
  });

  const sum = agg.reduce(
    (a, r) => ({
      input: a.input + r.input,
      output: a.output + r.output,
      cached_input: a.cached_input + r.cached_input,
      cache_write: a.cache_write + r.cache_write,
    }),
    { input: 0, output: 0, cached_input: 0, cache_write: 0 },
  );

  // The y ticks' gutter is taken before any name is seated: a name at
  // the floor's size set over 「78」 in the gutter reads as neither
  // (2026-09-28 — at 8.5 the overlap was small enough to go unseen).
  const taken: { x0: number; y0: number; x1: number; y1: number }[] = [
    { x0: 0, y0: 0, x1: PLOT.padL - 2, y1: H },
  ];

  return (
    <section
      data-usage-zone="stats"
      ref={box}
      // **A section boundary since 2026-09-28**: one hairline, the
      // board's section rhythm (the half's `gap-row` above it,
      // `pt-row` under it — the machine card's processes section), and
      // a heading row. It was the seam through one card, `--gap-group`
      // either side, while the two zones stood in one `Panel`.
      data-usage-seam
      className="flex flex-col gap-in border-t pt-row"
    >
      {/* The section's heading row: its name (the models this lists)
          and the figure's ••• at the right end — three rows, X, Y and
          the dot's area. **The area row offers what every model
          reports** (`areaKeys`): a point must exist to carry X and Y,
          so a missing reading has nowhere to go but the floor — where
          it would read as 「the smallest」. The machine card's rule. */}
      <SectionHead title={gui.accounts_models}>
        <PlotSettings
          rows={[
            { key: "x", word: "X", chosen: axes.x, options: shown.map((k) => ({ key: k, word: AXES[k].word() })) },
            { key: "y", word: "Y", chosen: axes.y, options: shown.map((k) => ({ key: k, word: AXES[k].word() })) },
            { key: "z", word: gui.usage_pick_area, chosen: axes.z, options: areaKeys.map((k) => ({ key: k, word: AXES[k].word() })) },
          ]}
          onPick={(row, k) => onAxes({ ...axes, [row]: k as AxisKey })}
        />
      </SectionHead>
      {/* ⚠️ **No row of `<select>`s.** It was here
          until 2026-09-08. The four native selects were 23px tall —
          half the finger floor — and they sat in a strip above the
          figure, so 「change what this axis shows」 was a different act
          here from what it is on the machine card, where the axis's own
          word is the control.
          The window this covers moved with them: it is printed at the
          figure's foot, where it is a fact about the drawing rather
          than a title over it. */}
      {/* h-64 again (2026-09-28 evening): the head strip went back to 22 when the ••• left it; it was h-70 while the strip was a finger tall
          (`PLOT.padT`, 2026-09-28) and the scatter kept its area. */}
      <div ref={canvas} className="relative h-64 w-full">
        {/* **The two quantities, each printed on its own axis** —
            `components/PlotControls`, the machine card's own. They are
            words now, not controls: what changes them is the settings
            button below. Tucked into the two corners a scatter is least
            likely to put a point, which is also where the ruler words
            already were. */}
        <span className="pointer-events-none absolute inset-0">
          <span className="pointer-events-auto absolute" style={labelSeat("y")}>
            <AxisLabel which="y" word={AXES[axes.y].word()} rulerWord={RULER_WORD[ry.kind]()} />
          </span>
          <span className="pointer-events-auto absolute" style={labelSeat("x")}>
            <AxisLabel which="x" word={AXES[axes.x].word()} rulerWord={RULER_WORD[rx.kind]()} />
          </span>
        </span>
      <svg
        data-usage-scatter
        data-usage-ruler-x={rx.kind}
        data-usage-ruler-y={ry.kind}
        data-usage-scatter-off={off}
        viewBox={`0 0 ${W} ${H}`}
        width={W}
        height={H}
        className="overflow-visible text-foreground"
      >
        {tickSet(ry, ay, steps(ry)).map(({ v, label }) => (
          <g key={`y${v}`} data-usage-tick-y={v}>
            <line x1={PLOT.padL} x2={W - PLOT.padR} y1={Y(v)} y2={Y(v)} stroke="currentColor" strokeOpacity={PLOT.frameInk} />
            <text x={PLOT.padL - 6} y={Y(v) + 3} fontSize={PLOT.tick} textAnchor="end" fill="currentColor" fillOpacity={PLOT.tickWordInk}>
              {label}
            </text>
          </g>
        ))}
        {tickSet(rx, ax, steps(rx)).map(({ v, label }) => (
          <g key={`x${v}`} data-usage-tick-x={v}>
            <text x={X(v)} y={xTickY(H)} fontSize={PLOT.tick} textAnchor="middle" fill="currentColor" fillOpacity={PLOT.tickWordInk}>
              {label}
            </text>
          </g>
        ))}
        {/* Biggest first, so a small point lands on top of a big one and
            never under it. */}
        {[...pts]
          .sort((a, b) => (Number.isFinite(b.z) ? b.z : 0) - (Number.isFinite(a.z) ? a.z : 0))
          .map((p) => {
            const on = hot?.model === (p.r.model ?? "");
            const r = dotRadius(Number.isFinite(p.z) ? p.z : 0, zmax, span);
            const berthed = berth(X(p.x), Y(p.y), r, labelWidth(p.r.word), taken, W, H - 16);
            return (
              // **It says it is a target**, the way the machine card's
              // points do: a role and a name, so a reader who cannot
              // see the drawing is offered the same act.
              //
              // **And it is a finger wide, where the machine card
              // waives that.** Its waiver is 「two hundred 44px points
              // would tile the drawing and leave nothing to read」 —
              // true there, and not true here: this picture has one dot
              // per model, ten at the outside. So instead of a waiver
              // there is a transparent circle at the floor (20 viewBox
              // units ≈ 22px of radius at the width this is drawn at),
              // the same trick under the machine card's own dots, sized
              // for a table that is small enough to afford it.
              <g
                key={keyOf(p.r)}
                data-usage-point={p.r.model ?? ""}
                data-usage-point-r={r}
                role="button"
                aria-label={p.r.word}
                onClick={() => onHot(p.r.model ?? "")}
              >
                <title>{`${p.r.word}\n  ${ax.word()} ${ax.tick(p.x, 1)}\n  ${ay.word()} ${ay.tick(p.y, 1)}`}</title>
                <circle cx={X(p.x)} cy={Y(p.y)} r={Math.max(r, 20)} fill="transparent" />
                <circle cx={X(p.x)} cy={Y(p.y)} r={r} fill={bands.get(p.r.model)} stroke="var(--card)" strokeWidth={on ? 2 : HAIR + 0.3} opacity={on ? 1 : 0.92} />
                {berthed && (
                  <text
                    x={berthed.x}
                    y={berthed.y}
                    // The floor, not under it (it was 8.5; `check-face`
                    // 8a ⓪). A crowded corner drops names — `berth`
                    // returns nothing — and the point keeps its `title`.
                    fontSize={PLOT.tick}
                    fontWeight={600}
                    textAnchor={berthed.anchor}
                    fill="currentColor"
                    fillOpacity={on ? 1 : 0.75}
                    paintOrder="stroke"
                    stroke="var(--card)"
                    strokeWidth={2.5}
                    strokeLinejoin="round"
                  >
                    {p.r.word}
                  </text>
                )}
              </g>
            );
          })}
      </svg>
      </div>
      {/* **The figure's foot: what the dot's area means, in words.**
          ⚠️ **It was the control until 2026-09-08** — the word itself
          opened a list. Switching lives in the settings button on the
          figure now, so this is a sentence again, the same kind the
          machine card's foot says about its halo (`top-plot-halo`).
          The window sits here too: it is a fact about what was drawn,
          not a title over it. */}
      <div className="flex flex-wrap items-baseline justify-between gap-x-row text-callout text-muted-foreground">
        {/* ⚠️ **The facts about the window on the left, the sentence
            about the drawing on the right** — the machine card's foot
            reads that way round (`off` first, then what the dot's size
            means), and until 2026-09-09 this one read the other way.
            One sentence, one key, and now one side. */}
        <span className="flex items-baseline gap-x-row">
          {/* **How many models are not on the picture, said out loud.**
              A model with no reading on one of these two axes is not
              drawn at zero — that would turn 「not read」 into 「the
              smallest」 — so it is left off, and how many were left off
              has to be said. `top-plot-off` is the same sentence about
              the same silence. */}
          {off > 0 && <span data-usage-off={off}>{gui.usage_scatter_off(off)}</span>}
          {/* **Why four columns are missing, said out loud** (2026-09-09).
              `cache_split: false` takes 读缓存 / 写缓存 / 缓存占比 /
              缓存复用 out of the table and out of both pickers — and
              until this line the reader saw them gone and had nothing
              to tell 「this provider does not report it」 from 「khor did
              not manage to read it」. **One of those is a fact and the
              other is a fault.**
              Same subject as `usage-no-report` and therefore the same
              word for it: 「这家」. */}
          {!cacheKnown && <span data-usage-no-cache>{gui.usage_no_cache}</span>}
          <span data-usage-range>
            {days.length > 0 ? gui.usage_range(days[0], days[days.length - 1], days.length) : ""}
          </span>
        </span>
        {/* ⚠️ **Tombstone: 「面积 = X」 left both figures on 2026-09-10**
            (「所有散点,无论机器还是api,都不要有下面的面积注释」). The
            quantity is still named — it is a row in the settings panel,
            beside X and Y — so what went is a sentence repeating on
            screen what a press already says. It was on both figures
            from one key, and it leaves both the same way. */}
      </div>
      {/* **Nine columns and a phone shows three.** The other six used to
          be simply absent — no mark, no sentence — so 「there is more
          over there」 and 「this is all there is」 looked identical, the
          same pair `usage-no-cache` exists one line above to keep apart.
          `SideCut` draws a veil at whichever edge is actually cut, and
          only while it is (用户 2026-09-10 选「丁」: 一个字都不写). */}
      <SideCut>
        <table className="w-full border-collapse text-callout tabular-nums">
          <thead>
            {/* **The rule goes under the row, not under each cell** —
                the machine card draws it that way, and the difference
                is not cosmetic: a border on every `<th>` is a border
                that a column with no head, or a head that ever spans
                two columns, breaks. */}
            <tr className="border-b">
              {drawn.map((c) => (
                // **`aria-sort` on every head, `none` where it is not the
                // one in use.** Only marking the active column says
                // 「this column is sorted」 and leaves 「those columns
                // can be sorted」 unsaid — the machine card's heads all
                // carry it, which is what makes the row of them read as
                // a row of controls.
                //
                // **And the head is a finger tall.** It was 23.3px
                // (measured 2026-09-08), a press target at half the
                // floor, and the walk that asserts that floor never
                // reaches this surface — see the gate's 額度 stop.
                <th
                  key={c.key}
                  data-usage-col={c.key}
                  aria-sort={sort.key === c.key ? (sort.dir < 0 ? "descending" : "ascending") : "none"}
                  //   ⚠️ **Four differences from the machine card's head
                  //   were measured on 2026-09-09 and all four are
                  //   gone here**: the ink (0.62 against that card's
                  //   0.94), the button's own padding (4 against 0),
                  //   the cell's right padding (0 against 8) and
                  //   **which element carries the rule** — this drew it
                  //   on the cell, that card draws it above the cells.
                  //   None of them is a design of its own; they are one
                  //   row of controls drawn twice.
                  className={cn(
                    "whitespace-nowrap p-0 pr-in font-title text-foreground",
                    narrow && c.key === "model" && "w-full",
                    sort.key !== c.key && "font-title",
                  )}
                >
                  {/* **The press is on a `<button>`, not on the cell** —
                      the machine card's heads are built the same way,
                      and it is not decoration: a handler on a bare
                      `<th>` is a control only a pointer can find, which
                      is the thing section 4 of the gate is about. It
                      also carries the finger floor, which the cell
                      cannot. */}
                  <button
                    type="button"
                    onClick={() => onSort(sort.key === c.key ? { key: c.key, dir: (-sort.dir) as 1 | -1 } : { key: c.key, dir: c.key === "model" ? 1 : -1 })}
                    // The floor on **both** axes, which is the machine
                    // card's own head verbatim: a head 44 tall and 34
                    // wide is a target you miss sideways, and 「输入」
                    // measured 34 on the narrow face. `min-w-touch` is
                    // what the narrow columns grow to; `w-full` spreads
                    // the press over the whole head rather than the
                    // word.
                    className={cn(
                      "inline-flex min-h-touch w-full min-w-touch items-center",
                      c.key === "model" ? "justify-start" : "justify-end",
                    )}
                  >
                    {c.word}
                    {sort.key === c.key ? (sort.dir < 0 ? " ↓" : " ↑") : ""}
                  </button>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {listed.map((r) => (
              // **Not pressable.** The row is where an answer lands, not
              // a control — pressing it used to toggle a lasting tint,
              // which made the same table mean 「select」 here and
              // 「locate」 on the machine card. The mark it wears now is
              // put on by the effect above and takes itself off.
              <tr key={keyOf(r)} data-usage-row={r.model ?? ""} className="border-b">
                {drawn.map((c) => (
                  <td
                    key={c.key}
                    data-usage-cell={c.key}
                    title={narrow && c.key === "model" ? r.word : undefined}
                    className={cn(
                      "px-1 py-1",
                      c.key === "model" ? "text-left" : "whitespace-nowrap text-right",
                      // One line, cut at its end: the cell takes what the
                      // two numbers leave (`max-w-0` lets it shrink).
                      c.key === "model" && (narrow ? "w-full max-w-0 truncate" : "whitespace-nowrap"),
                    )}
                  >
                    {/* `align-middle`, not a one-pixel nudge: `check-px` reads a
                        literal in a class as a second source of truth, and
                        `npm run test` was red on it from 30f6a88 (12:49) to
                        the fix. A stock alignment word is the same idea
                        without a number nobody owns. */}
                    {c.key === "model" && <i className="mr-1.5 inline-block size-2 align-middle" style={{ background: bands.get(r.model) }} />}
                    {/* **「—」, never 0.** A source that does not report
                        the cache has not reported nought of it. */}
                    {c.text ? c.text(r) : cell(c.key, c.of!(r))}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </SideCut>
      <dl data-usage-sums className="grid grid-cols-2 gap-x-row gap-y-in border-t pt-in sm:grid-cols-4">
        {[
          [count(total(sum)), gui.usage_axis_total],
          [cacheKnown ? pct(sum.cached_input / Math.max(sum.input + sum.cached_input + sum.cache_write, 1)) : "—", gui.usage_axis_rate],
          [String(agg.length), gui.accounts_models],
          [String(days.length), gui.usage_sum_days],
        ].map(([v, w]) => (
          <div key={w}>
            <dd className="font-title text-body">{v}</dd>
            <dt className="text-callout text-muted-foreground">{w}</dt>
          </div>
        ))}
      </dl>
    </section>
  );
}

/** The columns a phone draws (`Stats`). */
const PHONE_COLS = ["model", "total", "days"];

/** The unnamed row has no name to key on, and `""` would collide with a
    model actually called that.
 *
 * ⚠️ **`\u0000`, the escape — never the byte itself.** These three
 * separators were literal NUL bytes in this file until 2026-09-08, and
 * the runtime could not tell the difference. **Everything else could**:
 * `file` calls a source file with a NUL in it `data`, and a `grep`
 * running with `-I` skips binary files — so every search of this file
 * came back **empty and said nothing about why**. It was found by a
 * disagreement between `git grep` (which read the blob) and `grep`
 * (which skipped the file), after two earlier runs where `grep -c ""`
 * returned nothing at all and that was shrugged off.
 *
 * The same rule holds for `cell`'s composite key below. A separator
 * that cannot occur in a model's name is the right idea; writing it as
 * a byte instead of an escape is what made this file unsearchable. */
const keyOf = (r: Agg) => r.model ?? "\u0000unnamed";
const cell = (key: string, v: number) =>
  !Number.isFinite(v) ? "—" : key === "rate" ? pct(v) : key === "reuse" ? `${v.toFixed(1)}×` : key === "days" ? String(v) : count(v);

/**
 * How wide a model's name draws at the label size, near enough to seat
 * it: a Latin letter is about 0.62 of the size at the labels' weight, a
 * CJK character a whole one (「未记录模型」 was measured as five Latin
 * letters and overlapped its neighbour).
 */
function labelWidth(word: string): number {
  let em = 0;
  for (const ch of word) em += (ch.codePointAt(0) ?? 0) >= 0x2e80 ? 1 : 0.62;
  return em * PLOT.tick + 2;
}

/**
 * A label goes to the first of four berths that does not overlap one
 * already placed. Ten-odd models is few enough that this always
 * settles; **with many more the right answer is fewer labels, not
 * smaller type**, so this returns nothing rather than shrinking.
 *
 * The offsets are fractions of the label size (`PLOT.tick`), so the
 * boxes are the words' own: a baseline 0.4 of the size below the
 * point's centre sits the word's middle on it; a box runs from 0.9 of
 * the size above the baseline to a quarter below it.
 */
function berth(
  cx: number,
  cy: number,
  r: number,
  w: number,
  taken: { x0: number; y0: number; x1: number; y1: number }[],
  W2: number,
  H2: number,
): { x: number; y: number; anchor: "middle" | "start" | "end" } | null {
  const size = PLOT.tick;
  const tries: [number, number, "middle" | "start" | "end"][] = [
    [cx, cy - r - 6, "middle"],
    [cx + r + 5, cy + size * 0.4, "start"],
    [cx - r - 5, cy + size * 0.4, "end"],
    [cx, cy + r + size * 1.3, "middle"],
  ];
  for (const [x, y, anchor] of tries) {
    const x0 = anchor === "middle" ? x - w / 2 : anchor === "end" ? x - w : x;
    const box = { x0, y0: y - size * 0.9, x1: x0 + w, y1: y + size * 0.25 };
    if (box.x0 < 2 || box.x1 > W2 - 2 || box.y0 < 2 || box.y1 > H2 - 2) continue;
    if (taken.some((t) => !(box.x1 < t.x0 || box.x0 > t.x1 || box.y1 < t.y0 || box.y0 > t.y1))) continue;
    taken.push(box);
    return { x, y, anchor };
  }
  return null;
}

/**
 * **The subscription road**: this machine's own transcripts, cut to one
 * vendor.
 *
 * The three answers this can give are the three faces, and telling them
 * apart is the whole job — `Usage`'s own head is explicit that an empty
 * `models` beside a non-empty `days` is 「the answering khor cannot cut
 * it that way」 and **is distinguishable from having spent nothing**,
 * which empties both.
 *
 * ⚠️ **A transcript is a fact about a machine, not about an account.**
 * `khor_node::usage` knows what the claude agents on this box spent; it
 * does not know which subscription's allowance paid for it. One
 * subscription on the machine and the two coincide, which is the case
 * this draws. **Two, and this chart is attributed to whichever row the
 * reader opened** — an open question, not a solved one, and worth
 * naming here because nothing on the screen would look wrong.
 *
 * **Only the vendor's own replies** (owner, 2026-10-07). A session
 * pointed at a third-party API writes into the same transcripts; the
 * node files its replies under `<vendor>-third-party`
 * (`khor_node::usage::category`), so the exact match below leaves them
 * out — they are not this subscription's. A peer older than that rule
 * still files them under the vendor's name, and nothing here can tell.
 */
export function fromUsage(
  usage: Usage | null,
  vendor: string,
): { rows: UsageRow[] | null; why: string | null; today: string | null; cacheKnown: boolean; dailyOnly?: boolean } {
  // Not answered yet. **`null`, never `[]`** — the difference between
  // them is the difference between drawing nothing and drawing a claim.
  if (usage === null) return { rows: null, why: null, today: null, cacheKnown: true };
  // Check coverage on the selected vendor. Another vendor's model rows
  // say nothing about this one. Its daily totals already include all models.
  const models = usage.models.filter(m => m.category === vendor);
  const mine = models.length
    ? models
    : usage.days.filter(d => d.category === vendor).map(d => ({ ...d, model: null }));
  const dailyOnly = models.length === 0 && mine.length > 0;
  const why = mine.length === 0 ? cli.usage_none : null;
  return {
    dailyOnly,
    rows: why
      ? null
      : mine.map((m) => ({
          day: m.day,
          model: m.model,
          input: m.tokens.input,
          output: m.tokens.output,
          cached_input: m.tokens.cached_input,
          cache_write: m.tokens.cache_write,
        })),
    why,
    today: usage.today,
    // A transcript itemises all four kinds, always — the 「did the
    // source say?」 question only arises on the provider road below.
    cacheKnown: true,
  };
}

/**
 * **The provider road**: what the vendor billed.
 *
 * ⚠️ **Which of the three sources fed this row decides how much to
 * trust it**, and the head of this file has the split. In short:
 * new-api's rows come off that gateway's own log on the account's
 * ordinary key and are real; claude's and openai's come from
 * admin-key usage reports whose shapes were read out of documentation
 * and have never been met with a live answer.
 *
 * **`cache_split` is the one field where that difference shows on the
 * glass**: a gateway log has no cache columns to state, so it says
 * `false` and the four cache quantities leave the page — while a
 * vendor usage report itemises them and says `true`.
 */
export function fromReading(
  reading: AccountReading,
): { rows: UsageRow[] | null; why: string | null; cacheKnown: boolean } {
  const tok = reading.model_tokens;
  // **Empty is the ordinary answer, not a failure** — the wallets
  // publish a balance and nothing else, and a registered subscription's
  // endpoint publishes percentages (`AccountReading::model_tokens`). So
  // the sentence says what the provider does, never what khor could not
  // do.
  if (tok.length === 0) return { rows: null, why: gui.usage_no_report, cacheKnown: false };
  return {
    rows: tok.map((m) => ({
      day: civilDay(m.at, reading.zone),
      model: m.model,
      input: m.tokens.input,
      output: m.tokens.output,
      cached_input: m.tokens.cached_input,
      cache_write: m.tokens.cache_write,
    })),
    why: null,
    // **`false` means those two were not reported, not that they were
    // nought** (`ModelTokenDay::cache_split`). A mixed answer is treated
    // as not reported: the field is documented as a property of the
    // source rather than of a row, so a source that answered both ways
    // is one khor has misread, and the safe reading of a misreading is
    // to claim nothing.
    cacheKnown: tok.every((m) => m.cache_split),
  };
}
