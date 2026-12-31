from collections import Counter
from itertools import product


def judge(secret, guess):
    if len(secret) != len(guess):
        raise ValueError("the lengths differ")
    right = sum(a == b for a, b in zip(secret, guess))
    return right, sum((Counter(secret) & Counter(guess)).values()) - right


def possible(colors, length, guesses):
    codes = ("".join(code) for code in product(sorted(colors), repeat=length))
    return [code for code in codes if all(judge(code, guess) == answer for guess, answer in guesses)]


def next_guess(colors, length, guesses):
    codes = possible(colors, length, guesses)
    if not codes:
        raise ValueError("no code fits")
    return min(codes, key=lambda guess: max(Counter(judge(code, guess) for code in codes).values()))


def play(colors, secret):
    if not set(secret) <= set(colors) or not secret:
        raise ValueError("the secret has other colors")
    size = len(secret)
    first, second = (sorted(colors) * 2)[:2] if len(colors) > 1 else (colors, colors)
    guess, guesses = first * (size // 2) + second * (size - size // 2), []
    while True:
        guesses.append((guess, judge(secret, guess)))
        if guess == secret:
            return [guess for guess, _ in guesses]
        guess = next_guess(colors, size, guesses)
