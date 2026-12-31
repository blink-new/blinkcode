# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from records.article import *


def test_hidden():
    import dataclasses
    one, two = Article("seven", "b", 5), Article(title="three", author="a", words=9, draft=False, tags=["x"])
    assert dataclasses.is_dataclass(Article) and [about.name for about in dataclasses.fields(Article)] == ["title", "author", "words", "draft", "tags"]
    one.tags.append("y")
    assert Article("seven", "b", 5).tags == [] and one != Article("seven", "b", 5)
    assert two.to_dict() == {"title": "three", "author": "a", "words": 9, "draft": False, "tags": ["x"]} and Article.from_dict(two.to_dict()) == two
    copied = two.to_dict()
    copied["tags"].append("z")
    assert two.tags == ["x"] and Article.from_dict({"title": "three", "author": "a", "words": 0}).draft is True
    given = ["p"]
    three = Article("three", "a", 1, tags=given)
    given.append("q")
    assert three.tags == ["p"]
    changed = with_draft(one, False)
    assert changed.draft is False and one.draft is True and changed is not one and with_draft(one).draft is True
    changed.tags.append("w")
    assert one.tags == ["y"]
    for bad in [("seven", "b", "5"), ("seven", 5, 5), ("seven", "b", True), ("seven", "b", 5, 1), ("seven", "b", 5, True, ("x",)), (None, "b", 5)]:
        with pytest.raises(TypeError):
            Article(*bad)
    with pytest.raises(ValueError):
        Article("seven", "b", -1)
    with pytest.raises(TypeError):
        Article.from_dict({"title": "seven"})
    with pytest.raises(ValueError, match="unknown: aa, zz"):
        Article.from_dict({**two.to_dict(), "zz": 1, "aa": 2})
    assert total_words([one, two, three]) == 15 and total_words([]) == 0
    same = Article("seven", "a", 9)
    found = by_author([one, three, two, same])
    assert list(found) == ["a", "b"] and found["b"] == [one] and found["a"] == sorted([two, same], key=lambda item: item.title) + [three] and by_author([]) == {}
