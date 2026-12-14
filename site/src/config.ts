/**
 * Site-wide settings. Everything public about where Margin lives is here.
 */
export const config = {
  version: '0.4.1',
  /** Latest stable release page; betas are pre-releases and never "latest". */
  downloadUrl: 'https://github.com/facundoPri/margin-releases/releases/latest',
  /** The public repository that holds the release downloads. */
  releasesRepo: 'https://github.com/facundoPri/margin-releases',
  /**
   * The source code repository. Leave null while it is private.
   * Setting it (e.g. 'https://github.com/facundoPri/margin') shows the
   * "Source on GitHub" links and the open-source wording with `license`.
   */
  sourceRepo: 'https://github.com/facundoPri/margin' as string | null,
  /** Shown next to the source link once `sourceRepo` is set. */
  license: 'MIT',
  /**
   * The canonical origin, e.g. 'https://margin.example.com'. When set, the
   * page gets a canonical link and absolute share-image URLs.
   */
  siteUrl: 'https://margin.apps.facundopri.com' as string | null,
} as const;
