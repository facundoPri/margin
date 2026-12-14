import type { APIRoute } from 'astro';
import { config } from '../config';

// The site has one page; the sitemap exists once the canonical origin is set.
export const GET: APIRoute = () => {
  if (!config.siteUrl) return new Response(null, { status: 404 });
  const home = new URL('/', config.siteUrl).href;
  const xml = `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>${home}</loc></url>
</urlset>
`;
  return new Response(xml, { headers: { 'Content-Type': 'application/xml; charset=utf-8' } });
};
