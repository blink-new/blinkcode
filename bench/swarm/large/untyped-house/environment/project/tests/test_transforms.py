import pytest

from workshop.transforms import *


def test_transforms():
    assert apply(rotate(-90, (1, 1)), [(2, 1), (1, 1)]) == [(1, 0), (1, 1)] and apply(rotate(450), [(1, 0)]) == [(0, 1)] and apply(rotate(180), [(1, 2)]) == [(-1, -2)]
    assert apply(chain(scale(2), move(1, 0)), [(1, 1)]) == [(3, 2)] and apply(chain(move(1, 0), scale(2, 3)), [(1, 1)]) == [(4, 3)]
    assert apply(chain(), [(7, 8)]) == [(7, 8)] and apply(rotate(45), [(1, 1)])[0] == pytest.approx((0, 2**0.5))
    one = chain(rotate(30), scale(2, 5), move(3, -4))
    assert apply(inverse(one), apply(one, [(6, 7)]))[0] == pytest.approx((6, 7)) and apply(chain(one, inverse(one)), [(6, 7)])[0] == pytest.approx((6, 7))
    with pytest.raises(ValueError):
        inverse(scale(1, 0))
    assert apply(parse("translate(10,20) scale(2)"), [(1, 1)]) == [(12, 22)] and apply(parse("scale(2)translate(10 , 20)"), [(1, 1)]) == [(22, 42)]
    assert apply(parse(" rotate(90 1 1), translate(5) "), [(1, 1)]) == [(1, 6)] and apply(parse("matrix(1 2 3 4 5 6)"), [(1, 1)]) == [(9, 12)]
    assert apply(parse(""), [(1, 2)]) == [(1, 2)] and apply(parse("scale(-.5,1e1)"), [(2, 2)]) == [(-1, 20)]
    for bad in ["skew(1)", "rotate(1 2)", "scale()", "matrix(1)", "translate(1,2", "translate(a)", "translate(1,,2)", "scale(2) x"]:
        with pytest.raises(ValueError):
            parse(bad)
