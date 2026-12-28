import test from 'node:test';
import assert from 'node:assert/strict';
import { Trail, resist } from './delay.ts';

test('the picture is exactly as late as chosen', () => {
  const trail = new Trail();
  // A hand at 1 px per ms, on a 60 Hz screen with uneven frames
  let now = 0;
  for (let i = 0; i < 200; i++) trail.add((now += 16.7 + (i % 3) - 1), { x: now, y: 2 * now, angle: 0 });
  for (const ms of [0, 60, 69, 84, 200]) {
    assert.ok(Math.abs(trail.at(now - ms).x - (now - ms)) < 1e-6, `${ms} ms`);
    assert.ok(Math.abs(trail.at(now - ms).y - 2 * (now - ms)) < 1e-6);
  }
});

test('before the first and after the last frame it stays where it is', () => {
  const trail = new Trail();
  trail.add(100, { x: 5, y: 6, angle: 0.1 });
  assert.deepEqual(trail.at(0), { x: 5, y: 6, angle: 0.1 });
  assert.deepEqual(trail.at(999), { x: 5, y: 6, angle: 0.1 });
});

test('resistance is 1:1 inside, less outside, and never turns back', () => {
  assert.equal(resist(40, -100, 100), 40);
  let last = 100;
  for (const at of [110, 200, 1000]) {
    const now = resist(at, -100, 100);
    assert.ok(now > last && now < at);
    last = now;
  }
});
