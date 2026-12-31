# `workshop.invoices`

`create(day, lines)` makes an invoice and gives its number, such as `2024-00001`. `listing(year)` gives the numbers of a year, `total(number)` the cents with tax.

A day is a `date`, a number of an invoice a text. A line is a tuple of three whole numbers: the price in cents, the count and the percent of the tax. Lines can be anything that can be gone through once.
