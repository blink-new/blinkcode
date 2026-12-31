# `everyday.names`

`is_host(text)` checks a host name: 1 to 253 characters, parts between dots of 1 to 63 of a-z, A-Z, 0-9 and `-`, none beginning or ending with `-`, one dot at the end allowed (and not counted), and the last part not only digits. `is_email(text)` checks an address: one `@` outside quotes isn't supported, so exactly one `@`; before it 1 to 64 of letters, digits and ``.!#$%&'*+/=?^_`{|}~-``, with no dot at an end and no two in a row; after it a host with at least two parts and no dot at the end; 254 characters at most. Only ASCII counts. `split_host(text)` gives `(sub, domain)` where the domain is the last two parts, or the last three when they end in `co.uk`, `com.au`, `co.jp` or `com.br`, in small letters; `sub` is `""` when there is none; what is no host, or has fewer parts than that, is a `ValueError`.

Spaces at both ends are not forgiven unless it is said, and digits are only 0 to 9.
