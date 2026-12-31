const DAYS = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday'];
const DAY = 86_400_000;
const text = (time) => new Date(time).toISOString().slice(0, 10);
const start = (now) => Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());

export function status(due, now) {
  if (!due) return 'none';
  const days = (Date.parse(`${due}T00:00:00Z`) - now) / DAY;
  if (days < 0) return 'late';
  if (days === 0) return 'today';
  return days <= 3 ? 'soon' : 'later';
}

function real(year, month, day) {
  const time = Date.UTC(year, month - 1, day);
  const found = new Date(time);
  return Number.isNaN(time) ? null : text(time);
}

export function read(given, now) {
  const words = given.trim().toLowerCase();
  const today = start(now);
  if (words === 'today') return text(today);
  if (words === 'tomorrow') return text(today + DAY);
  const later = /^in (\d{1,4}) (day|week)s?$/.exec(words);
  if (later) return text(today + Number(later[1]) * DAY * (later[2] === 'week' ? 7 : 1));
  const weekday = DAYS.indexOf(words.replace(/^next /, ''));
  if (weekday >= 0) return text(today + ((weekday - now.getUTCDay() + 7) % 7) * DAY);
  const iso = /^(\d{4})-(\d{2})-(\d{2})$/.exec(words);
  if (iso) return real(Number(iso[1]), Number(iso[2]), Number(iso[3]));
  const short = /^(\d{1,2})\/(\d{1,2})(?:\/(\d{4}))?$/.exec(words);
  if (!short) return null;
  const [month, day] = [Number(short[1]), Number(short[2])];
  if (short[3]) return real(Number(short[3]), month, day);
  for (let year = now.getUTCFullYear(); year < now.getUTCFullYear() + 9; year += 1) {
    const found = real(year, month, day);
    if (found && found >= text(today)) return found;
  }
  return null;
}
