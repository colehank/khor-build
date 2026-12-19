import { useEffect, useRef, useState, type ReactNode } from 'react';
import { gui } from '@/gen/catalog';
import { historyApi } from '@/lib/history-api';
import { MessageTooLarge, readHistoryMessage, type MessageCoverage } from '@/lib/history-message';
import { admitHistoryRecord, retainHistoryRecord } from '@/lib/history-record-budget';
import { Button } from '@/components/ui/button';
import { Markdown } from '@/components/Markdown';
import {historyMessageCache} from '@/lib/history-message-cache';

export function HistoryMessageText({id, binding, coverage, text, children}: {
  id: string; binding: string; coverage: MessageCoverage; text: string; children: (text: string) => ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  const [height, setHeight] = useState(0);
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<{key:string;owner:string;end:number; text?:string; error?:'large'|'read'}>();
  const held = useRef<{key:string; release:()=>void} | undefined>(undefined);
  const { range } = coverage;
  const inline = coverage.contiguous && coverage.from === range.start && range.block_end === range.end;
  const available = inline ? text : undefined;
  const generation=historyMessageCache.generation;
  const owner=JSON.stringify([id,binding,generation,range.start]);
  const key=JSON.stringify([owner,range.cursor,range.end]);
  const cached=inline?undefined:historyMessageCache.get(key);

  useEffect(() => {
    const node = box.current;
    if (!node) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) setHeight(node.getBoundingClientRect().height);
      setVisible(entry.isIntersecting);
    }, {root:node.closest('[data-chat-scroll]'),rootMargin:'100% 0%'});
    observer.observe(node);
    return () => observer.disconnect();
  }, []);

  useEffect(() => () => { held.current?.release(); held.current = undefined; }, []);
  useEffect(() => {
    if (!visible) {
      held.current?.release(); held.current = undefined;
      setResult(undefined);
      return;
    }
    const snapshot = range;
    if (held.current?.key === key) return;
    const admitted=()=>generation===historyMessageCache.generation;
    const remember = (body:string) => {
      if(!admitted())return;
      held.current?.release(); held.current = undefined;
      held.current = {key, release:retainHistoryRecord(body)};
      historyMessageCache.set(key,body,generation);
      setResult({key,owner,end:snapshot.end,text:body});
    };
    if (available !== undefined) {
      // The page itself already owns this text. Retain its visible revision
      // across a subsequent eviction so the same bubble never collapses.
      try { remember(available); } catch { setResult(undefined); }
      return;
    }
    if(cached!==undefined){
      // A revisit still competes with the other mounted records for space.
      // Match a network read's recoverable failure, including on a cache hit.
      try { remember(cached); }
      catch { setResult({key,owner,end:snapshot.end,error:'read'}); }
      return;
    }
    const controller = new AbortController(), source = historyApi(id,binding);
    void (async () => {
      const leave = await admitHistoryRecord(controller.signal);
      try {
        const body = await readHistoryMessage(source, snapshot, controller.signal);
        if (!controller.signal.aborted) remember(body);
      } finally { leave(); }
    })().catch(error => {
      if (!controller.signal.aborted&&admitted()) setResult({key,owner,end:snapshot.end,error:error instanceof MessageTooLarge ? 'large':'read'});
    }).finally(() => { void source.dispose(); });
    return () => { controller.abort(); void source.dispose(); };
  }, [id,binding,range.start,range.end,visible,available,attempt,cached,key]);

  const current = result?.key === key ? result : undefined;
  // Retain a visible prefix while its message grows, never through a
  // replacement at the same offset, a rewind or a source change.
  const prefix = result?.owner===owner && result.end<range.end ? result.text : undefined;
  const body = available ?? (!current?.error ? current?.text ?? cached ?? prefix : undefined);
  return <div ref={box} className="min-h-touch" data-history-message={range.start}
    data-history-text-start={body!==undefined?range.start:coverage.from}
    data-history-text-end={body!==undefined?(available!==undefined?range.end:result?.end??range.end):range.block_end}
    aria-busy={visible && !inline && !current} style={{minHeight:!inline && (!visible||body===undefined&&!current?.error) ? height || undefined : undefined}}>
    {body !== undefined ? children(body) : current?.error === 'large' ? <>
      <p role="status" className="text-caption text-muted-foreground">{gui.history_message_too_large}</p>
      <Markdown text={text}/>
    </> : current?.error ? <p role="status" className="text-caption text-muted-foreground">
      {gui.history_read_failed} <Button size="sm" variant="ghost" onClick={()=>setAttempt(value=>value+1)}>{gui.region_retry}</Button>
    </p> : visible && <p role="status" className="text-caption text-muted-foreground">{gui.history_message_reading}</p>}
  </div>;
}
