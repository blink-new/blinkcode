def distance(a, b):
    before, last = None, list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        row = [i]
        for j, y in enumerate(b, 1):
            best = min(last[j] + 1, row[j - 1] + 1, last[j - 1] + (x != y))
            if i > 1 and j > 1 and x == b[j - 2] and a[i - 2] == y:
                best = min(best, before[j - 2] + 1)
            row.append(best)
        before, last = last, row
    return last[-1]


def closest(word, choices, most=2):
    word = word.lower()
    found = []
    for at, choice in enumerate(choices):
        if abs(len(choice) - len(word)) > most:
            continue
        far = distance(word, choice.lower())
        if far <= most:
            found.append((far, at, choice))
    return [choice for _, _, choice in sorted(found)]
