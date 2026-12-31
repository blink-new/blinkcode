class Invoices:
    def __init__(self):
        self._lines = {}
        self._last = {}

    def create(self, day, lines):
        lines = list(lines)
        if not lines:
            raise ValueError("an invoice has at least one line")
        count = self._last.get(day.year, 0) + 1
        self._last[day.year] = count
        number = f"{day.year}-{count:05}"
        self._lines[number] = lines
        return number

    def listing(self, year):
        return [number for number in self._lines if number.startswith(f"{year}-")]

    def total(self, number):
        whole = 0
        for price, count, percent in self._lines[number]:
            net = price * count
            whole += net + (net * percent * 2 + 100) // 200
        return whole
