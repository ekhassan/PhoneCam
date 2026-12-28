export type Spot = { x: number; y: number; angle: number };

/** Remembers where the phone was, so that OBS can show it exactly that long ago. */
export class Trail {
  #spots: (Spot & { time: number })[] = [];

  add(time: number, spot: Spot) {
    this.#spots.push({ ...spot, time });
    while (this.#spots[1]?.time < time - 1000) this.#spots.shift();
  }

  /** The spot at a time, between the two nearest frames */
  at(time: number): Spot {
    const next = this.#spots.findIndex((s) => s.time >= time);
    const b = this.#spots.at(next)!; // -1, so later than everything: the last one
    const a = this.#spots[next - 1] ?? b;
    const part = b.time > a.time ? (time - a.time) / (b.time - a.time) : 1;
    const between = (from: number, to: number) => from + (to - from) * Math.min(part, 1);
    return { x: between(a.x, b.x), y: between(a.y, b.y), angle: between(a.angle, b.angle) };
  }
}

/** Past the edge, things follow less and less instead of stopping */
export function resist(value: number, min: number, max: number, room = 160) {
  const edge = Math.min(Math.max(value, min), max);
  const over = value - edge;
  return edge + (over * room * 0.55) / (room + 0.55 * Math.abs(over));
}
