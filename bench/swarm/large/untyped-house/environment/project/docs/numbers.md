# `workshop.numbers`

`write_uint(number)` writes a whole number that isn't negative in LEB128: seven bits in each byte, the lowest first, the top bit set on all but the last. `read_uint(data, at=0)` gives `(number, next place)`; an end in the middle is an error, and so are needless zero bytes at the end of a number. `write_int` and `read_int` do it for all whole numbers with zigzag: 0, -1, 1, -2 become 0, 1, 2, 3. `pack_list(numbers)` writes a sorted list of whole numbers as its length and then the first number (as `write_int`) and the distances (as `write_uint`); an unsorted one is an error. `unpack_list(data)` reads it; bytes that are left over are an error.

Data are `bytes`. Reading gives the number and the place after it. Numbers to pack can be anything that can be gone through once.
