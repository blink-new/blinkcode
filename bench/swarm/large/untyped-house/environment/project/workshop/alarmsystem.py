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
