# Calculator notepads: Numi, Numbr, Raycast

Researched 2026-12-11. **Numbr** ([numbr.dev](https://numbr.dev/), [DOCS](https://github.com/antonmedv/numbr/blob/master/DOCS.md)) is a Soulver/Numi-style web notepad.

## Numi ([wiki](https://github.com/nikolaeu/numi/wiki), [units](https://github.com/nikolaeu/numi/wiki/Units))
- **Operators:** `+ plus and with`, `- minus subtract without`, `* times multiplied by mul`, `/ divide divide by`, `^`, `mod`, and bitwise `& | xor << >>`. Implicit multiplication: `6 (3)` = 18.
- **Percent forms:**

| Form | Meaning |
|---|---|
| `20% of 10` | Percent of a value |
| `5% on 30` | Add a percent (= 31.5) |
| `6% off 40` | Subtract a percent (= 37.6) |
| `10 - 40%` | Percent arithmetic on the left value |
| `50 as a % of 100` | Ratio as a percent |
| `5% of what is 6` | Back-solve (= 120) |

- **Conversion keywords:** `in into as to`. Unit families: length, area (`sq`/`square`), volume (`cu`/`cubic`, cup, pint, gallon, spoons), mass, temperature, angle, data (`b` = bit, `B` = byte, decimal vs `KiB`), time (month = 1/12 year), SI prefixes (case-sensitive), and CSS (px, pt, em).
- **Scales:** `k` / `thousand`, `M` / `million`, `billion`.
- **Number formats:** `0b`, `0o`, and `0x` input; `in hex`, `in sci` output.
- **Tokens:** `prev`; `sum` / `total` and `avg` / `average` cover the lines above up to the previous blank line or header.
- **Structure:** `#` header, `//` comment, `"quoted"` inline comment, and `label: expr`.
- **Functions:** `sqrt cbrt root abs log ln fact round ceil floor sin cos tan arcsin arccos arctan sinh cosh tanh`; constants `pi`, `e`.

## Numbr
- Numbers accept `1k`, `1M`, `1,000,000`, `.5`. Operators include `x`. Percent forms: `100 + 25%`, `25% of 100`.
- `sum` / `total` add the lines back to the nearest `#` header. A text-and-colon prefix is a label.
- Variables are case-insensitive and **may contain spaces**: `iPhone 15 = 998`, then `iphone 15 - airpods pro`.
- Results sit in a right column; clicking a result copies it.

## Raycast calculator ([manual](https://manual.raycast.com/calculator.md))
- The answer appears at the right. It handles units (`10ft in m`), currencies (`100 usd in gbp`, `USD1K`), percentages (`52% of 900`, `20% off 80`, `750 m as % of 3 km`), time zones, and dates.
- Output follows the system number format. `as fraction` and `to base 7` change the output form.
- Separate actions copy the formatted and the unformatted answer.
