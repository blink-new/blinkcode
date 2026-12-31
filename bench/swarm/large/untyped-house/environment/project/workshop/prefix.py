import heapq
from collections import Counter


def lengths(counts):
    heap = [(count, at, [symbol]) for at, (symbol, count) in enumerate(counts.items()) if count > 0]
    if len(heap) == 1:
        return {heap[0][2][0]: 1}
    found = {symbol: 0 for _, _, some in heap for symbol in some}
    heapq.heapify(heap)
    at = len(counts)
    while len(heap) > 1:
        one, two = heapq.heappop(heap), heapq.heappop(heap)
        together = one[2] + two[2]
        for symbol in together:
            found[symbol] += 1
        heapq.heappush(heap, (one[0] + two[0], at, together))
        at += 1
    return found


def codes(lengths):
    if any(length < 1 for length in lengths.values()):
        raise ValueError("a code can't be empty")
    made, code, before = {}, 0, 0
    for symbol, length in sorted(lengths.items(), key=lambda item: (item[1], item[0])):
        code <<= length - before
        before = length
        if code >> length:
            raise ValueError("the lengths don't fit into one tree")
        made[symbol] = f"{code:0{length}b}"
        code += 1
    return made


def encode(text):
    found = lengths(Counter(text))
    made = codes(found)
    return found, "".join(made[letter] for letter in text)


def decode(lengths, bits):
    known = {code: symbol for symbol, code in codes(lengths).items()}
    longest, out, code = max(lengths.values(), default=0), [], ""
    for bit in bits:
        code += bit
        if code in known:
            out.append(known[code])
            code = ""
        elif len(code) >= longest:
            raise ValueError("the bits lead nowhere")
    if code:
        raise ValueError("it ends in the middle")
    return "".join(out)
