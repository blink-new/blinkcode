#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/machines/elevator.py <<'END_OF_FILE'
class Elevator:
    def __init__(self, floors, start=0):
        if floors < 1 or not 0 <= start < floors:
            raise ValueError("no such house")
        self._floors, self.floor, self.way = floors, start, None
        self._inside, self._calls = set(), set()

    def _check(self, floor):
        if type(floor) is not int or not 0 <= floor < self._floors:
            raise ValueError(f"there is no floor {floor}")

    def call(self, floor, way):
        self._check(floor)
        last = self._floors - 1 if way == "up" else 0
        if way not in ("up", "down") or floor == last:
            raise ValueError(f"nobody can go {way} from {floor}")
        self._calls.add((floor, way))

    def go(self, floor):
        self._check(floor)
        self._inside.add(floor)

    def _wanted(self):
        return self._inside | {floor for floor, _ in self._calls}

    def _further(self, way):
        return any(floor > self.floor if way == "up" else floor < self.floor for floor in self._wanted())

    def step(self):
        wanted = self._wanted()
        if not wanted:
            self.way = None
            return "wait"
        if self.way is None and self.floor not in wanted:
            nearest = min(wanted, key=lambda floor: (abs(floor - self.floor), floor))
            self.way = "up" if nearest > self.floor else "down"
        goes_on = self.way is not None and self._further(self.way)
        here = {way for floor, way in self._calls if floor == self.floor}
        if self.floor in self._inside or here and (not goes_on or self.way in here):
            return self._open(goes_on)
        if not goes_on:
            self.way = "down" if self.way == "up" else "up"
        self.floor += 1 if self.way == "up" else -1
        return self.way

    def _open(self, goes_on):
        self._inside.discard(self.floor)
        served = {self.way} if goes_on else {"up", "down"}
        self._calls -= {(self.floor, way) for way in served}
        if not self._wanted():
            self.way = None
        return f"open {self.floor}"
END_OF_FILE
cat > /app/machines/vending.py <<'END_OF_FILE'
class Refused(ValueError):
    def __init__(self, reason):
        super().__init__(reason)
        self.reason = reason


class Vending:
    def __init__(self, slots, coins):
        self._slots = {slot: list(about) for slot, about in slots.items()}
        self._coins = dict(coins)
        self._put = []

    @property
    def credit(self):
        return sum(self._put)

    def insert(self, coin):
        if type(coin) is not int or coin not in (5, 10, 20, 50, 100, 200):
            raise ValueError(f"{coin} is no coin")
        self._put.append(coin)

    def buy(self, slot):
        if slot not in self._slots:
            raise Refused("unknown")
        name, price, count = self._slots[slot]
        if count < 1:
            raise Refused("sold out")
        if self.credit < price:
            raise Refused("credit")
        coins = dict(self._coins)
        for coin in self._put:
            coins[coin] = coins.get(coin, 0) + 1
        change = _change(self.credit - price, coins)
        if change is None:
            raise Refused("change")
        for coin in change:
            coins[coin] -= 1
        self._coins, self._put = coins, []
        self._slots[slot][2] -= 1
        return name, change

    def cancel(self):
        back, self._put = self._put, []
        return back

    def refill(self, slot, count):
        if slot not in self._slots or count < 0:
            raise ValueError("it can't be refilled")
        self._slots[slot][2] += count

    def takings(self):
        return sum(coin * count for coin, count in self._coins.items())


def _change(cents, coins):
    """The fewest coins for every sum, one kind of coin after the other."""
    best = {0: []}
    for coin in sorted(coins, reverse=True):
        now = {}
        for total, some in best.items():
            for more in range(min(coins[coin], (cents - total) // coin) + 1):
                reached = total + more * coin
                if reached not in now or len(some) + more < len(now[reached]):
                    now[reached] = some + [coin] * more
        best = now
    return best.get(cents)
END_OF_FILE
cat > /app/machines/heating.py <<'END_OF_FILE'
class Heating:
    def __init__(self, plan, low=7.0, swing=0.5):
        self._steps = sorted((day * 1440 + minute, degrees) for day, some in plan.items() for minute, degrees in some)
        if any(not 0 <= minute < 1440 for some in plan.values() for minute, _ in some) or set(plan) - set(range(7)):
            raise ValueError("no such time")
        self._low, self._swing = low, swing
        self._boost, self._away = None, None
        self._is_on, self._last = False, None

    def wanted(self, weekday, minute):
        if not self._steps:
            return self._low
        now = weekday * 1440 + minute
        before = [degrees for at, degrees in self._steps if at <= now]
        return before[-1] if before else self._steps[-1][1]

    def boost(self, degrees, now, seconds):
        if seconds <= 0:
            raise ValueError("a boost takes some time")
        self._boost = (degrees, now + seconds)

    def away(self, until):
        self._away = until

    def _target(self, now, weekday, minute):
        if self._away is not None and now < self._away:
            return self._low
        if self._boost and now < self._boost[1]:
            return self._boost[0]
        return self.wanted(weekday, minute)

    def update(self, now, weekday, minute, measured):
        target = self._target(now, weekday, minute)
        if measured is None:
            if self._last is None or now - self._last[0] >= 600:
                self._is_on = self._last is not None and self._last[1] < self._low < target
            return self._is_on
        self._last = (now, measured)
        if measured < self._low or measured < target - self._swing:
            self._is_on = True
        elif measured >= target + self._swing:
            self._is_on = False
        return self._is_on
END_OF_FILE
cat > /app/machines/alarmsystem.py <<'END_OF_FILE'
class AlarmSystem:
    def __init__(self, code, sensors, exit_time=30, entry_time=20):
        if set(sensors.values()) - {"door", "motion", "smoke"}:
            raise ValueError("there is no such kind of sensor")
        self._code, self._sensors = code, dict(sensors)
        self._times = {"leaving": exit_time, "entering": entry_time}
        self._open, self._wrong, self._stay = set(), 0, False
        self.state, self._since, self.log = "off", 0, []

    def _set(self, now, state):
        if state != self.state:
            self.state, self._since = state, now
            self.log.append((now, state))

    def at(self, now):
        if self.state in self._times and now >= self._since + self._times[self.state]:
            is_fine = self.state == "leaving" and not self._open
            self._set(self._since + self._times[self.state], "armed" if is_fine else "alarm")
        return self.state

    def _is_right(self, now, code):
        self._wrong = 0 if code == self._code else self._wrong + 1
        if self._wrong >= 3:
            self._wrong = 0
            self._set(now, "alarm")
        return code == self._code

    def arm(self, now, code, stay=False):
        self.at(now)
        if not self._is_right(now, code) or self.state != "off" or self._open:
            return False
        self._stay = stay
        self._set(now, "leaving")
        return True

    def disarm(self, now, code):
        self.at(now)
        if not self._is_right(now, code):
            return False
        self._set(now, "off")
        return True

    def _kind(self, sensor):
        if sensor not in self._sensors:
            raise ValueError(f"there is no sensor {sensor}")
        return self._sensors[sensor]

    def trigger(self, now, sensor):
        kind = self._kind(sensor)
        self.at(now)
        if kind == "door":
            self._open.add(sensor)
        if kind == "smoke":
            self._set(now, "alarm")
        elif self.state == "armed" and kind == "door":
            self._set(now, "entering")
        elif self.state == "armed" and not self._stay:
            self._set(now, "alarm")

    def close(self, now, door):
        if self._kind(door) != "door":
            raise ValueError(f"{door} is no door")
        self.at(now)
        self._open.discard(door)
END_OF_FILE
cat > /app/machines/washing.py <<'END_OF_FILE'
class Washer:
    def __init__(self, programs):
        self._programs = {name: list(phases) for name, phases in programs.items()}
        self._state, self._phases, self._at = "idle", [], 0
        self._begin = self._gone = self._lock_until = 0
        self._water = False

    def _go(self, now):
        """Brings everything to this moment. `_begin` is when the current phase began."""
        if self._state == "delayed" and now >= self._begin:
            self._state = "running"
            self._enter()
        while self._state == "running":
            name, seconds = self._phases[self._at]
            if now < self._begin + seconds:
                return
            if name in ("spin", "drain"):
                self._water = False
            self._begin += seconds
            self._at += 1
            if self._at == len(self._phases):
                self._state = self._after
            else:
                self._enter()

    def _enter(self):
        if self._phases[self._at][0] in ("wash", "rinse"):
            self._water = True

    def start(self, name, now, delay=0):
        self._go(now)
        if self._state not in ("idle", "done") or name not in self._programs or delay < 0:
            raise ValueError(f"{name} can't be started")
        self._phases, self._at, self._after = self._programs[name], 0, "done"
        self._state, self._begin, self._water = "delayed", now + delay, False
        self._go(now)

    def pause(self, now):
        self._go(now)
        if self._state != "running":
            raise ValueError("nothing runs")
        self._leave_phase(now)
        self._state = "paused"

    def _leave_phase(self, now):
        is_spin = self._phases[self._at][0] == "spin"
        self._gone = 0 if is_spin else now - self._begin
        self._lock_until = now + 60 if is_spin else now

    def resume(self, now):
        self._go(now)
        if self._state != "paused":
            raise ValueError("nothing is paused")
        self._state, self._begin = "running", now - self._gone

    def stop(self, now):
        self._go(now)
        if self._state in ("idle", "done"):
            raise ValueError("nothing runs")
        if self._state == "running":
            self._leave_phase(now)
        if self._water:
            self._phases, self._at, self._after = [("drain", 30)], 0, "idle"
            self._state, self._begin = "running", now
        else:
            self._state = "idle"

    def _is_locked(self, now):
        return self._state == "running" or now < self._lock_until

    def door(self, now):
        self._go(now)
        if self._is_locked(now):
            raise ValueError("the door is locked")
        if self._state != "paused":
            self._state = "idle"

    def status(self, now):
        self._go(now)
        phase, left = None, 0
        if self._state in ("running", "paused"):
            phase = self._phases[self._at][0]
            gone = now - self._begin if self._state == "running" else self._gone
            left = sum(seconds for _, seconds in self._phases[self._at:]) - gone
        elif self._state == "delayed":
            left = self._begin - now + sum(seconds for _, seconds in self._phases)
        return {"state": self._state, "phase": phase, "left": left, "locked": self._is_locked(now)}
END_OF_FILE
