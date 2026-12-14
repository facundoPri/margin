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

- `src/config.ts` holds the production origin, stable release and source URLs.
- `src/components/Hero.astro` has an illustrative note with fixed conversions, working tasks,
  a theme toggle and click-to-copy answers. Two conversions play once and can be replayed.
  Reduced motion and script-free browsing show all results immediately. The website has no calculator or persistent storage.
- `src/components/Screens.astro` loads public 0.4 captures directly from `docs/screenshots/v0.4/`.
  The four sections use ordinary links. JavaScript tracks the current section while scrolling.
  Astro generates responsive WebP images. Open a screenshot for the full-resolution PNG.
- `src/components/Guide.astro` builds a sample Markdown note from the example inputs. Check the
  displayed answers with `margin-calc` when editing examples. The FAQ uses native disclosures.
- Keep the Download buttons linked to `config.downloadUrl` without a pinned tag, version or size.
- The three original ridge illustrations in `public/` are composed for phone, tablet and desktop.
  Host Grotesk and JetBrains Mono are local WOFF2 subsets with their licenses in `public/fonts/`.
  The hero entrance and button interactions use the local motion module from
  [Taste](https://github.com/Leonxlnx/taste-skill) 2.5.1, licensed in `public/assets/LICENSE-taste.txt`.
- `public/_headers` sets the content security policy. Keep scripts, fonts and styles on this origin.

## Isolated comparison build

From `site/`, run the following commands to publish only the comparison Worker.

```sh
npm run build:codex
npx wrangler deploy --config wrangler.codex.jsonc
```

This emits `.wrangler/codex/` with a robots meta tag and an X-Robots-Tag header set to
`noindex`. The custom domain is `margin-codex.apps.facundopri.com`. The standard build
still writes to `dist/` and keeps its own indexing policy.

## Icons and the social image

The landing uses a web-only take on the Rule icon in `public/margin.svg` and a pixel-aligned
favicon in `public/margin-small.svg`. The app bundle, touch icon and social image keep the
existing artwork. The script below does not generate the two web variants.

The app and generated assets use three sources.

- `assets/icon.svg`: the app icon.
- `assets/icon-small.svg`: its 16 and 32 px simplification.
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
Chrome or Chromium binary if needed. Commit the generated files.

## Production deployment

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
