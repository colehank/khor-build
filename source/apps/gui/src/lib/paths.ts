// **Paths in prose, and the files a line carries** (round CHAT,
// 2026-10-03). One detector for every place khor turns written text into
// files: the agent's replies (`components/PathLinks`), the attachments a
// line was sent with, and whatever reads a terminal's text next.

import { isWindowsPath, parentPath, pathLeaf } from "./path-input";

/** What a path looks like in prose. One or more segments with at least
    one `/`, optionally `./`-, `~/`- or `/`-led, optionally `:12`-tailed.

    **Deliberately conservative about what a segment may hold**: letters,
    digits and the four punctuation marks that appear in real file names.
    A wider class starts eating the sentence around the path — a comma, a
    closing bracket, the full stop at the end of the line. */
export const PATH = /(?:\.\/|~\/|\/)?(?:[\w.@+-]+\/)+[\w.@+-]+(?::\d+)?/g;

/** Every path in a run of text, where it starts and how it is written.
    **An `@` right before a `/` or `~/` is the attachment mark and not
    the path's** (`withAttachments`): `PATH` lets a segment start with
    `@` for `node_modules/@scope/pkg`, which read `@/abs/file` as a
    relative path under whatever directory the text was resolved in. */
export function pathsIn(text: string): { index: number; written: string }[] {
  const out: { index: number; written: string }[] = [];
  if (!text.includes("/")) return out;
  // Consume a whole ordinary word on a miss. Restarting the path pattern
  // at every character of a long identifier makes a paragraph quadratic.
  const find = new RegExp(`(${PATH.source})|[\\w.@+-]+`, "g");
  let hit: RegExpExecArray | null;
  while ((hit = find.exec(text)) !== null) {
    if (!hit[1]) continue;
    const marked = /^@(?:\/|~\/)/.test(hit[0]);
    out.push({ index: hit.index + (marked ? 1 : 0), written: marked ? hit[0].slice(1) : hit[0] });
  }
  return out;
}

/** An attachment line: `@` then a path on the machine, the rest of the
    line (a name may hold spaces). The spelling Claude Code reads as a
    file mention; to any other agent it is a path in plain text. */
const ATTACHED = /^@((?:\/|~\/).+)$/;

/** The lines a message's files ride on, after the person's own words. */
export function withAttachments(text: string, paths: string[]): string {
  if (paths.length === 0) return text;
  const tail = paths.map((p) => `@${p}`).join("\n");
  return text.trim() === "" ? tail : `${text}\n\n${tail}`;
}

/** Khor names the execution home in its prompt; keep its persisted spelling. */
export function withNamedAttachments(text:string,paths:string[],shown:string):string {
  return paths.length===0?text:[text,`Attached files on ${JSON.stringify(shown)}:`,...paths.map(path=>JSON.stringify(path))].filter(Boolean).join('\n');
}

/** A sent line, split back into the words and the files it carried:
    the trailing run of attachment lines, in order. Text with none is
    all words. */
export function splitAttachments(text: string): { words: string; paths: string[] } {
  const words = text.trimEnd();
  const paths: string[] = [];
  // Turn previews also pass through here. Check the final line before
  // splitting a whole transcript paragraph or decoding a quoted file list.
  const last = words.slice(words.lastIndexOf("\n") + 1).trimStart();
  const namedTail = last.startsWith('"') && words.includes('Attached files on "');
  if (!last.startsWith("@/") && !last.startsWith("@~/") && !namedTail) return { words, paths };

  const lines = words.split("\n");
  while (lines.length > 0) {
    const hit = ATTACHED.exec(lines[lines.length - 1].trim());
    if (!hit) break;
    paths.unshift(hit[1]);
    lines.pop();
  }
  // Existing Khor runs use a labelled, JSON-quoted tail. Only consume that
  // complete envelope, never an ordinary quoted path in someone's prose.
  if (namedTail) {
    const named:string[]=[];let start=lines.length;
    while (start > 0 && lines[start - 1].trimStart().startsWith('"')) {
      let value:unknown;try{value=JSON.parse(lines[start-1]);}catch{break;}
      if(typeof value!=='string'||!/^(?:\/|~\/).+/.test(value))break;
      named.unshift(value);start--;
    }
    const header=start>0?/^Attached files on (".*"):$/.exec(lines[start-1]):null;
    if(named.length&&header){
      try{if(typeof JSON.parse(header[1])==='string'){paths.push(...named);lines.splice(start-1);}}catch{/* Preserve malformed envelopes as prose. */}
    }
  }
  return { words: lines.join("\n").trimEnd(), paths };
}

/** The last segment of a path. */
export const baseName = pathLeaf;

/** A name as the person gave it, from a path this machine landed: the
    conversation folder a khor before the receive directory used prefixes
    the first 8 of the content's digest (`<digest8>-<name>`,
    `khor_node::transfer::payload_path`), which is the folder's business
    and not the reader's. A file in the receive directory already wears
    its own name. */
export function shownName(path: string): string {
  const b = baseName(path);
  return /^[0-9a-f]{8}-./.test(b) && path.includes("/.khor/chat/") ? b.slice(9) : b;
}

/** The folder a machine keeps a conversation's files in, as some path in
    this text spells it, or `null` where none does: the receive directory
    a file was handed in (the folder of the first attachment line, `@`
    then an absolute path — `khor_gui_core::chat::chat_put` lands it
    there), or the folder a khor before the receive directory used
    (`<khor home>/.khor/chat/<machine>/files`). Read off the paths
    themselves, because only the machine knows where its files land. */
export function filesFolderIn(text: string): string | null {
  const hit = /(\/[^\s@]*?\/\.khor\/chat\/[^/\s]+\/files)\/[^/\s]/.exec(text);
  if (hit) return hit[1];
  const handed = splitAttachments(text).paths.find((p) => p.startsWith("/"));
  return handed ? handed.slice(0, handed.lastIndexOf("/")) || "/" : null;
}

/** Parent of a filesystem path, preserving POSIX and Windows drive roots. */
export function directoryOf(path: string): string {
  return parentPath(path) ?? (isWindowsPath(path) ? path : "/");
}
