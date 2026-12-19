type Box = Pick<DOMRect, "left" | "top" | "right" | "bottom" | "width" | "height">;

function withHole(frame: Box, area: Box, radius: number): string {
  // Preserve subpixel coordinates: decimal rounding can expose a full device pixel
  // when a transformed SDK panel and its camera share an edge.
  const n = (value: number) => String(value);
  const x = area.left - frame.left, y = area.top - frame.top;
  const r = area.right - frame.left, b = area.bottom - frame.top;
  const c = Math.min(radius, area.width / 2, area.height / 2);
  const a = `A ${n(c)} ${n(c)} 0 0 1`;
  return `path(evenodd, "M 0 0 H ${n(frame.width)} V ${n(frame.height)} H 0 Z M ${n(x + c)} ${n(y)} H ${n(r - c)} ${a} ${n(r)} ${n(y + c)} V ${n(b - c)} ${a} ${n(r - c)} ${n(b)} H ${n(x + c)} ${a} ${n(x)} ${n(b - c)} V ${n(y + c)} ${a} ${n(x + c)} ${n(y)} Z")`;
}

/** A windowed native scanner paints beneath the WebView. Clear only the
 * rounded finder region in the app, scrim and sheet backgrounds. The
 * modal and its buttons retain their ordinary paint and hit testing. */
export function revealPairingCamera(area: HTMLElement): () => void {
  const sheet = area.closest<HTMLElement>("[data-join-sheet]");
  const app = document.getElementById("root");
  // SDK tasks keep their paint and scrim outside the form's content node.
  // The native camera must clear those actual paint owners, not the form.
  const paper = sheet?.closest<HTMLElement>('.lg-sheet-panel,.lg-modal-card') ?? sheet;
  const scrim = paper?.previousElementSibling;
  if (!sheet || !paper || !app || !(scrim instanceof HTMLElement) || !scrim.matches("[data-scrim],.lg-sheet-scrim,.lg-dialog-scrim")) return () => {};

  // The SDK's pseudo-element owns its rim. Keep the native camera's opaque
  // paper on a separate noninteractive paint plane with this same lifetime.
  const paint=document.createElement('div');
  paint.setAttribute('data-pairing-camera-paper-plane','');
  paint.setAttribute('aria-hidden','true');
  paper.prepend(paint);
  const layers = [app, scrim, paper];
  const update = () => {
    const hole = area.getBoundingClientRect();
    const radius = parseFloat(getComputedStyle(area).borderTopLeftRadius) || 0;
    for (const layer of layers) {
      const frame = layer === paper ? paint.getBoundingClientRect() : layer.getBoundingClientRect();
      // SVG paths and transformed boxes rasterize independently. Keep the paper's
      // opening inside the camera by one physical pixel so its edge cannot
      // reveal the underlying app between those two raster boundaries.
      const edge = layer === paper ? 1 / devicePixelRatio : 0;
      const aperture = {left:hole.left+edge,top:hole.top+edge,right:hole.right-edge,bottom:hole.bottom-edge,width:hole.width-2*edge,height:hole.height-2*edge};
      const clip = withHole(frame, aperture, Math.max(0,radius-edge));
      if (layer.style.getPropertyValue("--pairing-camera-clip") !== clip) {
        layer.style.setProperty("--pairing-camera-clip", clip);
      }
    }
  };
  let frame = 0;
  const schedule = () => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      update();
      if (paper.getAnimations().some(animation => animation.playState === "running")) schedule();
    });
  };
  const observed = new ResizeObserver(schedule);
  for (const element of [area, ...layers]) observed.observe(element);
  const motion = new MutationObserver(schedule);
  motion.observe(sheet, { attributes: true, attributeFilter: ["style", "data-detent", "data-sheet-pulling"] });
  if(paper!==sheet)motion.observe(paper,{attributes:true,attributeFilter:['style','data-dragging']});
  const viewport = window.visualViewport;
  viewport?.addEventListener("resize", schedule);
  viewport?.addEventListener("scroll", schedule);
  update();
  schedule();
  document.documentElement.setAttribute("data-pairing-camera", "");
  paper.setAttribute("data-pairing-camera-paper", "");
  paper.setAttribute("data-camera-through", "");
  scrim.setAttribute("data-pairing-camera-scrim", "");
  return () => {
    cancelAnimationFrame(frame);
    observed.disconnect();
    motion.disconnect();
    viewport?.removeEventListener("resize", schedule);
    viewport?.removeEventListener("scroll", schedule);
    document.documentElement.removeAttribute("data-pairing-camera");
    paper.removeAttribute("data-pairing-camera-paper");
    paper.removeAttribute("data-camera-through");
    scrim.removeAttribute("data-pairing-camera-scrim");
    paint.remove();
    for (const layer of layers) layer.style.removeProperty("--pairing-camera-clip");
  };
}
