// The way of one picture, tied to the scroll position: it stops when the visitor stops.
import { calm, scene } from './clock.ts';
import { scroll } from 'motion';

scene('[data-journey]', (journey, { signal }) => {
  if (calm.matches) return;
  const lit = journey.querySelector<HTMLElement>('[data-lit]')!;
  const number = journey.querySelector('[data-number]')!;
  const parts = [...journey.querySelectorAll<HTMLElement>('[data-part]')];
  const all = +parts.at(-1)!.dataset.part!;
  const reach = +lit.dataset.lit!;
  signal.addEventListener('abort', scroll((progress: number) => {
    const ms = Math.min(progress * 1.12, 1) * all; // a moment to look at the result
    lit.style.clipPath = `inset(0 ${100 - (ms / reach) * 100}% 0 0)`;
    number.textContent = String(Math.round(ms));
    const now = parts.findIndex((p) => ms <= +p.dataset.part!);
    parts.forEach((p, i) => p.toggleAttribute('data-now', i === now));
    journey.toggleAttribute('data-done', ms === all);
  }, { target: journey, offset: ['start start', 'end end'] }));
});
