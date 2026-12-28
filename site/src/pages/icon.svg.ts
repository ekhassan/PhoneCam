import { css, symbol } from '../lib/design.ts';

const { viewBox, body } = symbol('app-1');
const tokens = css.match(/:root\{[^}]*\}/)![0];
export const GET = () =>
  new Response(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${viewBox}"><style>${tokens}svg{--ib:var(--hue-600);--ig:var(--hue-25);--im:var(--hue-300)}</style><rect x="14" y="14" width="80" height="80" rx="18.400" fill="var(--ib)"/>${body}</svg>`,
    { headers: { 'Content-Type': 'image/svg+xml' } },
  );
