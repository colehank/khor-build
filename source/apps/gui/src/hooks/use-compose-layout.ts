import { useCallback, useEffect, useLayoutEffect, type RefObject } from 'react';

/** Hold the viewport still while a textarea temporarily measures at auto height. */
function keepComposeHeight(root: HTMLElement, measure: () => void) {
  const minHeight = root.style.minHeight;
  root.style.minHeight = `${root.getBoundingClientRect().height}px`;
  try {
    measure();
  } finally {
    root.style.minHeight = minHeight;
  }
}

/** Grow to the draft's wrapped height on both WebKit and Chromium. The
 * inline deck composer gives wrapped text its own row before sizing it. */
export function useComposeLayout(ref: RefObject<HTMLDivElement | null>, deck: boolean, stacked: boolean) {
  const measure = useCallback(() => {
    const root = ref.current;
    const field = root?.querySelector<HTMLTextAreaElement>('textarea[data-composer-text]');
    if (!root || !field || field.offsetWidth === 0) return;
    keepComposeHeight(root, () => {
      if (deck && !stacked) root.removeAttribute('data-lab-compose-expanded');
      field.style.height = 'auto';
      let height = field.scrollHeight;
      if (deck) {
        const css = getComputedStyle(field);
        const oneLine = parseFloat(css.lineHeight) + parseFloat(css.paddingTop) + parseFloat(css.paddingBottom);
        const expanded = field.value.includes('\n') || height > oneLine + 2;
        root.toggleAttribute('data-lab-compose-expanded', expanded);
        if (expanded && !stacked) height = field.scrollHeight;
      } else {
        root.removeAttribute('data-lab-compose-expanded');
      }
      field.style.height = `${height}px`;
    });
  }, [ref, deck, stacked]);
  useLayoutEffect(measure);
  useEffect(() => {
    const root = ref.current;
    if (!root) return;
    let width = root.getBoundingClientRect().width;
    let frame: number | null = null;
    // A change in width can wrap the draft without a React render.
    const observer = new ResizeObserver(() => {
      const nextWidth = root.getBoundingClientRect().width;
      if (nextWidth === width) return;
      width = nextWidth;
      if (frame !== null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        measure();
      });
    });
    observer.observe(root);
    return () => {
      observer.disconnect();
      if (frame !== null) cancelAnimationFrame(frame);
    };
  }, [ref, measure]);
}
