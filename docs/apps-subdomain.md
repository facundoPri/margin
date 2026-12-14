# Apps under apps.facundopri.com

Each app's website lives at `<app>.apps.facundopri.com`; Margin's is `margin.apps.facundopri.com`. There is no page at `apps.facundopri.com` itself.

To add another app:
1. Deploy its site as a Cloudflare Worker in the same Cloudflare account as the `facundopri.com` zone (static sites can be assets-only, like `site/wrangler.jsonc`).
2. Add the hostname as a Custom Domain in that Worker's Wrangler config, and turn off the `workers.dev` and preview addresses:
   ```jsonc
   "routes": [{ "pattern": "<app>.apps.facundopri.com", "custom_domain": true }],
   "workers_dev": false,
   "preview_urls": false
   ```
3. Make sure no DNS record exists yet for that hostname, then deploy (`wrangler deploy`). Cloudflare creates the DNS record and a certificate for the hostname. The free Universal certificate covers only one level below `facundopri.com`, so the Custom Domain's own certificate is what serves `<app>.apps.facundopri.com`; it can take a few minutes to become active.
4. Check it from outside: `curl -sI https://<app>.apps.facundopri.com` returns 200 with a valid certificate.

Removing the Custom Domain from the config and deploying again detaches the hostname. Its certificate stays under SSL/TLS > Edge Certificates in the dashboard until it is deleted there.
