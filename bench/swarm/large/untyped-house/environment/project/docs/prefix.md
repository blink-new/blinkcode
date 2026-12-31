# `workshop.prefix`

Huffman codes. `lengths(counts)` takes a dict from symbol to how often it comes and gives a dict from symbol to the length of its code, in a way that the whole is as short as possible; a single symbol has length 1, and symbols that come 0 times are left out. `codes(lengths)` gives the canonical code of each as a text of 0 and 1: sorted by length and then by symbol, the first is all zeros, each next one is the one before plus 1, with zeros added when it is longer. Lengths that don't fit into one tree, or are below 1, are an error; a tree that isn't full is allowed. `encode(text)` gives `(lengths, bits)` with bits as a text of 0 and 1, `decode(lengths, bits)` the text; bits that end in the middle of a code or lead nowhere are an error.

A symbol is a text of one sign, a count and a length are whole numbers, and bits are a text of `0` and `1`. Counts and lengths are only read.
