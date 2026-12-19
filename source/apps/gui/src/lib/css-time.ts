/** Web Animations takes milliseconds. The CSS build can serialize the same token in seconds. */
export function cssTimeMs(value: string): number {
  const time = value.trim();
  return Number.parseFloat(time) * (time.endsWith("ms") ? 1 : 1000);
}
