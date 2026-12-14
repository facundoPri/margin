/**
 * Site-wide settings. Everything public about where Margin lives is here.
 */
export const config = {
  /** The stable version the page names. Change it with each stable release. */
  version: '0.4.1',
  /** The size of that release's zip, as GitHub lists it. */
  downloadSize: '8.6 MB',
  /** Latest stable release page; betas are pre-releases and never "latest". */
  downloadUrl: 'https://github.com/facundoPri/margin-releases/releases/latest',
  /** The public repository that holds the release downloads. */
  releasesRepo: 'https://github.com/facundoPri/margin-releases',
  /** The source code repository. */
  sourceRepo: 'https://github.com/facundoPri/margin',
  license: 'MIT',
  /** The canonical origin: the canonical link, the share image and the sitemap use it. */
  siteUrl: 'https://margin.apps.facundopri.com',
  /**
   * A preview build (`npm run build:fable`) sets MARGIN_SITE_NOINDEX=1: every page then carries
   * a robots noindex tag. The production build never sets it.
   */
  noindex: process.env.MARGIN_SITE_NOINDEX === '1',
} as const;
