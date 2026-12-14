// Keep the comparison build and its indexing policy out of the production asset directory.
import { writeFile, readFile } from 'node:fs/promises';
import { build } from 'astro';

process.env.MARGIN_PREVIEW = '1';
const outDir = './.wrangler/codex';
await build({ outDir });
const html = await readFile(outDir + '/index.html', 'utf8');
if (!html.includes('name="robots" content="noindex"')) throw new Error('Missing preview robots meta');
const headers = await readFile(outDir + '/_headers', 'utf8');
const previewHeaders = headers.replace(/^\/\*$/m, '/*\n  X-Robots-Tag: noindex');
if (headers === previewHeaders) throw new Error('Missing wildcard header rule');
await writeFile(outDir + '/_headers', previewHeaders);
