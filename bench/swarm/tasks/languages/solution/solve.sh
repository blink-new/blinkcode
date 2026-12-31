#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/locales/en.js <<'END_OF_FILE'
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const UNITS = {"minute": ["minute", "minutes"], "hour": ["hour", "hours"], "day": ["day", "days"], "week": ["week", "weeks"]};
const ITEMS = ["item", "items"];
const two = (value) => String(value).padStart(2, '0');

export function plural(n) {
  return n === 1 ? 0 : 1;
}

export function formatNumber(value, digits = 0) {
  const [whole, rest] = Math.abs(value).toFixed(digits).split('.');
  const grouped = whole.length < 4 ? whole : whole.replace(/\B(?=(\d{3})+$)/g, ",");
  const text = grouped + (rest ? "." + rest : '');
  return value < 0 && /[1-9]/.test(text) ? `-${text}` : text;
}

export function formatDate(date) {
  const day = date.getUTCDate();
  return `${MONTHS[date.getUTCMonth()]} ${day}, ${date.getUTCFullYear()}`;
}

export function formatTime(date) {
  const hour = date.getUTCHours();
  return `${hour % 12 || 12}:${two(date.getUTCMinutes())} ${hour < 12 ? 'AM' : 'PM'}`;
}

export function weekday(date) {
  return DAYS[date.getUTCDay()];
}

export function relative(from, to) {
  const minutes = Math.round(Math.abs(to - from) / 60_000);
  if (minutes < 1) return "now";
  const steps = [['week', 10_080], ['day', 1440], ['hour', 60], ['minute', 1]];
  const [unit, size] = steps.find((step) => minutes >= step[1]);
  const n = Math.floor(minutes / size);
  const text = `${n} ${UNITS[unit][plural(n)]}`;
  return to < from ? `${text} ago` : `in ${text}`;
}

export function countItems(n) {
  return n === 0 ? "no items" : `${formatNumber(n)} ${ITEMS[plural(n)]}`;
}

export function joinList(items) {
  if (items.length < 2) return items.join('');
  return items.slice(0, -1).join(", ") + (items.length > 2 ? ", and " : " and ") + items.at(-1);
}

export function quoted(text) {
  return `“${text}”`;
}
END_OF_FILE
cat > /app/locales/de.js <<'END_OF_FILE'
const MONTHS = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
const DAYS = ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"];
const UNITS = {"minute": ["Minute", "Minuten"], "hour": ["Stunde", "Stunden"], "day": ["Tag", "Tagen"], "week": ["Woche", "Wochen"]};
const ITEMS = ["Artikel", "Artikel"];
const two = (value) => String(value).padStart(2, '0');

export function plural(n) {
  return n === 1 ? 0 : 1;
}

export function formatNumber(value, digits = 0) {
  const [whole, rest] = Math.abs(value).toFixed(digits).split('.');
  const grouped = whole.length < 4 ? whole : whole.replace(/\B(?=(\d{3})+$)/g, ".");
  const text = grouped + (rest ? "," + rest : '');
  return value < 0 && /[1-9]/.test(text) ? `-${text}` : text;
}

export function formatDate(date) {
  const day = date.getUTCDate();
  return `${day}. ${MONTHS[date.getUTCMonth()]} ${date.getUTCFullYear()}`;
}

export function formatTime(date) {
  return `${two(date.getUTCHours())}:${two(date.getUTCMinutes())}`;
}

export function weekday(date) {
  return DAYS[date.getUTCDay()];
}

export function relative(from, to) {
  const minutes = Math.round(Math.abs(to - from) / 60_000);
  if (minutes < 1) return "jetzt";
  const steps = [['week', 10_080], ['day', 1440], ['hour', 60], ['minute', 1]];
  const [unit, size] = steps.find((step) => minutes >= step[1]);
  const n = Math.floor(minutes / size);
  const text = `${n} ${UNITS[unit][plural(n)]}`;
  return to < from ? `vor ${text}` : `in ${text}`;
}

export function countItems(n) {
  return n === 0 ? "keine Artikel" : `${formatNumber(n)} ${ITEMS[plural(n)]}`;
}

export function joinList(items) {
  if (items.length < 2) return items.join('');
  return items.slice(0, -1).join(", ") + (items.length > 2 ? " und " : " und ") + items.at(-1);
}

export function quoted(text) {
  return `„${text}“`;
}
END_OF_FILE
cat > /app/locales/fr.js <<'END_OF_FILE'
const MONTHS = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const DAYS = ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"];
const UNITS = {"minute": ["minute", "minutes"], "hour": ["heure", "heures"], "day": ["jour", "jours"], "week": ["semaine", "semaines"]};
const ITEMS = ["article", "articles"];
const two = (value) => String(value).padStart(2, '0');

export function plural(n) {
  return n < 2 ? 0 : 1;
}

export function formatNumber(value, digits = 0) {
  const [whole, rest] = Math.abs(value).toFixed(digits).split('.');
  const grouped = whole.length < 4 ? whole : whole.replace(/\B(?=(\d{3})+$)/g, " ");
  const text = grouped + (rest ? "," + rest : '');
  return value < 0 && /[1-9]/.test(text) ? `-${text}` : text;
}

export function formatDate(date) {
  const day = date.getUTCDate() === 1 ? '1er' : date.getUTCDate();
  return `${day} ${MONTHS[date.getUTCMonth()]} ${date.getUTCFullYear()}`;
}

export function formatTime(date) {
  return `${two(date.getUTCHours())}:${two(date.getUTCMinutes())}`;
}

export function weekday(date) {
  return DAYS[date.getUTCDay()];
}

export function relative(from, to) {
  const minutes = Math.round(Math.abs(to - from) / 60_000);
  if (minutes < 1) return "maintenant";
  const steps = [['week', 10_080], ['day', 1440], ['hour', 60], ['minute', 1]];
  const [unit, size] = steps.find((step) => minutes >= step[1]);
  const n = Math.floor(minutes / size);
  const text = `${n} ${UNITS[unit][plural(n)]}`;
  return to < from ? `il y a ${text}` : `dans ${text}`;
}

export function countItems(n) {
  return n === 0 ? "aucun article" : `${formatNumber(n)} ${ITEMS[plural(n)]}`;
}

export function joinList(items) {
  if (items.length < 2) return items.join('');
  return items.slice(0, -1).join(", ") + (items.length > 2 ? " et " : " et ") + items.at(-1);
}

export function quoted(text) {
  return `« ${text} »`;
}
END_OF_FILE
cat > /app/locales/es.js <<'END_OF_FILE'
const MONTHS = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
const DAYS = ["domingo", "lunes", "martes", "miércoles", "jueves", "viernes", "sábado"];
const UNITS = {"minute": ["minuto", "minutos"], "hour": ["hora", "horas"], "day": ["día", "días"], "week": ["semana", "semanas"]};
const ITEMS = ["artículo", "artículos"];
const two = (value) => String(value).padStart(2, '0');

export function plural(n) {
  return n === 1 ? 0 : 1;
}

export function formatNumber(value, digits = 0) {
  const [whole, rest] = Math.abs(value).toFixed(digits).split('.');
  const grouped = whole.length < 5 ? whole : whole.replace(/\B(?=(\d{3})+$)/g, ".");
  const text = grouped + (rest ? "," + rest : '');
  return value < 0 && /[1-9]/.test(text) ? `-${text}` : text;
}

export function formatDate(date) {
  const day = date.getUTCDate();
  return `${day} de ${MONTHS[date.getUTCMonth()]} de ${date.getUTCFullYear()}`;
}

export function formatTime(date) {
  return `${two(date.getUTCHours())}:${two(date.getUTCMinutes())}`;
}

export function weekday(date) {
  return DAYS[date.getUTCDay()];
}

export function relative(from, to) {
  const minutes = Math.round(Math.abs(to - from) / 60_000);
  if (minutes < 1) return "ahora";
  const steps = [['week', 10_080], ['day', 1440], ['hour', 60], ['minute', 1]];
  const [unit, size] = steps.find((step) => minutes >= step[1]);
  const n = Math.floor(minutes / size);
  const text = `${n} ${UNITS[unit][plural(n)]}`;
  return to < from ? `hace ${text}` : `dentro de ${text}`;
}

export function countItems(n) {
  return n === 0 ? "ningún artículo" : `${formatNumber(n)} ${ITEMS[plural(n)]}`;
}

export function joinList(items) {
  if (items.length < 2) return items.join('');
  return items.slice(0, -1).join(", ") + (items.length > 2 ? " y " : " y ") + items.at(-1);
}

export function quoted(text) {
  return `«${text}»`;
}
END_OF_FILE
cat > /app/locales/pl.js <<'END_OF_FILE'
const MONTHS = ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"];
const DAYS = ["niedziela", "poniedziałek", "wtorek", "środa", "czwartek", "piątek", "sobota"];
const UNITS = {"minute": ["minutę", "minuty", "minut"], "hour": ["godzinę", "godziny", "godzin"], "day": ["dzień", "dni", "dni"], "week": ["tydzień", "tygodnie", "tygodni"]};
const ITEMS = ["artykuł", "artykuły", "artykułów"];
const two = (value) => String(value).padStart(2, '0');

export function plural(n) {
  return n === 1 ? 0 : n % 10 >= 2 && n % 10 <= 4 && !(n % 100 >= 12 && n % 100 <= 14) ? 1 : 2;
}

export function formatNumber(value, digits = 0) {
  const [whole, rest] = Math.abs(value).toFixed(digits).split('.');
  const grouped = whole.length < 5 ? whole : whole.replace(/\B(?=(\d{3})+$)/g, " ");
  const text = grouped + (rest ? "," + rest : '');
  return value < 0 && /[1-9]/.test(text) ? `-${text}` : text;
}

export function formatDate(date) {
  const day = date.getUTCDate();
  return `${day} ${MONTHS[date.getUTCMonth()]} ${date.getUTCFullYear()}`;
}

export function formatTime(date) {
  return `${two(date.getUTCHours())}:${two(date.getUTCMinutes())}`;
}

export function weekday(date) {
  return DAYS[date.getUTCDay()];
}

export function relative(from, to) {
  const minutes = Math.round(Math.abs(to - from) / 60_000);
  if (minutes < 1) return "teraz";
  const steps = [['week', 10_080], ['day', 1440], ['hour', 60], ['minute', 1]];
  const [unit, size] = steps.find((step) => minutes >= step[1]);
  const n = Math.floor(minutes / size);
  const text = `${n} ${UNITS[unit][plural(n)]}`;
  return to < from ? `${text} temu` : `za ${text}`;
}

export function countItems(n) {
  return n === 0 ? "brak artykułów" : `${formatNumber(n)} ${ITEMS[plural(n)]}`;
}

export function joinList(items) {
  if (items.length < 2) return items.join('');
  return items.slice(0, -1).join(", ") + (items.length > 2 ? " i " : " i ") + items.at(-1);
}

export function quoted(text) {
  return `„${text}”`;
}
END_OF_FILE
cat > /app/locales/ru.js <<'END_OF_FILE'
const MONTHS = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];
const DAYS = ["воскресенье", "понедельник", "вторник", "среда", "четверг", "пятница", "суббота"];
const UNITS = {"minute": ["минуту", "минуты", "минут"], "hour": ["час", "часа", "часов"], "day": ["день", "дня", "дней"], "week": ["неделю", "недели", "недель"]};
const ITEMS = ["товар", "товара", "товаров"];
const two = (value) => String(value).padStart(2, '0');

export function plural(n) {
  return n % 10 === 1 && n % 100 !== 11 ? 0 : n % 10 >= 2 && n % 10 <= 4 && !(n % 100 >= 12 && n % 100 <= 14) ? 1 : 2;
}

export function formatNumber(value, digits = 0) {
  const [whole, rest] = Math.abs(value).toFixed(digits).split('.');
  const grouped = whole.length < 4 ? whole : whole.replace(/\B(?=(\d{3})+$)/g, " ");
  const text = grouped + (rest ? "," + rest : '');
  return value < 0 && /[1-9]/.test(text) ? `-${text}` : text;
}

export function formatDate(date) {
  const day = date.getUTCDate();
  return `${day} ${MONTHS[date.getUTCMonth()]} ${date.getUTCFullYear()} г.`;
}

export function formatTime(date) {
  return `${two(date.getUTCHours())}:${two(date.getUTCMinutes())}`;
}

export function weekday(date) {
  return DAYS[date.getUTCDay()];
}

export function relative(from, to) {
  const minutes = Math.round(Math.abs(to - from) / 60_000);
  if (minutes < 1) return "сейчас";
  const steps = [['week', 10_080], ['day', 1440], ['hour', 60], ['minute', 1]];
  const [unit, size] = steps.find((step) => minutes >= step[1]);
  const n = Math.floor(minutes / size);
  const text = `${n} ${UNITS[unit][plural(n)]}`;
  return to < from ? `${text} назад` : `через ${text}`;
}

export function countItems(n) {
  return n === 0 ? "нет товаров" : `${formatNumber(n)} ${ITEMS[plural(n)]}`;
}

export function joinList(items) {
  if (items.length < 2) return items.join('');
  return items.slice(0, -1).join(", ") + (items.length > 2 ? " и " : " и ") + items.at(-1);
}

export function quoted(text) {
  return `«${text}»`;
}
END_OF_FILE
cat > /app/locales/ja.js <<'END_OF_FILE'
const MONTHS = ["1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月"];
const DAYS = ["日曜日", "月曜日", "火曜日", "水曜日", "木曜日", "金曜日", "土曜日"];
const UNITS = {"minute": ["分"], "hour": ["時間"], "day": ["日"], "week": ["週間"]};
const ITEMS = ["個"];
const two = (value) => String(value).padStart(2, '0');

export function plural(n) {
  return 0;
}

export function formatNumber(value, digits = 0) {
  const [whole, rest] = Math.abs(value).toFixed(digits).split('.');
  const grouped = whole.length < 4 ? whole : whole.replace(/\B(?=(\d{3})+$)/g, ",");
  const text = grouped + (rest ? "." + rest : '');
  return value < 0 && /[1-9]/.test(text) ? `-${text}` : text;
}

export function formatDate(date) {
  const day = date.getUTCDate();
  return `${date.getUTCFullYear()}年${MONTHS[date.getUTCMonth()]}${day}日`;
}

export function formatTime(date) {
  return `${two(date.getUTCHours())}:${two(date.getUTCMinutes())}`;
}

export function weekday(date) {
  return DAYS[date.getUTCDay()];
}

export function relative(from, to) {
  const minutes = Math.round(Math.abs(to - from) / 60_000);
  if (minutes < 1) return "今";
  const steps = [['week', 10_080], ['day', 1440], ['hour', 60], ['minute', 1]];
  const [unit, size] = steps.find((step) => minutes >= step[1]);
  const n = Math.floor(minutes / size);
  const text = `${n}${UNITS[unit][plural(n)]}`;
  return to < from ? `${text}前` : `${text}後`;
}

export function countItems(n) {
  return n === 0 ? "なし" : `${formatNumber(n)}${ITEMS[plural(n)]}`;
}

export function joinList(items) {
  if (items.length < 2) return items.join('');
  return items.slice(0, -1).join("、") + (items.length > 2 ? "、" : "、") + items.at(-1);
}

export function quoted(text) {
  return `「${text}」`;
}
END_OF_FILE
cat > /app/locales/cs.js <<'END_OF_FILE'
const MONTHS = ["ledna", "února", "března", "dubna", "května", "června", "července", "srpna", "září", "října", "listopadu", "prosince"];
const DAYS = ["neděle", "pondělí", "úterý", "středa", "čtvrtek", "pátek", "sobota"];
const UNITS = {"minute": ["minutou", "minutami", "minutami"], "hour": ["hodinou", "hodinami", "hodinami"], "day": ["dnem", "dny", "dny"], "week": ["týdnem", "týdny", "týdny"]};
const ITEMS = ["položka", "položky", "položek"];
const two = (value) => String(value).padStart(2, '0');

export function plural(n) {
  return n === 1 ? 0 : n >= 2 && n <= 4 ? 1 : 2;
}

export function formatNumber(value, digits = 0) {
  const [whole, rest] = Math.abs(value).toFixed(digits).split('.');
  const grouped = whole.length < 4 ? whole : whole.replace(/\B(?=(\d{3})+$)/g, " ");
  const text = grouped + (rest ? "," + rest : '');
  return value < 0 && /[1-9]/.test(text) ? `-${text}` : text;
}

export function formatDate(date) {
  const day = date.getUTCDate();
  return `${day}. ${MONTHS[date.getUTCMonth()]} ${date.getUTCFullYear()}`;
}

export function formatTime(date) {
  return `${two(date.getUTCHours())}:${two(date.getUTCMinutes())}`;
}

export function weekday(date) {
  return DAYS[date.getUTCDay()];
}

export function relative(from, to) {
  const minutes = Math.round(Math.abs(to - from) / 60_000);
  if (minutes < 1) return "nyní";
  const steps = [['week', 10_080], ['day', 1440], ['hour', 60], ['minute', 1]];
  const [unit, size] = steps.find((step) => minutes >= step[1]);
  const n = Math.floor(minutes / size);
  const text = `${n} ${UNITS[unit][plural(n)]}`;
  return to < from ? `před ${text}` : `za ${text}`;
}

export function countItems(n) {
  return n === 0 ? "žádné položky" : `${formatNumber(n)} ${ITEMS[plural(n)]}`;
}

export function joinList(items) {
  if (items.length < 2) return items.join('');
  return items.slice(0, -1).join(", ") + (items.length > 2 ? " a " : " a ") + items.at(-1);
}

export function quoted(text) {
  return `„${text}“`;
}
END_OF_FILE
