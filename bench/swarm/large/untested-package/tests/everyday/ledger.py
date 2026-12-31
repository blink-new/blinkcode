class Ledger:
    def __init__(self):
        self._entries = []
        self._reversed = set()

    def post(self, day, lines, note=""):
        lines = [(account, cents) for account, cents in lines]
        if len(lines) < 2 or sum(cents for _, cents in lines) or not all(cents for _, cents in lines):
            raise ValueError("the entry doesn't balance")
        self._entries.append((day, lines, note))
        return len(self._entries)

    def balance(self, account, until=None):
        return sum(
            self._of(lines, account) for day, lines, _ in self._entries if until is None or day <= until
        )

    def trial(self, until=None):
        totals = {}
        for day, lines, _ in self._entries:
            if until is None or day <= until:
                for account, cents in lines:
                    totals[account] = totals.get(account, 0) + cents
        return {account: totals[account] for account in sorted(totals) if totals[account]}

    def reverse(self, number, day):
        if not 1 <= number <= len(self._entries) or number in self._reversed:
            raise ValueError(f"entry {number} can't be reversed")
        _, lines, note = self._entries[number - 1]
        self._reversed.add(number)
        return self.post(day, [(account, -cents) for account, cents in lines], note)

    def statement(self, account):
        rows, balance = [], 0
        entries = [(day, number, lines) for number, (day, lines, _) in enumerate(self._entries, 1)]
        for day, number, lines in sorted(entries, key=lambda entry: entry[:2]):
            cents = self._of(lines, account)
            if cents:
                balance += cents
                rows.append((day, number, cents, balance))
        return rows

    @staticmethod
    def _of(lines, account):
        return sum(cents for name, cents in lines if name == account or name.startswith(account + ":"))
