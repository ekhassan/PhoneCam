// Everything about the look comes from the design system. Change it there, never here.
import source from '../../../design/design-system.html?raw';
import sharp from 'sharp';

const fontFace = /@font-face\{font-family:"([^"]+)";font-weight:(\d+);src:url\(data:font\/woff2;base64,([^)"']+)\)/g;

export const url = (path: string) => import.meta.env.BASE_URL + path;

/** The three fonts, by file name */
export const fonts = Object.fromEntries(
  [...source.matchAll(fontFace)].map(([, family, weight, data]) => [
    `${family.replaceAll(' ', '')}-${weight}`,
    Buffer.from(data, 'base64'),
  ]),
);

/** The parts between @site and @end: colours, corners, curves, and the shared controls */
export const css =
  '@layer theme, base, components, utilities;@layer components{' +
  [...source.matchAll(/\/\* @site[^*]*\*\/([\s\S]*?)\/\* @end \*\//g)]
    .map(([, part]) =>
      part.replace(fontFace, (_, family, weight) =>
        `@font-face{font-display:swap;font-family:"${family}";font-weight:${weight};src:url(${url(`fonts/${family.replaceAll(' ', '')}-${weight}.woff2`)})`),
    )
    .join('') +
  '}';

/** One drawing: an icon, the app icon, or the room */
export function symbol(id: string) {
  const found = source.match(new RegExp(`<symbol id="${id}" viewBox="([^"]+)"[^>]*>([\\s\\S]*?)</symbol>`));
  if (!found) throw new Error(`The design system has no drawing "${id}"`);
  return { viewBox: found[1], body: found[2] };
}

let drawn: Promise<Buffer> | undefined;
/** The room as one picture, because its blur is too slow to draw live */
export function room() {
  const { viewBox, body } = symbol('scene');
  const width = 2400;
  drawn ??= sharp(Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="${viewBox}" width="${width}">${body}</svg>`))
    .webp({ quality: 72 })
    .toBuffer();
  return drawn;
}
