import { useEffect, useMemo, useState } from "react";
import { fetchUsage, type AccountRing, type MachineUsage } from "@/api";
import { GlassCircle } from "@/components/Glass";
import { IconReload } from "@/components/icons";
import { gui } from "@/gen/catalog";
import { useKept } from "@/lib/kept";
import { agoOf } from "@/words";
import { UsageHalf, fromUsage } from "@/views/UsageHalf";

/** The account summary and the per-model transcript report sync separately.
 * A local tally can take seconds. Only a remote cache can be re-read on a timer.
 * Keep just one report, tagged by home, across narrow/wide pane remounts. */
export function SubscriptionUsage({ account, board, hidden }: {
  account: AccountRing;
  board: (string | null)[];
  hidden: boolean;
}) {
  const { home, provider } = account.reading;
  const [last, keep] = useKept<(MachineUsage & { received: number }) | null>("quota.usage", null);
  const [failed, setFailed] = useState(false);
  const [retry, setRetry] = useState(0);
  const report = last?.home === home ? last : null;
  const usage = useMemo(() => fromUsage(report?.usage ?? null, provider), [report?.usage, provider]);
  const pause = !account.mine && hidden;
  useEffect(() => {
    if (pause) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    async function read() {
      let missing = true;
      try {
        const answer = await fetchUsage(home);
        if (!live) return;
        missing = answer.usage === null;
        keep({ ...answer, received: Date.now() });
        setFailed(false);
      } catch {
        if (live) setFailed(true);
      } finally {
        if (live && !account.mine) timer = setTimeout(read, missing ? 5000 : 30000);
      }
    }
    void read();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [home, account.mine, pause, retry, keep]);

  const missing = report?.usage === null && !failed;
  return <>
    {failed && <div role="status" className="flex items-center justify-between gap-in text-callout text-muted-foreground">
      {gui.usage_read_failed}
      <GlassCircle aria-label={gui.region_retry} onClick={() => setRetry(n => n + 1)}><IconReload /></GlassCircle>
    </div>}
    {!account.mine && report && report.age_ms !== null && report.usage &&
      <p data-usage-synced className="text-callout text-muted-foreground">
        {gui.usage_synced(agoOf(report.age_ms + Math.max(0, Date.now() - report.received)))}
      </p>}
    <UsageHalf {...usage} why={missing ? gui.usage_pending_sync : usage.why} source="transcript" board={board} />
  </>;
}
