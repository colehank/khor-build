import type {HistoryReaderState} from '@/lib/history-reader';
import {Button} from '@/components/ui/button';
import {LoaderCircleIcon} from '@/components/ai-elements/icons';
import {gui} from '@/gen/catalog';

/** A fixed space outside the virtual body owns the missing side's status.
 * Showing a spinner or retry never overlays, unmounts or reflows read text. */
export function HistoryReadBoundary({side,state,waiting,retry}:{side:'older'|'newer';state:HistoryReaderState;waiting:'older'|'newer'|null;retry:()=>void}){
 const failed=state.error!=null&&(state.errorDirection==='newer'?'newer':'older')===side;
 const loading=!failed&&waiting===side;
 const changed=side==='older'&&state.reset;
 return <div data-history-boundary={side} className="flex h-touch flex-none items-center justify-center gap-in overflow-hidden text-caption text-muted-foreground">
  {failed?<div role="alert" data-history-controls className="flex min-w-0 items-center gap-in">
   <span className="truncate" title={String(state.error instanceof Error?state.error.message:state.error)}>{gui.history_read_failed}</span>
   <Button size="sm" onClick={retry}>{gui.region_retry}</Button>
  </div>:loading?<span role="status" data-history-edge-loading={side} className="inline-flex items-center gap-xxs">
   <LoaderCircleIcon aria-hidden className="size-3 motion-safe:animate-spin"/>{gui.history_loading}
  </span>:changed?<span role="status">{gui.history_changed}</span>:null}
 </div>;
}
