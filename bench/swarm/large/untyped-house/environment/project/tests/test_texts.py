import pytest

from workshop.texts import *


def test_texts():
    assert tags_of("#a-b_1 (#Über) x#no ##no &#39; http://x/#no #1 # #_x #z.") == ["a-b_1", "z", "über"] and tags_of("") == []
    assert title_of("") == title_of(" \n\n") == "(empty)" and title_of("#tag first") == "#tag first" and title_of("x" * 60) == "x" * 60 and title_of("x" * 61) == "x" * 59 + "…" and title_of("####### a") == "####### a" and title_of("##\n###### b ") == "b"
    assert rename_tag("#Work #work-old x#work #WORK, #work", "work", "job") == "#job #work-old x#work #job, #job"
    assert links_of("[[12]] [[3]] [[12]] [4] [[x]] [[ 5]]") == [12, 3] and links_of("") == []
