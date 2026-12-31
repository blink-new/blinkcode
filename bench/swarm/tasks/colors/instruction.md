# Write the color package

`colors` works with colors as `[r, g, b]`, each a number from 0 to 255. Its five modules are only declared; write them. They don't use each other. They are ES modules for Node 24, and nothing but what comes with Node may be used.

## `colors/parse.js`

`parseColor(text)` reads `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(1, 2, 3)`, `rgb(1 2 3 / 50%)`, `rgba(1,2,3,.5)`, `hsl(120, 100%, 50%)`, `hsl(120 100% 50% / 0.5)` and the names black, white, red, lime, blue, gray, orange, purple, navy, teal, transparent, in any case and with spaces at the ends, into `{ rgb: [r, g, b], alpha }`; `alpha` goes from 0 to 1 and is 1 when missing. Numbers of `rgb` may be percentages (all or none); what is too large or small is cut to the range; hue may be any number, also with `deg`; r, g and b are rounded to whole numbers. Commas and spaces aren't mixed: with commas the alpha comes after a comma, with spaces after a `/`. Anything else gives `null`. `toHex(rgb, alpha = 1)` writes `#rrggbb`, or `#rrggbbaa` when alpha is below 1; it rounds and cuts its numbers in the same way.

## `colors/spaces.js`

Conversions between rgb and other spaces: `rgbToHsl(rgb)` and `hslToRgb([h, s, l])`, `rgbToHsv(rgb)` and `hsvToRgb([h, s, v])` with hue from 0 up to but without 360 and the others from 0 to 100; gray has hue 0; `rgbToLab(rgb)` and `labToRgb(lab)` for CIE Lab with the white point D65 (0.95047, 1, 1.08883) and the sRGB curve; nothing is rounded, and `labToRgb` cuts to 0 to 255. `rgbToCmyk(rgb)` gives four numbers from 0 to 100, black being `[0, 0, 0, 100]`.

## `colors/contrast.js`

`luminance(rgb)` and `contrast(a, b)` as WCAG 2.1 defines them (threshold 0.04045, weights 0.2126, 0.7152, 0.0722), the contrast from 1 to 21 in either order. `level(a, b, isLarge = false)` is `'AAA'` (7, or 4.5 for large text), `'AA'` (4.5, or 3) or `'fail'`. `textOn(background)` is `[0, 0, 0]` or `[255, 255, 255]`, whichever has more contrast, black when equal. `readable(color, background, wanted = 4.5)` gives `color` if it has that contrast, and else the first of the 100 mixes that go from it in steps of a hundredth to black or white (the one of `textOn`), rounded to whole numbers, that has it; the last one when none has. `over(front, alpha, back)` is what one sees through a color with that alpha, rounded.

## `colors/palettes.js`

`mix(a, b, share = 0.5)` goes from `a` to `b` in a straight line, rounded; a share outside 0 to 1 is cut. `scale(stops, count)` gives `count` colors spread evenly along the stops, first and last included; `count` 1 gives the first; fewer than one stop, or a count below 1, is a `RangeError`. `nearest(color, palette)` is the index of the color that is closest by the sum of the squared distances weighted 2, 4 and 3 for red, green and blue, the first of several, -1 for an empty palette. `common(pixels, count)` gives the most frequent colors as arrays, more frequent first, then the one that came first. `reduce(pixels, count)` is median cut: beginning with one box of all pixels, again and again the box with the longest side (of several the first, and of its sides red before green before blue) is sorted by that color and cut in half (the first half gets the extra pixel; the sort is stable; its two halves take its place), until there are `count` boxes or no box has a side; the result is the rounded mean of each box in order.

## `colors/terminal.js`

For a terminal with 256 colors: 0 to 15 are the person's own and never chosen; 16 to 231 are a cube with the steps 0, 95, 135, 175, 215, 255 for red, green and blue (`16 + 36r + 6g + b`); 232 to 255 are gray, `8 + 10n`. `to256(rgb)` is the number of the closest one by the plain squared distance, the lowest of several. `from256(number)` is its rgb; below 16 or above 255 it is a `RangeError`. `paint(text, { color, background, bold, underline }, depth = 'full')` puts the codes around: `\x1b[` + codes joined with `;` + `m`, the text, `\x1b[0m`; codes in the order `1` for bold, `4` for underline, `38;2;r;g;b` and `48;2;r;g;b`, or `38;5;n` and `48;5;n` with depth `'256'`; with depth `'none'`, or without any style, the text stays as it is; after each `\x1b[0m` inside the text the codes begin anew. `strip(text)` removes all such codes, also an empty one (`\x1b[m`), `width(text)` is the length without them.

Run all tests with `node --test`, and those of one module with, for example, `node --test tests/parse.test.js`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
