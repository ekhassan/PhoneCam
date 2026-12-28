// One set of camera settings, shown by the PC app and by OBS. A change in one moves the other.
import { scene } from './clock.ts';
import { show } from './scale.ts';

scene('[data-knobs]', (knobs, { signal }) => {
  const set = (name: string, value: string | boolean) => {
    knobs.style.setProperty(`--${name}`, name === 'mirror' ? (value ? '-1' : '1') : String(+value));
    for (const input of knobs.querySelectorAll<HTMLInputElement>(`[name=${name}]`)) {
      if (typeof value === 'boolean') input.checked = value;
      else input.value = value;
      show(input);
    }
    for (const button of knobs.querySelectorAll<HTMLButtonElement>(`button[data-set=${name}]`)) {
      button.setAttribute('aria-pressed', String(button.value === value));
    }
  };
  knobs.addEventListener('input', ({ target }) => {
    const input = target as HTMLInputElement;
    set(input.name, input.type === 'checkbox' ? input.checked : input.value);
  }, { signal });
  knobs.addEventListener('click', ({ target }) => {
    const button = (target as Element).closest<HTMLButtonElement>('button[data-set]');
    if (button) set(button.dataset.set!, button.value);
  }, { signal });
});
