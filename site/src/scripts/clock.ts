// One clock for everything that moves. Import this before Motion: it takes over the browser's
// frame callback, and Motion keeps the one it finds when it loads.
import Tempus from 'tempus';
import Lenis from 'lenis';

Tempus.patch();

// Lives across pages. It turns itself off when the visitor asked for less motion.
const lenis = new Lenis({ anchors: true, stopInertiaOnNavigate: true });
Tempus.add(({ time }) => lenis.raf(time), { order: -1, label: 'scroll' });

export const calm = matchMedia('(prefers-reduced-motion: reduce)');

type Tools = {
  /** Ends listeners when the page changes */
  signal: AbortSignal;
  /** Runs before every frame is drawn, after everything that moves */
  frame: (draw: (time: number, passed: number) => void) => void;
};

/** Starts `start` on every page that has the element, and cleans up when the page changes. */
export function scene<E extends HTMLElement>(selector: string, start: (element: E, tools: Tools) => void) {
  let page: AbortController | undefined;
  document.addEventListener('astro:page-load', () => {
    page?.abort();
    const element = document.querySelector<E>(selector);
    if (!element) return;
    const { signal } = (page = new AbortController());
    start(element, {
      signal,
      frame: (draw) => signal.addEventListener('abort', Tempus.add((t) => draw(t.time, t.deltaTime), { order: 1, label: selector })!),
    });
  });
  document.addEventListener('astro:before-swap', () => page?.abort());
}
