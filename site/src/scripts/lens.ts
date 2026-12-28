// The next page opens from the link that was pressed. Without one (Back after a reload) it opens from the middle.
let at = { x: innerWidth / 2, y: innerHeight / 2 };
document.addEventListener('click', (e) => {
  const link = (e.target as Element).closest('a');
  if (!link) return;
  const { left, top, width, height } = link.getBoundingClientRect();
  at = { x: left + width / 2, y: top + height / 2 };
}, true);
document.addEventListener('astro:before-swap', (e) => {
  e.newDocument.documentElement.style.cssText = `--x:${at.x}px;--y:${at.y}px`;
});
