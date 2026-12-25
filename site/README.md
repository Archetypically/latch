# latch.evanlee.engineer

The Latch website: one static page in `public/`. Cloudflare Pages serves it.
It has no build step: `public/` ships as it stands.

## Preview locally

Any static server works. The pages use root-relative paths (`/styles.css`),
so serve `public/` as the root:

```sh
cd site
python3 -m http.server 8788 --directory public
# open http://localhost:8788
```

`npx wrangler pages dev public` also works and applies `_headers` (the CSP)
the way Cloudflare will.

## Lint and format

Dev tooling only; `package.json` pins the versions:

```sh
cd site
npm install
npm run lint     # prettier --check, html-validate, eslint
npm run format   # prettier --write
```

Hallmark's `sloplint.mjs` reads the root-relative stylesheet links
(`/styles.css`) as missing and then reports no focus or active styles. Run it
on a copy with relative `href`s:

```sh
rm -rf /tmp/site && cp -r public /tmp/site
sed -i 's|href="/\([a-z]*\.css\)"|href="\1"|g' /tmp/site/*.html
node <hallmark>/scripts/sloplint.mjs /tmp/site --genre modern-minimal --scope page
```

## Deploy

Do not point `latch.evanlee.engineer` at the site until the first GitHub
release exists: the Download links go to `releases/latest`, which 404s until
`develop` merges to `main` and the workflow publishes a release.

Two ways; pick one.

1. **Git integration (hands off).** In the Cloudflare dashboard, create a
   Pages project from the `Archetypically/latch` repository with:
   - Production branch: `main`
   - Root directory: `site`
   - Build command: none
   - Build output directory: `public`

   Then add the custom domain `latch.evanlee.engineer` to the project.

2. **Direct upload.** From `site/`:

   ```sh
   npx wrangler pages deploy public
   ```

   `wrangler.toml` names the project `latch` and points at `public/`.

## Files

| File | What it holds |
| --- | --- |
| `public/index.html` | The page. |
| `public/tokens.css` | Colours, type, space and motion from `docs/DESIGN.md`. Change DESIGN.md first. |
| `public/styles.css` | The page's styles. Starts with the Hallmark stamp. |
| `public/app.js` | Optional enhancements: theme toggle, copy button, screen reader announcements for the demo. The page works without it. |
| `public/theme-init.js` | Applies a saved theme before first paint and adds the `js` class, so script-only controls hold their place from the first frame. A file, not inline, because the CSP allows no inline script. |
| `public/latch.svg` | The mark: favicon, and the `#frame`, `#block` and `#block-attention` symbols the page places with `<use>`. |
| `public/*.png` | Icons and the social card. `scripts/make-images.py` generates them. |
| `public/_headers` | CSP and caching for Cloudflare Pages. |
| `public/llms.txt` | A plain-text summary for language models. |

## Changing the mark

The mark's geometry lives in `src/win/icon.rs` (the tray) and
`assets/latch.svg` (the app icon). When it changes, copy its shapes into
`public/latch.svg`, keeping the two symbol ids (`frame`, `block`), a 16 x 16
viewBox, and the block in its seat. The page lifts the block `--drop` up and
to the right while idle (`public/tokens.css`). Then regenerate the PNGs:

```sh
python3 scripts/make-images.py   # needs Pillow
```
