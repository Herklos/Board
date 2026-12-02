# Design tokens

A `design` document stores tokens in `fields.tokens`. The object is HBoard's own schema. Export reads only an approved revision.

## HBoard schema

`color.light` and `color.dark` are objects with the same role names. Both sets must include `background`, `surface`, `text`, `accent`, and `danger`. Extra roles are allowed when both sets have them. Each value is `#RRGGBB`.

`type.scale`, `space`, `radius`, `elevation`, and `motion` are objects of non-negative finite numbers. `type.family` is an optional string.

`contrast` is an optional array of pairs. Each pair names `foreground` and `background` roles. `minimum` is the required ratio. When it is omitted, text pairs use 4.5 and a pair with `large: true` or `ui: true` uses 3.0. A pair is checked on both color sets. A role that is missing from either set is an error.

`components_notes` may cite a token as `{token:color.light.text}`. The path is dot-separated keys under `tokens`. A missing path fails `no_orphan_tokens`.

## Contrast

`contrast_ok` uses the WCAG relative-luminance ratio. sRGB channels are divided by 255. A channel at or below 0.04045 is divided by 12.92. A channel above that is raised with `((channel + 0.055) / 1.055) ^ 2.4`. Luminance is `0.2126 R + 0.7152 G + 0.0722 B`. The ratio is `(L1 + 0.05) / (L2 + 0.05)` with the lighter luminance first. Black on white is 21. White on white is 1. `#767676` on `#ffffff` passes 4.5. `#777777` on `#ffffff` is under 4.5 and fails a 4.5 pair.

## Export

`hboard tokens export` writes the approved revision only. Two exports of the same revision are byte-identical. Keys are sorted. Whole numbers have no trailing `.0`. A pending revision is not exported. With more than one approved design, pass the revision id.

```
hboard tokens export --project default --format json
```

```
hboard tokens export --project default --format css
```

```
hboard tokens export --project default --format dtcg --revision rev-1
```

`json` is this schema. `css` writes light colors and the shared scales on `:root`. Dark colors are repeated under `@media (prefers-color-scheme: dark)` on `:root` and under `[data-theme="dark"]`. Custom properties are `--color-<role>`, `--type-<name>`, `--font-family`, `--space-<name>`, `--radius-<name>`, `--elevation-<name>`, and `--motion-<name>`.

## DTCG 2025.10

`dtcg` follows the Design Tokens Format Module 2025.10, published at `https://www.designtokens.org/TR/2025.10/format/`. The document title is "Design Tokens Format Module 2025.10". Its status is Final Community Group Report, 28 October 2025, from the Design Tokens Community Group. The status section also calls it a Candidate Recommendation that is stable and intended for implementation. It is not a W3C Standard and it is not on the W3C Standards Track. The draft at `https://www.designtokens.org/TR/drafts/format/` is a later preview and says not to implement it.

The export uses the media type `application/design-tokens+json`. Color tokens use `$type` `color`, `$value.colorSpace` `srgb`, `$value.components` as channels divided by 255, and `$value.hex`. Type scale, space, and radius use `$type` `dimension` with `px`. `type.family` uses `$type` `fontFamily` when present. Elevation uses `$type` `number`. Motion uses `$type` `duration` with `ms`. Groups are `color.light`, `color.dark`, `type`, `space`, `radius`, `elevation`, and `motion`. The file does not emit aliases, `$extends`, `$root`, or composite shadows.

The example workflow is `examples/hboard/workflows/product-change.yaml`.
