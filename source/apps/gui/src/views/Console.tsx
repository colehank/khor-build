import { useVirtualRows } from "@/components/VirtualRows";
import { Button } from "@/components/ui/button";
import { gui } from "@/gen/catalog";
import { cn } from "@/lib/utils";
import type { CommandRecord } from "@/gen/bindings/CommandRecord";
import type { SessionRow } from "@/api";
import { StatusWord } from "@/components/StatusWord";
import { KhorAgentResult } from "@/views/KhorAgent";

function StructuredData({ raw }: { raw: string }) {
  let value: unknown;
  try { value = JSON.parse(raw); } catch { return <pre className="whitespace-pre-wrap break-all font-mono text-callout">{raw}</pre>; }
  if (Array.isArray(value) && value.length > 0 && value.every((row) => typeof row === "object" && row !== null && !Array.isArray(row))) {
    const rows = value as Record<string, unknown>[];
    const columns = [...new Set(rows.flatMap(Object.keys))];
    return <ConsoleTable rows={rows} columns={columns} />;
  }
  return <pre data-console-json className="overflow-x-auto whitespace-pre-wrap break-all font-mono text-callout">{JSON.stringify(value, null, 2)}</pre>;
}

function ConsoleTable({ rows, columns }: { rows: Record<string, unknown>[]; columns: string[] }) {
  const virtual = rows.length > 40;
  const { setBody, virtualizer } = useVirtualRows<Record<string, unknown>, HTMLTableSectionElement>(
    rows, (_row, index) => index, 36, {scrollSelector: "[data-chat-scroll]", enabled: virtual},
  );
  const renderRow = (row: Record<string, unknown>, index: number) => <tr key={index}
    ref={virtual ? virtualizer.measureElement : undefined} data-index={index}>
    {columns.map(column => <td key={column} className="border-b px-in py-1 align-top whitespace-pre-wrap break-words">
      {typeof row[column] === "string" ? row[column] : JSON.stringify(row[column]) ?? ""}
    </td>)}
  </tr>;
  const items = virtualizer.getVirtualItems();
  const start = Math.max(0, (items[0]?.start ?? virtualizer.options.scrollMargin) - virtualizer.options.scrollMargin);
  const end = Math.max(0, virtualizer.getTotalSize() - ((items.at(-1)?.end ?? virtualizer.options.scrollMargin) - virtualizer.options.scrollMargin));
  const space = (height: number) => height > 0 && <tr aria-hidden="true"><td colSpan={columns.length} className="p-0" style={{ height }} /></tr>;
  return <div className="overflow-x-auto">
    <table data-console-table className={cn("w-full border-collapse text-left text-callout tabular-nums", virtual && "table-fixed")}>
      <thead><tr>{columns.map(column => <th key={column} className="border-b px-in py-1 font-title break-words">{column}</th>)}</tr></thead>
      <tbody ref={setBody}>
        {virtual && space(start)}
        {virtual ? items.map(item => renderRow(rows[item.index], item.index)) : rows.map(renderRow)}
        {virtual && space(end)}
      </tbody>
    </table>
  </div>;
}

export function ConsoleResult({ command: c, onSession, linked, latestReply, session="wide/all" }: { session?:string;command: CommandRecord; latestReply?: boolean; onSession?: (id: string) => void; linked?: SessionRow }) {
  if (c.agent) return <KhorAgentResult session={session} record={c} latestReply={latestReply} />;
  const status = ({ running: gui.console_running, done: gui.console_done, failed: gui.console_failed, interrupted: gui.console_interrupted, cancelled: gui.console_cancelled } as Record<string, string>)[c.status] ?? c.status;
  return (
    <section data-console-result={c.id} data-console-status={c.status} aria-busy={c.status === "running"} className="min-w-0 space-y-in rounded-lg border px-row py-in text-body">
      <div className="flex items-baseline gap-row"><code className="min-w-0 flex-1 break-all text-callout">{c.line}</code>{linked && c.status === "done" ? <StatusWord word={linked.word} /> : !(c.session && c.status === "done") && <span role="status" className={cn("flex-none text-caption", c.status === "failed" ? "text-state-failed" : c.status === "running" ? "text-state-busy" : "text-secondary-foreground")}>{status}</span>}</div>
      <div data-console-owner className="text-caption text-secondary-foreground">{gui.console_owner(c.owner_name || c.owner)}</div>
      {linked?.last && <div data-console-session-latest className="whitespace-pre-wrap break-all text-callout text-secondary-foreground">{linked.last}</div>}
      {c.data_json ? <StructuredData raw={c.data_json} /> : c.stdout && <pre data-console-stdout className="overflow-x-auto whitespace-pre-wrap break-all font-mono text-callout">{c.stdout}</pre>}
      {c.stderr && <pre data-console-stderr className="whitespace-pre-wrap break-all font-mono text-callout text-secondary-foreground">{c.stderr}</pre>}
      {c.error && <div data-console-error className="whitespace-pre-wrap break-all text-callout text-state-failed">{c.error}</div>}
      {c.session && onSession && <Button data-console-session={c.session} size="sm" variant="default" onClick={() => onSession(c.session!)}>{gui.console_open_session}</Button>}
    </section>
  );
}
