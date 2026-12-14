# Margin website

The landing page for Margin: a static [Astro](https://astro.build) site served by Cloudflare as an
assets-only Worker (no adapter, no Worker script). Node 22.23.4 or later.

## Develop

```sh
npm --prefix site ci
npm --prefix site run dev       # http://localhost:4321
npm --prefix site run build     # writes site/dist
npm --prefix site run preview   # serves site/dist
```

- `src/config.ts` holds the displayed version, the download link, the releases repository and `sourceRepo`. While
  `sourceRepo` is `null` the page links only to the releases repository. Set it to the code
  repository's URL to show the "Source on GitHub" links and the open-source wording. Update the version on each stable release.
- `src/components/Features.astro` imports the README captures from `docs/screenshots/v0.4/`.
  Astro builds responsive WebP copies. Update the imports and alt text when the captures change.
- The annotations use a local Latin subset of Caveat Medium from Fontsource.
  Its SIL Open Font License is in `public/fonts/Caveat-OFL.txt`.
- `public/_headers` sets the Content Security Policy. Every script and stylesheet is an external
  file, so the policy allows no inline code. Inline `style` attributes or inline scripts would be
  blocked: keep styles in `src/styles/global.css`.

## Icons and the social image

All icon files come from three drawn sources:

- `assets/icon.svg`: the app icon.
- `assets/icon-small.svg`: its 16 and 32 px simplification, also used as the favicon.
- `assets/menubar.svg`: the menu bar template glyph.

After changing any of them, run from the repository root:

```sh
scripts/make-icon.sh
```

It writes:

```
assets/AppIcon.icns                   the app icon
assets/MenuBarTemplate.png, @2x       menu bar glyph at 18 and 36 px
site/public/favicon.svg               a copy of the small version
site/public/favicon-32.png            browser tab fallback
site/public/apple-touch-icon.png      180 px, iOS home screen
site/public/og.png                    1280x640 social image, scripts/og.html
                                      screenshotted with headless Chrome
```

It needs the Xcode command line tools (swiftc, iconutil) and Google Chrome; set `CHROME` to another
Chrome or Chromium binary if needed. Commit the generated files. The header also imports the full SVG directly.

## Deploy

Wrangler must be logged in to the Cloudflare account once: `npx --prefix site wrangler login`.
Then, from the repository root:

```sh
npm --prefix site ci && npm --prefix site run deploy
```

`deploy` runs `astro build && wrangler deploy`, which uploads `site/dist` to the Worker named
`margin` (see `wrangler.jsonc`). Unknown paths get `404.html`. The Worker answers only at its
Custom Domain, https://margin.apps.facundopri.com; its `workers.dev` and preview addresses are
off. [docs/apps-subdomain.md](../docs/apps-subdomain.md) explains the `apps.facundopri.com` setup.
`robots.txt` and `sitemap.xml` are generated from `siteUrl` in `src/config.ts`.

## Astra experiment

Run `npm run build:astra` in `site/` to build into `.astro/astra` with a robots meta tag and
an `X-Robots-Tag` header set to `noindex`. Only this output belongs on the separate preview
Worker. Publish it with `npx wrangler deploy --config wrangler.astra.jsonc`.
The regular build and production Worker still use `dist/`.
