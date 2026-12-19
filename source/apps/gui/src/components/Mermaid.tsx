// A ```mermaid block, drawn (lane md-render).
//
// **Loaded on first need, drawn once the fence has closed.** Mermaid is
// the heaviest thing the renderer can reach for — far heavier than the
// rest of it together — so it is its own chunk and only a closed mermaid
// fence fetches it; a block still arriving is a growing code block like
// any other (`Markdown`'s `codePart`), and a diagram half-typed is never
// laid out.
//
// **Its colours are this app's.** Mermaid's themes are its own palette;
// `base` with its variables read off the tokens at draw time puts the
// diagram on the ground it sits on — the app's, or the preview's own
// (预览背景) — and redraws it when that changes.
//
// **Strict, and scrubbed after.** `securityLevel: "strict"` refuses click
// handlers and passes labels through mermaid's own sanitiser — which
// still lets a label's `<img src>` through, and a picture fetched because
// a diagram was read is the network call the previews never make
// (`HtmlView`). So what comes back is cleaned once more here (`scrub`):
// no picture, no script, no `on*`, no address that leaves the drawing.
// The gate reads the drawn block back for each (`scripts/check-md.mjs`).
// A diagram that will not parse stays its source.
import { useEffect, useRef, useState, type ReactNode } from "react";

import {renderMermaid} from "@/lib/mermaid-render";

function vars(at: Element) {
  const css = getComputedStyle(at);
  const v = (name: string) => css.getPropertyValue(name).trim();
  return {
    darkMode: css.colorScheme === "dark",
    background: v("--background"),
    fontFamily: v("--font-sans"),
    primaryColor: v("--muted"),
    primaryTextColor: v("--foreground"),
    primaryBorderColor: v("--muted-foreground"),
    secondaryColor: v("--fill"),
    tertiaryColor: v("--fill-strong"),
    lineColor: v("--muted-foreground"),
    textColor: v("--foreground"),
    noteBkgColor: v("--fill"),
    noteTextColor: v("--foreground"),
  };
}

/** The ground the block sits on, as a string that changes when it does:
    the app's theme, and the preview's own (`data-ground`). */
function useGround(at: React.RefObject<HTMLElement | null>): string {
  const read = () => `${document.documentElement.dataset.theme}/${at.current?.closest("[data-ground]")?.getAttribute("data-ground") ?? ""}`;
  const [ground, setGround] = useState(read);
  useEffect(() => {
    const look = () => setGround(read());
    const mo = new MutationObserver(look);
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    const preview = at.current?.closest("[data-ground]");
    if (preview) mo.observe(preview, { attributes: true, attributeFilter: ["data-ground"] });
    look();
    return () => mo.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return ground;
}

export function MermaidBlock({ code, children }: { code: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const ground = useGround(box);
  const [svg, setSvg] = useState<string | null>(null);
  useEffect(() => {
    if (box.current === null) return;
    const controller = new AbortController();
    void renderMermaid(code, vars(box.current), controller.signal).then(s => {
      if (!controller.signal.aborted) setSvg(s);
    });
    return () => controller.abort();
  }, [code, ground]);
  return svg === null ? (
    <div ref={box} data-mermaid="source">
      {children}
    </div>
  ) : (
    <div ref={box} data-mermaid="drawn" dangerouslySetInnerHTML={{ __html: svg }} />
  );
}
