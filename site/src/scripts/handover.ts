// The phone turns around as it comes into view, and shows the code.
import { calm, scene } from './clock.ts';
import { scroll } from 'motion';

scene('[data-turn]', (phone, { signal }) => {
  if (calm.matches) return;
  signal.addEventListener('abort', scroll((progress: number) => {
    phone.style.transform = `rotateY(${(1 - progress) * -180}deg)`;
  }, { target: phone.parentElement!, offset: ['start 0.95', 'center 0.55'] }));
});
