/** An explanation recorded at this point in the conversation. Historical
 * diagnostics stay readable without announcing an old failure as a new alert. */
export function SessionStatusLine({text, severity}: {text: string; severity?: string}) {
  return <p data-session-diagnostic={severity ?? 'info'}
    className="whitespace-pre-wrap wrap-anywhere text-callout text-muted-foreground"
    style={severity === 'error' || severity === 'warning' ? {color: 'var(--state-errored)'} : undefined}>
    {text}
  </p>;
}
