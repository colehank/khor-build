export class HistoryPreviewLimit extends Error {}
export class HistoryReadError extends Error {}
export class HistoryRecordBoundaryError extends Error {}
export function historyRecordFailure(error: unknown) {
  if (error instanceof HistoryReadError) return 'read';
  if (error instanceof HistoryPreviewLimit) return 'limit';
  if (error instanceof HistoryRecordBoundaryError) return 'partial';
  return 'unsupported';
}
