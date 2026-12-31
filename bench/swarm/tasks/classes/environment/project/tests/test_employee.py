import pytest

from records.employee import *


def test_employee():
    item = Employee("seven", "s", 5)
    assert item.salary == 5 and item.remote is False and item.skills == []
    assert Employee.from_dict(item.to_dict()) == item
