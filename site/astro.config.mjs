// @ts-check
import { defineConfig } from 'astro/config';
import { config } from './src/config.ts';

// Static output only: Cloudflare serves dist/ as Workers static assets
// (see wrangler.jsonc), so no adapter is needed.
export default defineConfig({
  output: 'static',
  site: config.siteUrl ?? undefined,
  build: {
    // Keep every style in an external file so public/_headers can ship a
    // CSP without 'unsafe-inline'.
    inlineStylesheets: 'never',
  },
  // Same for scripts: Vite would inline a small bundled script.
  // The screenshots are read from ../docs/screenshots, outside the site folder.
  vite: { build: { assetsInlineLimit: 0 }, server: { fs: { allow: ['..'] } } },
  devToolbar: { enabled: false },
});
