import { Button } from '@/components/ui/button';
import { gui } from '@/gen/catalog';
import type { historyRecordFailure } from '@/lib/history-record-error';

/** Only a failed read can recover by repeating the same request. */
export function HistoryRecordStatus({ error, onRetry }: {
  error: ReturnType<typeof historyRecordFailure> | undefined;
  onRetry: () => void;
}) {
  const message = !error ? gui.history_loading
    : error === 'read' ? gui.history_read_failed
    : error === 'limit' ? gui.history_record_preview_limit
    : gui.history_record_unsupported;
  return <p role="status" className="text-caption text-muted-foreground">
    {message}
    {error === 'read' && <Button size="sm" variant="ghost" onClick={onRetry}>{gui.region_retry}</Button>}
  </p>;
}
