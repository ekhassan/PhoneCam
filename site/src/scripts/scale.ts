/** Shows a slider's value: the lit lines, the number, and the mark that matches */
export function show(input: HTMLInputElement) {
  const box = input.closest('[data-scale]');
  if (!box) return;
  const { min, max, value } = input;
  input.style.setProperty('--p', `${((+value - +min) / (+max - +min)) * 100}%`);
  box.querySelector('output')!.textContent = (+value).toFixed(+input.step < 1 ? 1 : 0) + input.dataset.unit;
  for (const mark of box.querySelectorAll('button')) mark.setAttribute('aria-pressed', String(mark.value === value));
}

document.addEventListener('input', ({ target }) => target instanceof HTMLInputElement && show(target));
document.addEventListener('click', ({ target }) => {
  const mark = (target as Element).closest<HTMLButtonElement>('[data-scale] button');
  const input = mark?.closest('[data-scale]')!.querySelector('input');
  if (!mark || !input) return;
  input.value = mark.value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
});
