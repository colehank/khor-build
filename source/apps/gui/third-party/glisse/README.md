# Glisse

- Package: `glisse@1.0.2`, pinned in package-lock.json.
- Source: https://github.com/0kzh/glisse
- Skill: https://github.com/0kzh/glisse/tree/main/skills/glisse
- License: MIT; built assets include `licenses/glisse/LICENSE`.

Khor uses the published `Glass` and `Button` components for the floating conversation controls. Glisse owns material, refraction, rim drawing and optical lifecycle. There is no shader fork or additional Khor snapshot/render engine. The existing scrolling viewport is marked `data-glisse-backdrop` before the controls mount; media remains same-origin through Khor's existing attachment paths.

Khor supplies shared type/accent tokens and accessible foreground/fill mappings through public material properties. The custom multiline editor remains Khor's (Glisse does not provide a textarea). The back button retains the terminal deck's token-based geometry; its material and press feedback come from Glisse. Other application controls retain their existing implementation.

Glisse selects native filtering or WebGL by browser and backdrop. It still performs its own drawing and caching. Browser timings are measured observations, not physical-device GPU/frame-rate or energy guarantees.
