// The playable first screen: the phone films the room, and OBS shows it late.
import { calm, scene } from './clock.ts';
import { animate, motionValue } from 'motion';
import { Trail, resist, type Spot } from './delay.ts';

scene('[data-stage]', (stage, { signal, frame }) => {
  const part = <E extends HTMLElement>(name: string) => stage.querySelector<E>(`[data-${name}]`)!;
  const [phone, ghost, monitor, hint] = ['phone', 'ghost', 'monitor', 'hint'].map((n) => part(n));
  const [glass, obs] = [part<HTMLCanvasElement>('glass'), part<HTMLCanvasElement>('obs')];
  const before = document.createElement('canvas'); // the last finished picture in OBS
  const delay = stage.querySelector<HTMLInputElement>('[name=delay]')!;
  const picture = stage.querySelector('img')!;
  const style = getComputedStyle(stage);
  const view = +style.getPropertyValue('--view');
  const frameColour = getComputedStyle(monitor).backgroundColor;

  // Where the phone is, counted from where it rests
  const x = motionValue(0), y = motionValue(0);
  const trail = new Trail();
  let angle = 0;

  // Sizes, all in stage pixels
  let width = 1, height = 1, rest = { x: 0, y: 0 }, reach = { x: 0, up: 0, down: 0 };
  let screen = { x: 0, y: 0, w: 1, h: 1, all: 1, round: 0 };
  let stale = true;
  const measure = () => {
    width = stage.clientWidth;
    height = (width * 9) / 16;
    rest = { x: phone.offsetLeft, y: phone.offsetTop };
    const half = (view * height) / 2;
    reach = { x: rest.x - (view * width) / 2, up: rest.y - half, down: height - half - rest.y };
    screen = { x: monitor.offsetLeft, y: monitor.offsetTop, w: obs.clientWidth, h: obs.clientHeight, all: monitor.offsetHeight, round: parseFloat(getComputedStyle(monitor).borderRadius) };
    for (const c of [glass, obs]) {
      const sharp = Math.min(devicePixelRatio, 2);
      c.width = c.clientWidth * sharp;
      c.height = c.clientHeight * sharp;
    }
    stale = true;
  };
  const sizes = new ResizeObserver(measure);
  sizes.observe(stage);
  signal.addEventListener('abort', () => sizes.disconnect());
  picture.decode().then(() => (stale = true), () => {});

  /** How much the phone looks at the monitor instead of past it, 0 to 1 */
  const facing = (at: Spot) => Math.min(Math.max((rest.y + at.y - screen.y) / (width * 0.1), 0), 1);

  /** Draws what a phone at this spot sees */
  function film(canvas: HTMLCanvasElement, at: Spot) {
    const c = canvas.getContext('2d')!;
    const inside = (v: number, min: number, max: number) => Math.min(Math.max(v, min), max);
    const tunnel = facing(at);
    // In front of the monitor it steps back, until the whole screen is in the picture
    const seen = view * (1 + 0.75 * tunnel);
    const scale = canvas.width / (seen * width);
    c.resetTransform();
    c.globalAlpha = 1;
    c.translate(canvas.width / 2, canvas.height / 2);
    c.scale(scale, scale);
    c.rotate(-at.angle);
    // Never past the walls of the room
    const middle = (v: number, all: number) => inside(v, (seen * all) / 2, all - (seen * all) / 2);
    c.translate(-middle(rest.x + at.x, width), -middle(rest.y + at.y, height));
    c.drawImage(picture, 0, 0, width, height);
    // The monitor is in the picture too, and the picture is on the monitor, and so on
    if (!tunnel) return;
    c.globalAlpha = tunnel;
    c.fillStyle = frameColour;
    c.beginPath();
    c.roundRect(screen.x - 8, screen.y - 8, screen.w + 16, screen.all + 8, screen.round);
    c.fill();
    c.drawImage(before, screen.x, screen.y, screen.w, screen.h);
  }

  let last: Spot = { x: 0, y: 0, angle: 0 }, lastLate = last;
  const same = (a: Spot, b: Spot) => a.x === b.x && a.y === b.y && a.angle === b.angle;
  frame((time, passed) => {
    // A phone that is carried sideways leans a little, and its picture with it
    const speed = (x.get() - last.x) / Math.max(passed, 1);
    const lean = calm.matches ? 0 : Math.min(Math.max(speed * 0.05, -0.12), 0.12);
    angle += (lean - angle) * (1 - Math.exp(-passed / 90));
    if (Math.abs(angle) < 1e-4) angle = 0;

    const now = { x: x.get(), y: y.get(), angle };
    trail.add(time, now);
    const late = trail.at(time - +delay.value);
    if (!stale && !facing(late) && same(now, last) && same(late, lastLate)) return;
    if (!picture.complete || !picture.naturalWidth) return;

    const place = (s: Spot) => `translate(${s.x}px,${s.y}px) rotate(${s.angle}rad)`;
    phone.style.transform = place(now);
    ghost.style.transform = place(late);
    ghost.style.opacity = String(Math.min(Math.hypot(now.x - late.x, now.y - late.y) / 24, 1));
    if (facing(now) || facing(late)) {
      before.width = obs.width;
      before.height = obs.height;
      before.getContext('2d')!.drawImage(obs, 0, 0);
    }
    film(obs, late);
    film(glass, now);
    [last, lastLate, stale] = [now, late, false];
  });

  const home = (speed = { x: 0, y: 0 }) => {
    for (const [value, velocity] of [[x, speed.x], [y, speed.y]] as const) {
      if (calm.matches) value.jump(0);
      // visualDuration, because Motion ignores the speed of the hand with a plain duration
      else animate(value, 0, { type: 'spring', visualDuration: 0.45, bounce: 0.2, velocity });
    }
  };
  const move = (toX: number, toY: number) => {
    x.set(resist(toX, -reach.x, reach.x));
    y.set(resist(toY, -reach.up, reach.down));
  };

  let grip: { id: number; x: number; y: number } | undefined;
  let hand = { x: 0, y: 0, time: 0, speed: { x: 0, y: 0 } };
  const on = <K extends keyof HTMLElementEventMap>(type: K, act: (e: HTMLElementEventMap[K]) => void) =>
    phone.addEventListener(type, act, { signal });
  on('pointerdown', (e) => {
    if (grip || e.button) return;
    x.stop(); // caught in flight
    y.stop();
    phone.setPointerCapture(e.pointerId);
    phone.toggleAttribute('data-held', true);
    hint.style.opacity = '0';
    grip = { id: e.pointerId, x: x.get() - e.clientX, y: y.get() - e.clientY };
    hand = { x: e.clientX, y: e.clientY, time: e.timeStamp, speed: { x: 0, y: 0 } };
  });
  on('pointermove', (e) => {
    if (e.pointerId !== grip?.id) return;
    move(grip.x + e.clientX, grip.y + e.clientY);
    const passed = Math.max(e.timeStamp - hand.time, 8) / 1000;
    hand = { x: e.clientX, y: e.clientY, time: e.timeStamp, speed: { x: (e.clientX - hand.x) / passed, y: (e.clientY - hand.y) / passed } };
  });
  const letGo = (e: PointerEvent) => {
    if (e.pointerId !== grip?.id) return;
    grip = undefined;
    phone.toggleAttribute('data-held', false);
    // A hand that stopped before letting go doesn't throw
    home(e.type === 'pointerup' && e.timeStamp - hand.time < 50 ? hand.speed : undefined);
  };
  on('pointerup', letGo);
  on('pointercancel', letGo);

  const KEYS: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
  on('keydown', (e) => {
    const way = KEYS[e.key];
    if (e.key === 'Escape') home();
    if (!way) return;
    e.preventDefault();
    hint.style.opacity = '0';
    const [toX, toY] = [x.get() + way[0] * 24, y.get() + way[1] * 24];
    if (Math.abs(toX) <= reach.x && toY >= -reach.up && toY <= reach.down) move(toX, toY);
  });
  on('blur', () => grip || home());

  // Once per visit, the phone lands on the monitor
  measure();
  if (!calm.matches && !sessionStorage.landed) {
    sessionStorage.landed = 1;
    x.jump(width * 0.14);
    y.jump(-reach.up);
    home();
  }
  phone.toggleAttribute('data-live', true);
});
