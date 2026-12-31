# Write numbers, dates and words in eight languages

`locales` has a module for each of eight languages, all with the same functions, which are only declared. Write them from the descriptions below, by hand: `Intl` and the `toLocale...` functions aren't allowed, because their answers change from one version to the next. The modules don't use each other. All times are in UTC.

- `formatNumber(value, digits = 0)` rounds as `toFixed` does and separates groups of three digits; a negative number has `-` in front, but one that is rounded to zero has none.
- `formatDate(date)`, `formatTime(date)` and `weekday(date)` take a `Date`.
- `relative(from, to)` tells the time from one moment to another (`Date`s or milliseconds), rounded to whole minutes: less than one minute is `now`; then whole minutes, hours, days and weeks, the largest unit of which there is at least one, cut off and not rounded.
- `countItems(n)` gives the number and the right word; `joinList(items)` a list of texts as one text, `''` for none; `quoted(text)` the text in quotes; `plural(n)` the number of the word's form.
They are ES modules for Node 24, and nothing but what comes with Node may be used.

## `locales/en.js`

English. `plural(n)` picks the form of a word for a whole number: the first for 1, the second for all others. The forms are numbered from 0.

- Groups of three digits are separated by `,`, the fraction by `.`.
- A date is written `{month} {day}, {year}`; the time as `1:05 PM`, with 12 for midnight and noon.
- Months: `January`, `February`, `March`, `April`, `May`, `June`, `July`, `August`, `September`, `October`, `November`, `December`. Days from Sunday on: `Sunday`, `Monday`, `Tuesday`, `Wednesday`, `Thursday`, `Friday`, `Saturday`.
- Past times are `{n} ago`, future ones `in {n}`, less than a minute `now`; `{n}` is the number, a space and the word: minute `minute`, `minutes`; hour `hour`, `hours`; day `day`, `days`; week `week`, `weeks`.
- Items: `item`, `items`; none is `no items`.
- A list has `, ` between its parts, `, and ` before the last of three or more, and ` and ` between two.
- Quotes are `“` and `”`.

## `locales/de.js`

German. `plural(n)` picks the form of a word for a whole number: the first for 1, the second for all others. The forms are numbered from 0.

- Groups of three digits are separated by `.`, the fraction by `,`.
- A date is written `{day}. {month} {year}`; the time as `13:05`.
- Months: `Januar`, `Februar`, `März`, `April`, `Mai`, `Juni`, `Juli`, `August`, `September`, `Oktober`, `November`, `Dezember`. Days from Sunday on: `Sonntag`, `Montag`, `Dienstag`, `Mittwoch`, `Donnerstag`, `Freitag`, `Samstag`.
- Past times are `vor {n}`, future ones `in {n}`, less than a minute `jetzt`; `{n}` is the number, a space and the word: minute `Minute`, `Minuten`; hour `Stunde`, `Stunden`; day `Tag`, `Tagen`; week `Woche`, `Wochen`.
- Items: `Artikel`, `Artikel`; none is `keine Artikel`.
- A list has `, ` between its parts, ` und ` before the last of three or more, and ` und ` between two.
- Quotes are `„` and `“`.

## `locales/fr.js`

French. `plural(n)` picks the form of a word for a whole number: the first for 0 and 1, the second for all others. The forms are numbered from 0.

- Groups of three digits are separated by a narrow no-break space (U+202F), the fraction by `,`.
- A date is written `{day} {month} {year}`, with `1er` for the first day; the time as `13:05`.
- Months: `janvier`, `février`, `mars`, `avril`, `mai`, `juin`, `juillet`, `août`, `septembre`, `octobre`, `novembre`, `décembre`. Days from Sunday on: `dimanche`, `lundi`, `mardi`, `mercredi`, `jeudi`, `vendredi`, `samedi`.
- Past times are `il y a {n}`, future ones `dans {n}`, less than a minute `maintenant`; `{n}` is the number, a space and the word: minute `minute`, `minutes`; hour `heure`, `heures`; day `jour`, `jours`; week `semaine`, `semaines`.
- Items: `article`, `articles`; none is `aucun article`.
- A list has `, ` between its parts, ` et ` before the last of three or more, and ` et ` between two.
- Quotes are `«U+00A0` and `U+00A0»`, with no-break spaces (U+00A0) inside.

## `locales/es.js`

Spanish. `plural(n)` picks the form of a word for a whole number: the first for 1, the second for all others. The forms are numbered from 0.

- Groups of three digits are separated by `.`, but only from five digits on, the fraction by `,`.
- A date is written `{day} de {month} de {year}`; the time as `13:05`.
- Months: `enero`, `febrero`, `marzo`, `abril`, `mayo`, `junio`, `julio`, `agosto`, `septiembre`, `octubre`, `noviembre`, `diciembre`. Days from Sunday on: `domingo`, `lunes`, `martes`, `miércoles`, `jueves`, `viernes`, `sábado`.
- Past times are `hace {n}`, future ones `dentro de {n}`, less than a minute `ahora`; `{n}` is the number, a space and the word: minute `minuto`, `minutos`; hour `hora`, `horas`; day `día`, `días`; week `semana`, `semanas`.
- Items: `artículo`, `artículos`; none is `ningún artículo`.
- A list has `, ` between its parts, ` y ` before the last of three or more, and ` y ` between two.
- Quotes are `«` and `»`.

## `locales/pl.js`

Polish. `plural(n)` picks the form of a word for a whole number: the first for 1; the second for numbers that end in 2, 3 or 4, but not in 12, 13 or 14; the third for all others. The forms are numbered from 0.

- Groups of three digits are separated by a no-break space (U+00A0), but only from five digits on, the fraction by `,`.
- A date is written `{day} {month} {year}`; the time as `13:05`.
- Months: `stycznia`, `lutego`, `marca`, `kwietnia`, `maja`, `czerwca`, `lipca`, `sierpnia`, `września`, `października`, `listopada`, `grudnia`. Days from Sunday on: `niedziela`, `poniedziałek`, `wtorek`, `środa`, `czwartek`, `piątek`, `sobota`.
- Past times are `{n} temu`, future ones `za {n}`, less than a minute `teraz`; `{n}` is the number, a space and the word: minute `minutę`, `minuty`, `minut`; hour `godzinę`, `godziny`, `godzin`; day `dzień`, `dni`, `dni`; week `tydzień`, `tygodnie`, `tygodni`.
- Items: `artykuł`, `artykuły`, `artykułów`; none is `brak artykułów`.
- A list has `, ` between its parts, ` i ` before the last of three or more, and ` i ` between two.
- Quotes are `„` and `”`.

## `locales/ru.js`

Russian. `plural(n)` picks the form of a word for a whole number: the first for numbers that end in 1, but not in 11; the second for those that end in 2, 3 or 4, but not in 12, 13 or 14; the third for all others. The forms are numbered from 0.

- Groups of three digits are separated by a no-break space (U+00A0), the fraction by `,`.
- A date is written `{day} {month} {year} г.`; the time as `13:05`.
- Months: `января`, `февраля`, `марта`, `апреля`, `мая`, `июня`, `июля`, `августа`, `сентября`, `октября`, `ноября`, `декабря`. Days from Sunday on: `воскресенье`, `понедельник`, `вторник`, `среда`, `четверг`, `пятница`, `суббота`.
- Past times are `{n} назад`, future ones `через {n}`, less than a minute `сейчас`; `{n}` is the number, a space and the word: minute `минуту`, `минуты`, `минут`; hour `час`, `часа`, `часов`; day `день`, `дня`, `дней`; week `неделю`, `недели`, `недель`.
- Items: `товар`, `товара`, `товаров`; none is `нет товаров`.
- A list has `, ` between its parts, ` и ` before the last of three or more, and ` и ` between two.
- Quotes are `«` and `»`.

## `locales/ja.js`

Japanese. `plural(n)` picks the form of a word for a whole number: the same for every number. The forms are numbered from 0.

- Groups of three digits are separated by `,`, the fraction by `.`.
- A date is written `{year}年{month}{day}日`; the time as `13:05`.
- Months: `1月`, `2月`, `3月`, `4月`, `5月`, `6月`, `7月`, `8月`, `9月`, `10月`, `11月`, `12月`. Days from Sunday on: `日曜日`, `月曜日`, `火曜日`, `水曜日`, `木曜日`, `金曜日`, `土曜日`.
- Past times are `{n}前`, future ones `{n}後`, less than a minute `今`; `{n}` is the number and the word: minute `分`; hour `時間`; day `日`; week `週間`.
- Items: `個`, without a space before it; none is `なし`.
- A list has `、` between its parts, `、` before the last of three or more, and `、` between two.
- Quotes are `「` and `」`.

## `locales/cs.js`

Czech. `plural(n)` picks the form of a word for a whole number: the first for 1, the second for 2, 3 and 4, the third for all others. The forms are numbered from 0.

- Groups of three digits are separated by a no-break space (U+00A0), the fraction by `,`.
- A date is written `{day}. {month} {year}`; the time as `13:05`.
- Months: `ledna`, `února`, `března`, `dubna`, `května`, `června`, `července`, `srpna`, `září`, `října`, `listopadu`, `prosince`. Days from Sunday on: `neděle`, `pondělí`, `úterý`, `středa`, `čtvrtek`, `pátek`, `sobota`.
- Past times are `před {n}`, future ones `za {n}`, less than a minute `nyní`; `{n}` is the number, a space and the word: minute `minutou`, `minutami`, `minutami`; hour `hodinou`, `hodinami`, `hodinami`; day `dnem`, `dny`, `dny`; week `týdnem`, `týdny`, `týdny`.
- Items: `položka`, `položky`, `položek`; none is `žádné položky`.
- A list has `, ` between its parts, ` a ` before the last of three or more, and ` a ` between two.
- Quotes are `„` and `“`.

Run all tests with `node --test`, and those of one module with, for example, `node --test tests/en.test.js`. The tests that are there cover only a part of what is described here, so add your own. Use only the standard library. Don't change names, arguments or the place of a file.
