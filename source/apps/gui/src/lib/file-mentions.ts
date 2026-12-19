import type {DirListing} from '../gen/bindings/DirListing';
import {directoryPrefix, isWindowsPath, parentPath} from './path-input';

export type FileMentionChoice = {kind: 'file'; name: string; label: string; description: string; dir: boolean; size: number};
export type FileMentionState = {location: string; status: 'loading' | 'ready' | 'error'; error?: string; more?: boolean};

/** Only an active, unselected @ word is a query. A literal/email is untouched. */
export function fileMention(text: string, start = text.length, end = start) {
  if (start !== end || start < 0 || start > text.length) return null;
  const head=text.slice(0,start),at=head.lastIndexOf('@');
  if(at<0)return null;
  const prefix=head.slice(0,at),word=prefix.slice(prefix.search(/\S*$/u));
  // Keep email addresses literal, while Chinese prose, punctuation and a
  // later @ in the same word can start another explicit file query.
  if(/[a-z0-9._%+-]$/iu.test(prefix)&&!word.includes('@'))return null;
  const match = /^@(?:"((?:\\["\\]|[^"\\]|\\(?!["\\]))*)|([^@\s"]*))$/u.exec(head.slice(at));
  if (!match) return null;
  const quoted = match[1] !== undefined, raw = match[1] ?? match[2];
  const nativeUNC = quoted && /^\\\\[^\\]/.test(raw);
  const query = quoted ? (nativeUNC ? '\\\\' : '') + (nativeUNC ? raw.slice(2) : raw).replace(/\\(["\\])/g, '$1') : raw;
  const from = start - raw.length - (quoted ? 2 : 1);
  const closing = quoted ? /^(?:\\["\\]|[^"\\]|\\(?!["\\]))*"/u.exec(text.slice(start)) : null;
  const to = quoted ? closing ? start + closing[0].length : text.length : start + /^[^@\s]*/u.exec(text.slice(start))![0].length;
  return {from, to, query};
}

/** Resolve relative paths on the session machine, never on the viewing OS. */
export function mentionDirectory(query: string) {
  const at = Math.max(query.lastIndexOf('/'), query.lastIndexOf('\\'));
  const prefix = query.slice(0, at + 1), leaf = query.slice(at + 1);
  const base = /^~[\\/]/.test(prefix) ? 'home' : prefix.startsWith('/') || isWindowsPath(prefix) ? 'absolute' : 'cwd';
  return {base, directory: base === 'home' ? prefix.slice(2) : prefix, leaf, prefix};
}

export function fileMentionChoices(listing: DirListing, query: string): FileMentionChoice[] {
  const {leaf, prefix} = mentionDirectory(query), lower = leaf.toLowerCase();
  return listing.entries.filter(entry => (leaf.startsWith('.') || !entry.name.startsWith('.')) && entry.name.toLowerCase().includes(lower))
    .map(entry => ({kind: 'file', name: directoryPrefix(listing.path) + entry.name, label: prefix + entry.name,
      description: entry.dir ? '目录' : '文件', dir: entry.dir, size: entry.size}));
}

/** Browsing keeps the @ word active and adds no attachment or trailing space. */
export function browseFileMention(text: string, query: string, start = text.length, end = start) {
  const word = fileMention(text, start, end);
  if (!word) return null;
  const quoted = /[\s"]/u.test(query), token = '@' + (quoted ? '"' + query.replace(/\\/g, '\\\\').replace(/"/g, '\\"') + '"' : query);
  return {text: text.slice(0, word.from) + token + text.slice(word.to), cursor: word.from + token.length - Number(quoted)};
}

/** Preserve relative/home spelling; canonical paths resolve parent traversal. */
export function parentFileMention(query: string, location: string | null) {
  const plan = mentionDirectory(query), separator = plan.prefix.includes('\\') ? '\\' : '/';
  const parts = plan.directory.split(/[\\/]/).filter(Boolean);
  if (plan.base !== 'absolute' && parts.length && parts.at(-1) !== '.' && parts.at(-1) !== '..') {
    return (plan.base === 'home' ? '~' + separator : '') + (parts.length > 1 ? parts.slice(0, -1).join(separator) + separator : '');
  }
  const parent = parentPath(location || (plan.base === 'absolute' ? plan.directory : ''));
  return parent === null ? null : directoryPrefix(parent);
}
