def write_uint(number):
    if number < 0:
        raise ValueError("the number is negative")
    out = bytearray()
    while number > 127:
        out.append(number & 127 | 128)
        number >>= 7
    out.append(number)
    return bytes(out)


def read_uint(data, at=0):
    number, shift = 0, 0
    while True:
        if at >= len(data):
            raise ValueError("it ends in the middle")
        byte = data[at]
        at += 1
        number |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            if byte == 0 and shift > 7:
                raise ValueError("a needless byte")
            return number, at


def write_int(number):
    return write_uint(number * 2 if number >= 0 else -number * 2 - 1)


def read_int(data, at=0):
    number, at = read_uint(data, at)
    return (-(number + 1) // 2 if number % 2 else number // 2), at


def pack_list(numbers):
    numbers = list(numbers)
    out = write_uint(len(numbers))
    if numbers:
        out += write_int(numbers[0])
    for before, after in zip(numbers, numbers[1:]):
        out += write_uint(after - before)
    return out


def unpack_list(data):
    count, at = read_uint(data)
    numbers = []
    for index in range(count):
        step, at = read_uint(data, at) if index else read_int(data, at)
        numbers.append(step + (numbers[-1] if numbers else 0))
    if at != len(data):
        raise ValueError("something is left over")
    return numbers
