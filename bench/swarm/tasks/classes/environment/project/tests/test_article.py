import pytest

from records.article import *


def test_article():
    item = Article("seven", "s", 5)
    assert item.words == 5 and item.draft is True and item.tags == []
    assert Article.from_dict(item.to_dict()) == item
