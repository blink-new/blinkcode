# `everyday.addresses`

`parse_ipv4(text)` gives the number of an address such as `192.168.0.1`: four numbers from 0 to 255 without needless zeros; anything else is a `ValueError`. `format_ipv4(number)` is the way back, with a `ValueError` for a number that is no address. `in_network(address, network)` tells whether an address lies in one such as `10.0.0.0/8`; its length is 0 to 32, also without needless zeros, and bits of the network behind it must be zero, or it is a `ValueError`; without `/` it means the one address. `merge(networks)` gives the smallest sorted list of networks that covers exactly the same addresses: those inside others are dropped, and two halves become one, again and again; each is written with its length, a single address with `/32`.

Spaces at both ends are not forgiven unless it is said, and digits are only 0 to 9.
