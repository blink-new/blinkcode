# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from money.ledger import *


def test_hidden():
    books = Ledger()
    books.post("2024-05-02", [("assets:bank", 500), ("income:sales", -400), ("income:tax", -100)])
    books.post("2024-05-01", iter([("assets:cash", 30), ("assets:bank", -30)]))
    books.post("2024-05-03", [("assets2", 7), ("income:sales", -7)])
    assert books.balance("assets") == 500 and books.balance("assets:bank") == 470 and books.balance("income") == -507 and books.balance("nothing") == 0
    assert books.balance("assets:bank", "2024-05-01") == -30 and books.balance("assets", until="2024-05-02") == 500
    assert list(books.trial().items()) == [("assets2", 7), ("assets:bank", 470), ("assets:cash", 30), ("income:sales", -407), ("income:tax", -100)]
    assert books.trial("2024-04-30") == {}
    assert books.statement("assets:bank") == [("2024-05-01", 2, -30, -30), ("2024-05-02", 1, 500, 470)] and books.statement("assets") == [("2024-05-02", 1, 500, 500)]
    for bad in [[("a", 5)], [("a", 5), ("b", -4)], [("a", 0), ("b", 0)], []]:
        with pytest.raises(ValueError):
            books.post("2024-05-04", bad)
    assert books.reverse(1, "2024-05-09") == 4 and books.balance("assets:bank") == -30 and "income:tax" not in books.trial()
    for bad in [1, 0, 9, -1]:
        with pytest.raises(ValueError):
            books.reverse(bad, "2024-05-10")
    assert books.reverse(4, "2024-05-10") == 5 and books.balance("income:tax") == -100
    assert books.post("2024-05-11", [("x", 1), ("y", -1)]) == 6
