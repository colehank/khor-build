import {useEffect, useRef, useState} from 'react';
import {fetchLs, said, type DirListing} from '@/api';
import {fileMentionChoices, mentionDirectory, type FileMentionState} from '@/lib/file-mentions';
import {homeRelative, settledPath} from '@/lib/path-input';

/** A parent listing is shared while typing; no recursive/content search per key. */
export function useFileMention(scope: string, machine: string, root: string, query: string | null) {
  const plan = query === null ? null : mentionDirectory(query);
  const owner = JSON.stringify([scope, machine, root]);
  const key = plan ? JSON.stringify([owner, plan.base, plan.directory]) : null;
  const cache = useRef(new Map<string, Promise<DirListing>>());
  const [answer, setAnswer] = useState<{key: string; listing?: DirListing; error?: string} | null>(null);
  useEffect(() => {cache.current = new Map();}, [owner, query === null]);
  const base = plan?.base, directory = plan?.directory;
  useEffect(() => {
    if (key === null || base === undefined || directory === undefined) return;
    let live = true;
    const listings = cache.current;
    const ls = (path: string) => {
      let promise = listings.get(path);
      if (!promise) {
        if (listings.size >= 8) listings.delete(listings.keys().next().value!);
        promise = fetchLs(machine, path);
        listings.set(path, promise);
        void promise.catch(() => {if (listings.get(path) === promise) listings.delete(path);});
      }
      return promise;
    };
    const timer = setTimeout(async () => {
      try {
        const parent = base === 'absolute' ? settledPath(directory) : base === 'cwd' ? root : '';
        const homeListing = base !== 'absolute' && !parent ? await ls('') : null;
        if (!live) return;
        const home = homeListing?.path ?? parent;
        const path = base === 'absolute' || !directory ? home : homeRelative(home, settledPath(directory));
        const listing = homeListing && !directory ? homeListing : await ls(path);
        if (live) setAnswer({key, listing});
      } catch (error) {if (live) setAnswer({key, error: said(error)});}
    }, 150);
    return () => {live = false; clearTimeout(timer);};
  }, [key, machine, root, base, directory]);
  const current = key !== null && answer?.key === key ? answer : null;
  const matches = current?.listing && query !== null ? fileMentionChoices(current.listing, query) : [];
  const requestedLocation = !plan ? root : plan.base === 'absolute' ? settledPath(plan.directory)
    : plan.base === 'home' || !root ? plan.prefix : plan.directory ? homeRelative(root, settledPath(plan.directory)) : root;
  const state: FileMentionState | null = key === null ? null : {
    location: current?.listing?.path ?? requestedLocation, status: current?.error ? 'error' : current?.listing ? 'ready' : 'loading',
    error: current?.error, more: current?.listing?.truncated || matches.length > 50,
  };
  return {choices: matches.slice(0, 50), state};
}
