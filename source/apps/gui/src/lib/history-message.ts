import type { HistoryEntry } from '@/gen/bindings/HistoryEntry';
import type { HistoryPage } from '@/gen/bindings/HistoryPage';
import type { historySource } from './history-source';

export type HistoryMessageRange = NonNullable<HistoryEntry['message']>;
export type MessageCoverage = { range: HistoryMessageRange; from: number; contiguous: boolean };

export function messageCoverage(previous: MessageCoverage | undefined, entry: HistoryEntry): MessageCoverage | undefined {
  const range = entry.message;
  if (!range || !entry.record) return undefined;
  const prior = previous?.range.start === range.start ? previous : undefined;
  return { range, from: prior?.from ?? entry.record.start,
    contiguous: !prior || (prior.contiguous && prior.range.block_end === entry.record.start) };
}

export class MessageTooLarge extends Error {}

const messageControls = new Set(['available_commands_update', 'current_mode_update',
  'config_option_update', 'session_info_update', 'usage_update']);

/** Each page is bounded by the normal history transport. Only the selected
 * message survives between reads, outside the scrolling window's cache. */
export async function readHistoryMessage(source: Pick<ReturnType<typeof historySource>, 'page'>,
  range: HistoryMessageRange, signal: AbortSignal): Promise<string> {
  const parts: string[] = [];
  let size = 0, next = range.start, cursor = range.cursor;
  while (next < range.end) {
    if (signal.aborted) throw new Error('message read cancelled');
    const page: HistoryPage | null = await source.page(cursor, true, signal);
    if (signal.aborted || !page) throw new Error('message read cancelled');
    if (page.reset || page.entries.length > 128 || page.encoded_bytes > 512 * 1024)
      throw new Error('message history source changed');
    const before = next;
    for (const entry of page.entries) {
      const block = entry.message;
      const update = entry.frame.kind === 'note'
        ? (entry.frame.update as {update?:{sessionUpdate?:string;content?:{type?:string;text?:string}}})?.update : undefined;
      const record = entry.record;
      if (!block && record?.start === next && next > range.start && record.end > next && record.end < range.end
        && record.item === 0 && !record.missing_start && !record.missing_end && !entry.starts_message
        && update?.sessionUpdate && messageControls.has(update.sessionUpdate)) {
        next = record.end;
        continue;
      }
      if (record?.start !== next || block?.start !== range.start || block.end !== range.end
        || block.block_end <= next || block.block_end > range.end || update?.content?.type !== 'text'
        || typeof update.content.text !== 'string') throw new Error('message history range changed');
      size += update.content.text.length;
      // A displayed body may own at most half the shared 64 MiB text budget.
      if (size > 16 * 1024 * 1024) throw new MessageTooLarge();
      parts.push(update.content.text);
      next = block.block_end;
      if (next === range.end) return parts.join('');
    }
    if (next === before || page.newer === cursor) throw new Error('message history cursor did not advance');
    cursor = page.newer;
  }
  throw new Error('empty history message range');
}
