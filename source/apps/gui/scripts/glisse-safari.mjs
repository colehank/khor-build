// Bounded corrections to the pinned DOM-backdrop renderer. Keep its scene,
// texture pool and passes; the compositor keeps the live blurred center.
export const safariReplacements=[
 ['const transparent = (colour) => colour === "transparent" || /,\\s*0\\)$|\\/\\s*0\\)$/.test(colour);',
  'const transparent = (colour) => colour === "transparent" || /(?:^rgba?\\([^,]+,[^,]+,[^,]+,|\\/)\\s*(?:0(?:\\.0*)?|\\.0+)%?\\s*\\)$/.test(colour);'],
 [`const visit = (element, alpha) => {
		const style = getComputedStyle(element);
		if (style.display === "none" || element.classList.contains("lg-drawn")) return;
		alpha *= parseFloat(style.opacity) || 0;
		if (alpha <= 0) return;
		const shown = style.visibility !== "hidden";
		if (shown) boxes$1(element, style, alpha, changed, pieces);
		if (element instanceof SVGSVGElement) return;
		for (const child of element.childNodes) if (child instanceof Element) visit(child, alpha);
		else if (shown && child instanceof Text) text(child, element, style, alpha, pen, pieces);
	};
	visit(made.source, 1);`,
 `const visit = (element, alpha, clips) => {
		const style = getComputedStyle(element);
		if (style.display === "none" || element.classList.contains("lg-drawn")) return;
		alpha *= parseFloat(style.opacity) || 0;
		if (alpha <= 0) return;
		const shown = style.visibility !== "hidden";
		const first = pieces.length;
		if (shown) boxes$1(element, style, alpha, changed, pieces);
		for (let i = first; i < pieces.length; i++) pieces[i].clips = clips;
		if (element instanceof SVGSVGElement) return;
		const x = /^(hidden|clip|scroll|auto)$/.test(style.overflowX);
		const y = /^(hidden|clip|scroll|auto)$/.test(style.overflowY);
		// The scene's outer rectangle is already clipped by paintInto.
		const inside = element !== made.source && (x || y) ? [...clips, {element, x, y,
			radius: parseFloat(style.borderTopLeftRadius) || 0}] : clips;
		for (const child of element.childNodes) if (child instanceof Element) visit(child, alpha, inside);
		else if (shown && child instanceof Text) {
			const first = pieces.length;
			text(child, element, style, alpha, pen, pieces);
			for (let i = first; i < pieces.length; i++) pieces[i].clips = inside;
		}
	};
	visit(made.source, 1, []);`],
 [`	made.key = key;
}
function readable(media)`,
 `	// One measurement per clipping ancestor per scene frame, shared by all
	// of its text/media pieces. No new observer or animation loop.
	const clips = new Map();
	made.clips = made.pieces.map(piece => (piece.clips ?? []).map(clip => {
		let box = clips.get(clip.element);
		if (!box) {
			const node = clip.element, rect = node.getBoundingClientRect();
			const sx = node.offsetWidth ? rect.width / node.offsetWidth : 1;
			const sy = node.offsetHeight ? rect.height / node.offsetHeight : 1;
			box = {x: rect.left + node.clientLeft * sx, y: rect.top + node.clientTop * sy,
				width: node.clientWidth * sx, height: node.clientHeight * sy,
				clipX: clip.x, clipY: clip.y, radius: clip.radius * Math.min(sx, sy)};
			clips.set(node, box);
			key += '|clip:' + [box.x, box.y, box.width, box.height].map(n => n.toFixed(2)).join(',');
		}
		return box;
	}));
	made.key = key;
}
function readable(media)`],
 [`			pen.globalAlpha = piece.alpha;
			piece.paint(pen, box);`,
 `			const clips = made.clips[i];
			if (!clips.length) {
				pen.globalAlpha = piece.alpha;
				piece.paint(pen, box);
				return;
			}
			let left = from.left, top = from.top, right = from.right, bottom = from.bottom;
			for (const clip of clips) {
				if (clip.clipX) {left = Math.max(left, clip.x); right = Math.min(right, clip.x + clip.width);}
				if (clip.clipY) {top = Math.max(top, clip.y); bottom = Math.min(bottom, clip.y + clip.height);}
			}
			if (right <= left || bottom <= top || box.right <= left || box.left >= right || box.bottom <= top || box.top >= bottom) return;
			pen.save();
			pen.beginPath(); pen.rect(left, top, right - left, bottom - top); pen.clip();
			for (const clip of clips) if (clip.radius > 0 && clip.clipX && clip.clipY) {
				rounded(pen, clip, clip.radius); pen.clip();
			}
			pen.globalAlpha = piece.alpha;
			piece.paint(pen, box);
			pen.restore();`],
];

// Previous whole-face workaround, retained only to upgrade/reproduce that exact revision.
export const wholeFaceReplacements=[
 ['colour = seen * min(lens.b, lens.a);','colour = seen * lens.a;'],
 ['glass.prepend(layer);\n\t\t\t\tglass.setAttribute("data-drawn", "");\n\t\t\t\tmade.lenses.add(drawn);',
  'glass.prepend(layer);\n\t\t\t\tglass.setAttribute("data-drawn", "whole");\n\t\t\t\tmade.lenses.add(drawn);'],
];

export function safariSource(source){
 for(const [before,after]of safariReplacements){
  if(source.split(before).length!==2)throw Error('Glisse Safari patch context is not unique: '+before.slice(0,80));
  source=source.replace(before,after);
 }
 return source;
}
