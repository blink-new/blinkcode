def wrap(text, width):
    if width < 1:
        raise ValueError("width must be at least 1")
    lines, line = [], ""
    for word in text.split():
        if line and len(line) + 1 + len(word) <= width:
            line += " " + word
            continue
        if line:
            lines.append(line)
        while len(word) > width:
            lines.append(word[:width])
            word = word[width:]
        line = word
    if line:
        lines.append(line)
    return lines


def justify(text, width):
    lines = wrap(text, width)
    done = []
    for line in lines[:-1]:
        words = line.split()
        gaps = len(words) - 1
        if gaps:
            spaces = width - sum(map(len, words))
            each, more = divmod(spaces, gaps)
            line = "".join(
                word + " " * (each + (at < more)) for at, word in enumerate(words[:-1])
            ) + words[-1]
        done.append(line)
    return done + lines[-1:]
