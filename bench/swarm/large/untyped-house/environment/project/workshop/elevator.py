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
