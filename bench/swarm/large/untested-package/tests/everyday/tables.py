def render(rows, header=None, align=None):
    table = [["" if cell is None else str(cell) for cell in row] for row in rows]
    if header is not None:
        table.insert(0, [str(name) for name in header])
    if not table:
        return ""
    count = max(map(len, table))
    table = [row + [""] * (count - len(row)) for row in table]
    align = (align or "").ljust(count, "l")
    if set(align) - set("lrc"):
        raise ValueError(f"unknown alignment in {align!r}")
    widths = [max(len(row[at]) for row in table) for at in range(count)]
    if header is not None:
        table.insert(1, ["-" * width for width in widths])

    def cell(text, width, how):
        if how == "r":
            return text.rjust(width)
        if how == "c":
            left = (width - len(text)) // 2
            return (" " * left + text).ljust(width)
        return text.ljust(width)

    return "\n".join(
        "  ".join(cell(*parts) for parts in zip(row, widths, align)).rstrip() for row in table
    )
