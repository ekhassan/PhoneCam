import { fonts } from '../../lib/design.ts';

export const getStaticPaths = () => Object.keys(fonts).map((name) => ({ params: { name } }));
export const GET = ({ params }: { params: { name: string } }) => new Response(new Uint8Array(fonts[params.name]));
