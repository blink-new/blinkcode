# `workshop.coupons`

`Coupons(coupons)` knows codes and who used them. A coupon is `("percent", 10)` or `("cents", 500)`. `discount(person, total, codes)` gives the cents that the codes take off, one after the other, and marks them as used by this person. `CouponError` when one is unknown, or used already; then none is marked.

A person and a code are texts, cents whole numbers. Coupons are only read, codes can be anything that can be gone through once.
