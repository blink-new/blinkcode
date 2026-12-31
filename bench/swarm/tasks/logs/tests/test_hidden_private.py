# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
import pytest

from logtools.private import *


def test_hidden():
    assert clean('{"Password": "a b", "x": 1}') == '{"Password": "***", "x": 1}' and clean("API_KEY : abc, next") == "API_KEY : ***, next" and clean("token='x y'") == "token='***'" and clean("?token=abc&page=2") == "?token=***&page=2"
    assert clean("my_secret=1;b") == "my_secret=***;b" and clean("the secret garden") == "the secret garden" and clean("password: ") == "password: "
    assert clean("Authorization: Bearer abc.def-g ok") == "Authorization: Bearer *** ok" and clean('"Basic dXNlcg=="') == '"Basic ***"' and clean("Basic") == "Basic"
    assert clean("v1.2.3 1.2.3.4.5 256.1.1.1 1.2.3.4. 1.2.3.4:80") == "v1.2.3 1.2.3.4.5 256.1.1.1 <ip>. <ip>:80"
    assert clean("card 4111 1111 1111 1111, 4111-1111-1111-1112, 378282246310005 id 1234567890123456789") == "card <card>, 4111-1111-1111-1112, <card> id 1234567890123456789"
    assert clean("a.b+c@mail.example.org, x@y") == "<email>, x@y" and clean("") == ""
    data = {"user": "ann@example.com", "auth": {"apiToken": 5, "n": 7}, "list": ["1.2.3.4", None, ("x@y.zz", 1)], 5: True}
    kept = {"user": "ann@example.com", "auth": {"apiToken": 5, "n": 7}, "list": ["1.2.3.4", None, ("x@y.zz", 1)], 5: True}
    assert clean_dict(data) == {"user": "<email>", "auth": {"apiToken": "***", "n": 7}, "list": ["<ip>", None, ("<email>", 1)], 5: True} and data == kept
    assert clean_dict("1.2.3.4") == "<ip>" and clean_dict({"SECRETS": ["a"]}) == {"SECRETS": "***"}
