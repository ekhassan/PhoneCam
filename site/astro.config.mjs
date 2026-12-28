import { defineConfig } from 'astro/config';
import tailwindcss from '@tailwindcss/vite';

export default defineConfig({
  // GitHub Pages says where the site lives. Without that, as on this PC, it is the home page.
  site: process.env.SITE_ORIGIN || 'https://ekhassan.github.io',
  base: `${process.env.SITE_BASE ?? ''}/`,
  trailingSlash: 'always',
  devToolbar: { enabled: false },
  build: { inlineStylesheets: 'always' },
  vite: { plugins: [tailwindcss()], build: { license: { fileName: 'licences.md' } } },
});
