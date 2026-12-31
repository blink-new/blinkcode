# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from shop.search import *


def test_hidden():
    titles = ["Tasse Café crème", "café cup", "Cafeteria tray", "Lamp", "Decafé", "Éclair Cafe"]
    search = Search(titles)
    assert search.find("cafe")[0] == ["café cup", "Cafeteria tray", "Éclair Cafe", "Tasse Café crème"] and search.find("CAFÉ cr")[0] == ["Tasse Café crème"] and search.find("eclair, cafe!")[0] == ["Éclair Cafe"]
    assert search.find("nothing") == ([], 1) and len(search.find("")[0]) == 6
    many = Search([f"cup {n:02}" for n in range(25)])
    pages = [many.find("cup", page) for page in (1, 2, 3, 4)]
    assert [count for _, count in pages] == [3] * 4 and [len(hits) for hits, _ in pages] == [10, 10, 5, 0] and sum((hits for hits, _ in pages), []) == [f"cup {n:02}" for n in range(25)]
    assert many.find("cup", size=25)[1] == 1 and many.find("cup", size=24)[1] == 2
    with pytest.raises(ValueError):
        many.find("cup", 0)
