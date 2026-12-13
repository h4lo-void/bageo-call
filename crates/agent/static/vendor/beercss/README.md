# Beer CSS 5.0.3

Material 3 components for the phone page (`standalone.html`). Files copied
unchanged from the `v5.0.3` release, `dist/cdn/` of
<https://github.com/beercss/beercss/tree/v5.0.3> (the same bytes as the npm
package `beercss@5.0.3`). License: MIT, see `LICENSE` (copied from the same tag).

| File | SHA-256 |
|---|---|
| `beer.scoped.min.css` | `8e8fd47f20bb3580f2d4f00ab57e172896995c276230c41db1ada24c9613aa14` |
| `beer.min.js` | `992306080b2ad5d0f21a812b473d3d8b26fe5b9a731e29035853d79a766f640f` |
| `loading-indicator.svg` | `07149d5351741064a96defc1c1b3aad692f1057728a1b29a999103b881bbff97` |
| `LICENSE` | `cc7f9f4d816f02e7e909c18d1224af1c242ca4a2e2dc3ff008d165a775e21426` |

- `beer.scoped.min.css` and `loading-indicator.svg` are compiled into Bageo and
  served at `/calls/vendor/beercss/<file>`. The styles apply only inside an
  element with the class `beer`; the page maps their colours to its own
  (phone palette, light and dark).
- `beer.min.js` is kept for later but not served: it is an ES module, and the
  console's script policy allows only the page's own inline scripts by hash.
- Icons are the page's own inline SVGs. The Material Symbols fonts are not
  included: Bageo serves the stylesheet without its four `@font-face` rules
  (they name the fonts with a fallback on a CDN, which the content security
  policy refuses). The file here stays as released.

To update: replace the files from a new release tag, update this table and
`BEERCSS_CSS_SHA256` in `crates/agent/src/calls_http.rs`.
