type SheetComments = {
  readonly sheetIndex: number;
  getComments(): readonly {cellRef: string}[];
  goToComment(sheet: number, cell: string): Promise<boolean>;
};

/** Own comment requests separately from a workbook's progressive sheet load. */
export function workbookCommentNavigation(viewer: SheetComments, signal: AbortSignal) {
  let latest = 0;
  return async (sheet: number, cell: string) => {
    const request = ++latest;
    if (signal.aborted) return false;
    const result = await viewer.goToComment(sheet, cell);
    // Silurus may replace the preview worksheet while scrollToCell awaits
    // full parsing. Its first navigation then reports cancellation. Retry
    // once only while the caller still owns this exact comment and sheet.
    if (result || signal.aborted || request !== latest || viewer.sheetIndex !== sheet
      || !viewer.getComments().some(comment => comment.cellRef === cell)) return result;
    return viewer.goToComment(sheet, cell);
  };
}
