// Runtime features missing from the stock Android 10 WebView (Chrome 74,
// shipped by the API 29 emulator image). The syntax lowerer (`chrome74`) in
// vite.config.ts handles optional chaining/nullish coalescing; this file
// handles the later standard-library methods that survived that lowering.
// Modern system WebViews already have all of these and skip every branch.

const define = (target: any, key: string, value: any) => {
  if (key in target) return;
  try {
    Object.defineProperty(target, key, { value, configurable: true, writable: true });
  } catch {
    try { target[key] = value; } catch { /* read-only built-in; leave as-is */ }
  }
};

define(Array.prototype, "at", function (this: any[], index: number) {
  let at = Math.trunc(index) || 0;
  if (at < 0) at += this.length;
  return at < 0 || at >= this.length ? undefined : this[at];
});
define(String.prototype, "at", function (this: string, index: number) {
  let at = Math.trunc(index) || 0;
  if (at < 0) at += this.length;
  return at < 0 || at >= this.length ? undefined : this.charAt(at);
});
define(Array.prototype, "findLast", function (this: any[], predicate: any, thisArg?: any) {
  for (let i = this.length - 1; i >= 0; i -= 1) {
    if (predicate.call(thisArg, this[i], i, this)) return this[i];
  }
  return undefined;
});
define(Array.prototype, "findLastIndex", function (this: any[], predicate: any, thisArg?: any) {
  for (let i = this.length - 1; i >= 0; i -= 1) {
    if (predicate.call(thisArg, this[i], i, this)) return i;
  }
  return -1;
});
define(Array.prototype, "toReversed", function (this: any[]) {
  return this.slice().reverse();
});
define(Array.prototype, "toSorted", function (this: any[], compare?: any) {
  return this.slice().sort(compare);
});
define(Array.prototype, "toSpliced", function (this: any[], ...args: any[]) {
  const copy = this.slice();
  (copy.splice as any)(...args);
  return copy;
});
define(String.prototype, "replaceAll", function (this: string, search: any, replacement: any) {
  if (search instanceof RegExp) {
    if (!search.global) throw new TypeError("replaceAll must be called with a global RegExp");
    return this.replace(search, replacement);
  }
  const escaped = String(search).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return this.replace(new RegExp(escaped, "g"), replacement);
});
define(Object, "hasOwn", function (object: any, key: any) {
  return object != null && Object.prototype.hasOwnProperty.call(Object(object), key);
});

if (typeof Promise !== "undefined") {
  define(Promise, "allSettled", function (iterable: any) {
    return Promise.all(Array.from(iterable).map((item: any) => Promise.resolve(item).then(
      (value: any) => ({ status: "fulfilled", value }),
      (reason: any) => ({ status: "rejected", reason }),
    )));
  });
}

function fallbackClone(value: any, seen: Map<any, any>): any {
  if (value === null || typeof value !== "object") return value;
  if (seen.has(value)) return seen.get(value);
  if (value instanceof Date) return new Date(value.getTime());
  if (value instanceof RegExp) return new RegExp(value.source, value.flags);
  if (value instanceof ArrayBuffer) return value.slice(0);
  if (ArrayBuffer.isView(value)) {
    if (value instanceof DataView) return new DataView(value.buffer.slice(0), value.byteOffset, value.byteLength);
    const view = value as any;
    return new view.constructor(view);
  }
  if (value instanceof Map) {
    const copy = new Map();
    seen.set(value, copy);
    value.forEach((item, key) => copy.set(fallbackClone(key, seen), fallbackClone(item, seen)));
    return copy;
  }
  if (value instanceof Set) {
    const copy = new Set();
    seen.set(value, copy);
    value.forEach((item) => copy.add(fallbackClone(item, seen)));
    return copy;
  }
  if (Array.isArray(value)) {
    const copy: any[] = [];
    seen.set(value, copy);
    for (let i = 0; i < value.length; i += 1) copy[i] = fallbackClone(value[i], seen);
    return copy;
  }
  const copy: any = {};
  seen.set(value, copy);
  for (const key of Object.keys(value)) copy[key] = fallbackClone(value[key], seen);
  return copy;
}
define(globalThis, "structuredClone", (value: any) => fallbackClone(value, new Map()));

if (typeof crypto !== "undefined" && !("randomUUID" in crypto)) {
  define(crypto, "randomUUID", () => {
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    const hex = Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");
    return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
  });
}

define(globalThis, "requestIdleCallback", (callback: any) => setTimeout(
  () => callback({ didTimeout: false, timeRemaining: () => 50 }),
  1,
));
define(globalThis, "cancelIdleCallback", (id: any) => clearTimeout(id));

if (typeof AbortSignal !== "undefined") {
  define(AbortSignal, "timeout", (milliseconds: number) => {
    const controller = new AbortController();
    setTimeout(() => controller.abort(), milliseconds);
    return controller.signal;
  });
}

if (typeof WeakRef === "undefined") {
  define(globalThis, "WeakRef", class WeakRef<T extends object> {
    private readonly target: T;
    constructor(target: T) { this.target = target; }
    deref() { return this.target; }
  });
}
if (typeof FinalizationRegistry === "undefined") {
  define(globalThis, "FinalizationRegistry", class FinalizationRegistry {
    constructor(_cleanup: any) {}
    register(_target: any, _heldValue?: any, _unregisterToken?: any) {}
    unregister(_token: any) { return false; }
  });
}

if (typeof Intl !== "undefined" && !("Segmenter" in Intl)) {
  define(Intl, "Segmenter", class Segmenter {
    private readonly granularity: string;
    constructor(_locale?: any, options?: any) {
      this.granularity = options?.granularity || "grapheme";
    }
    segment(input: any) {
      const text = String(input);
      const parts: Array<{ segment: string; index: number; input: string }> = [];
      if (this.granularity === "grapheme") {
        let index = 0;
        for (const char of Array.from(text)) {
          parts.push({ segment: char, index, input: text });
          index += char.length;
        }
      } else {
        const pattern = /\S+|\s+/g;
        let match: RegExpExecArray | null;
        while ((match = pattern.exec(text)) !== null) {
          parts.push({ segment: match[0], index: match.index, input: text });
        }
      }
      return parts;
    }
  });
}

export {};
