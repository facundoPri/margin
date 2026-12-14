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

- `src/config.ts` holds the version and zip size the page names, the download link and the two
  repositories. Change `version` and `downloadSize` with each stable release.
- `src/data/notes.ts` holds every note and sum the page shows. Each result is the app's own output
  (`margin_calc::Calculator::evaluate_text`): change a line there only together with its result.
- `src/components/Shortcuts.astro` and `Features.astro` import four of the README's captures from
  `docs/screenshots/v0.4/` (`hero-light`, `palette`, `browser`, `settings`). Astro writes WebP
  copies at build time. New captures mean changing those imports and their alt text.
- `public/_headers` sets the Content Security Policy. Every script and stylesheet is an external
  file, so the policy allows no inline code. Inline `style` attributes or inline scripts would be
  blocked: sizes and positions are classes in `src/styles/site.css`.

## The design kit and the fonts

The page is built on the layout, motion and section rules of
[taste-skill](https://github.com/Leonxlnx/taste-skill) 2.5.1 (MIT; the licence is
`public/assets/LICENSE.txt`). Its files are in `public/assets/`, served as they came: never edit
them. A newer kit version replaces all of them at once. What the page adds is in two places:

- `public/enter.js`: a few lines that run before the first paint, so the hero's words wait for
  their entrance instead of flashing. The kit ships them as an inline script; here they are a file,
  because the policy allows no inline script.
- `src/styles/site.css`: the palette and type tokens, and everything inside a visual (the drawn
  Margin windows, the hero's collage, the sums table).

The two faces, Chivo and Chivo Mono (SIL Open Font License, the texts are beside them), are the
Latin subsets from Google Fonts, served from `public/fonts/` for a year. Give a replaced font file a
new name.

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
Chrome or Chromium binary if needed. Commit the generated files. The page refers to the icon only
through these generated files.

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

## The preview Worker

`wrangler.fable.jsonc` describes a second Worker, `margin-landing-fable`, at
https://margin-fable.apps.facundopri.com, for looking at a redesign before it replaces the
production page. From `site/`:

```sh
npm run build:fable && npx wrangler deploy --config wrangler.fable.jsonc
```

`build:fable` writes `.astro/fable` (never `dist/`) with a robots `noindex` tag on every page and
an `X-Robots-Tag: noindex` header. The production Worker and its `dist/` folder are not involved.
