import { room } from '../lib/design.ts';

export const GET = async () => new Response(new Uint8Array(await room()), { headers: { 'Content-Type': 'image/webp' } });
