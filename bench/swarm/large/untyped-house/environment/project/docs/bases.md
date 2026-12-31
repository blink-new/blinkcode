# `workshop.bases`

`encode58(data)` and `decode58(text)` use the alphabet of Bitcoin (`123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz`): the bytes are one large number, and every zero byte at the front is one `1`. `encode32(data)` writes Crockford's base 32 (`0123456789ABCDEFGHJKMNPQRSTVWXYZ`), five bits for each sign from the front, the last group filled with zero bits, without padding. `decode32(text)` reads it: small letters, `O` as 0, `I` and `L` as 1 and hyphens anywhere are forgiven; filled bits that aren't zero and lengths that can't be are errors.

Data are `bytes`, what is written in a base is a text.
