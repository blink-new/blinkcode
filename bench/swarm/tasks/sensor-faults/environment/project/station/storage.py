from bisect import bisect_right, insort
from datetime import UTC


class Storage:
    def __init__(self):
        self._days = {}

    @staticmethod
    def _utc(time):
        if time.tzinfo is None:
            raise ValueError("the time has no zone")
        return time.replace(tzinfo=UTC)

    def put(self, time, value):
        time = self._utc(time)
        times, values = self._days.setdefault(time.date(), ([], {}))
        if time not in values:
            insort(times, time)
        values[time] = value

    def between(self, start, end):
        start, end, found = self._utc(start), self._utc(end), []
        for day in self.days():
            if start.date() <= day <= end.date():
                times, values = self._days[day]
                some = times[bisect_right(times, start):bisect_right(times, end)]
                found += [(time, values[time]) for time in some]
        return found

    def days(self):
        return sorted(self._days)

    def extremes(self, day):
        if day not in self._days:
            return None
        values = self._days[day][1].values()
        return min(values), max(values)

    def forget_before(self, day):
        old = [known for known in self._days if known < day]
        return sum(len(self._days.pop(known)[0]) for known in old)
