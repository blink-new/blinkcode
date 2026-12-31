#!/bin/sh
# benchmark data, not for training, canary 7c1e0b52-4a0e-4c39-9d0a-6a8e2f5d9b11
cat > /app/tests/test_slugs.py <<'END_OF_FILE'
import pytest

from everyday.slugs import *


def test_slugs():
    assert slugify("  Crème brûlée -- à la carte! ") == "creme-brulee-a-la-carte"
    assert slugify("Straße & Smørrebrød Æther") == "strasse-smorrebrod-aether"
    assert slugify("one two three", 9) == "one-two"
    assert slugify("one two three", 7) == "one-two"
    assert slugify("one two three", 6) == "one"
    assert slugify("incomprehensible", 5) == "incom"
    assert slugify("!!!") == "n-a" and slugify("") == "n-a"
    assert unique_slug("A b", {"a-b", "a-b-2", "a-b-4"}) == "a-b-3"
    assert unique_slug("new", set()) == "new"
END_OF_FILE
cat > /app/tests/test_wrapping.py <<'END_OF_FILE'
import pytest

from everyday.wrapping import *


def test_wrapping():
    assert wrap("a\n b\t c", 3) == ["a b", "c"]
    assert wrap("abcdefgh ij k", 3) == ["abc", "def", "gh", "ij", "k"]
    assert wrap("abcdefg h", 3) == ["abc", "def", "g h"]
    assert wrap("abc def", 3) == ["abc", "def"]
    assert wrap("  ", 5) == []
    assert wrap("x abcdef", 3) == ["x", "abc", "def"]
    with pytest.raises(ValueError):
        wrap("a", 0)
    assert justify("aa bb cc dd", 9) == ["aa  bb cc", "dd"]
    assert justify("this is an example of text", 10) == ["this is an", "example of", "text"]
    assert justify("a b c dddddd", 8) == ["a   b  c", "dddddd"]
    assert justify("longword a", 8) == ["longword", "a"]
    assert justify("", 4) == []
END_OF_FILE
cat > /app/tests/test_distance.py <<'END_OF_FILE'
import pytest

from everyday.distance import *


def test_distance():
    assert distance("", "abc") == 3 and distance("abc", "") == 3 and distance("", "") == 0
    assert distance("ab", "ba") == 1
    assert distance("ca", "abc") == 3
    assert distance("teh", "the") == 1
    assert distance("a cat", "an abct") == 4
    assert closest("STATSU", ["stash", "status", "start"]) == ["status", "stash"]
    assert closest("ab", ["abc", "ab", "b", "abcd", "xyzzy"]) == ["ab", "abc", "b", "abcd"]
    assert closest("ab", ["cd"], most=1) == []
    import time
    begin = time.perf_counter()
    closest("configuration", [f"configurat{n}" for n in range(5000)])
    assert time.perf_counter() - begin < 5
END_OF_FILE
cat > /app/tests/test_roman.py <<'END_OF_FILE'
import pytest

from everyday.roman import *


def test_roman():
    assert to_roman(1994) == "MCMXCIV" and to_roman(3999) == "MMMCMXCIX" and to_roman(444) == "CDXLIV"
    assert all(from_roman(to_roman(n)) == n for n in range(1, 4000))
    assert from_roman("mcmxciv") == 1994
    for bad in ["IIII", "VX", "IC", "IXI", "", " X", "X ", "MMMM", "ABC", "VV", "IVI", "XCX"]:
        with pytest.raises(ValueError):
            from_roman(bad)
    for bad in [0, 4000, -1, 1.0, True, "5"]:
        with pytest.raises(ValueError):
            to_roman(bad)
END_OF_FILE
cat > /app/tests/test_tables.py <<'END_OF_FILE'
import pytest

from everyday.tables import *


def test_tables():
    assert render([["a", 1], ["bb", 22]], ["n", "count"], "lr") == "n   count\n--  -----\na       1\nbb     22"
    assert render([[None, "x"], ["y"]]) == "   x\ny"
    assert render([["ab"], ["abcde"]], align="c") == " ab\nabcde"
    assert render([["a", "b"], ["ccc", "d"]], align="cc") == " a   b\nccc  d"
    assert render([]) == ""
    assert render([], ["one", "two"]) == "one  two\n---  ---"
    assert render([[1, 2, 3]], ["a"]) == "a\n-  -  -\n1  2  3"
    assert render([[0, False]]) == "0  False"
    with pytest.raises(ValueError):
        render([["a"]], align="x")
END_OF_FILE
cat > /app/tests/test_cards.py <<'END_OF_FILE'
import pytest

from everyday.cards import *


def test_cards():
    assert not is_card("4111 1111 1111 1112") and not is_card("") and not is_card("4111  1111 1111 1111")
    assert not is_card("4111 1111-1111 1111") and not is_card(" 4111111111111111") and is_card("4111-1111-1111-1111")
    assert not is_card("0") and not is_card("00000000000") and is_card("000000000000")
    assert not is_card("\u0664111111111111111")
    assert [brand(n) for n in ["4222222222222", "5555555555554444", "2223003122003222", "6011111111111117", "3530111333300000", "4111111111111112"]] == ["visa", "mastercard", "mastercard", "discover", None, None]
    assert mask("4111 1111 1111 1111") == "**** **** **** 1111" and mask("378282246310005") == "***********0005"
    with pytest.raises(ValueError):
        mask("1234")
END_OF_FILE
cat > /app/tests/test_books.py <<'END_OF_FILE'
import pytest

from everyday.books import *


def test_books():
    assert is_isbn("0-8044-2957-X") and is_isbn("080442957x") and not is_isbn("0-8044-2957-0")
    assert not is_isbn("978-3-16-148410-1") and not is_isbn("978--3161484100") and not is_isbn("X804429570")
    assert not is_isbn("9773161484103") and not is_isbn("") and not is_isbn("0-306-40615-2 ")
    assert to_isbn10("978-0-306-40615-7") == "0306406152" and to_isbn10("978 0 8044 2957 3") == "080442957X"
    assert to_isbn10("0-8044-2957-x") == "080442957X" and to_isbn13("978-3-16-148410-0") == "9783161484100"
    for bad in ["979-10-90636-07-1", "123"]:
        with pytest.raises(ValueError):
            to_isbn10(bad)
    assert to_isbn13("979-10-90636-07-1") == "9791090636071"
    with pytest.raises(ValueError):
        to_isbn13("0306406153")
END_OF_FILE
cat > /app/tests/test_accounts.py <<'END_OF_FILE'
import pytest

from everyday.accounts import *


def test_accounts():
    assert is_iban("GB82 WEST 1234 5698 7654 32") and is_iban("no9386011117947") and is_iban("BE68539007547034")
    assert not is_iban("DE89370400440532013001") and not is_iban("DE8937040044053201300") and not is_iban("GB82  WEST12345698765432")
    assert not is_iban("") and not is_iban("DE") and not is_iban("8937040044053201300DE") and not is_iban("GB82-WEST-1234-5698-7654-32")
    assert format_iban("NO9386011117947") == "NO93 8601 1117 947"
    assert make_iban("de", "3704 0044 0532 0130 00") == "DE89370400440532013000"
    assert make_iban("GB", "WEST12345698765432") == "GB82WEST12345698765432" and make_iban("BE", "539007547034") == "BE68539007547034"
    for call in [lambda: format_iban("x"), lambda: make_iban("DE", "123")]:
        with pytest.raises(ValueError):
            call()
END_OF_FILE
cat > /app/tests/test_addresses.py <<'END_OF_FILE'
import pytest

from everyday.addresses import *


def test_addresses():
    assert parse_ipv4("255.255.255.255") == 2**32 - 1 and format_ipv4(3232235521) == "192.168.0.1"
    for bad in ["1.2.3", "1.2.3.4.5", "01.2.3.4", "256.1.1.1", "1.2.3.", "a.b.c.d", " 1.2.3.4", "1.2.3.-4", ""]:
        with pytest.raises(ValueError):
            parse_ipv4(bad)
    with pytest.raises(ValueError):
        format_ipv4(2**32)
    assert not in_network("11.0.0.0", "10.0.0.0/8") and in_network("8.8.8.8", "0.0.0.0/0") and in_network("1.2.3.4", "1.2.3.4") and not in_network("1.2.3.5", "1.2.3.4/32")
    for bad in ["10.0.0.1/8", "10.0.0.0/33", "10.0.0.0/", "10.0.0.0/08"]:
        with pytest.raises(ValueError):
            in_network("1.1.1.1", bad)
    assert merge(["10.0.0.0/25", "10.0.0.128/25", "10.0.1.0/24", "10.0.0.7"]) == ["10.0.0.0/23"]
    assert merge(["10.0.1.0/24", "10.0.2.0/24"]) == ["10.0.1.0/24", "10.0.2.0/24"]
    assert merge([]) == [] and merge(["1.1.1.1", "1.1.1.1/32"]) == ["1.1.1.1/32"] and merge(["0.0.0.0/1", "128.0.0.0/1"]) == ["0.0.0.0/0"]
    assert merge(["9.0.0.0/8", "10.0.0.0/8", "11.0.0.0/8", "8.0.0.0/8"]) == ["8.0.0.0/6"]
END_OF_FILE
cat > /app/tests/test_passwords.py <<'END_OF_FILE'
import pytest

from everyday.passwords import *


def test_passwords():
    assert problems("") == ["short", "case", "digit"]
    assert problems("Xx7" + "é-ü." * 17) == ["long"]
    assert problems("Xx7" + "ab.." * 17) == []
    assert problems("Hello-annaX-77", name="Anna") == ["name"] and problems("Hello-ENILORAC-7a", name="caroline") == ["name"]
    assert problems("Hello-al-7788x", name="Al") == []
    assert problems("Hellooo-77xy") == [] and problems("Helloooo-77xy") == ["repeat"]
    assert problems("Kx-4321-qwerT") == ["run"] and problems("Kx-7-aBcD-pq") == ["run"] and problems("Kx-7890-pqVv") == [] and problems("Kx-6789-pqVv") == ["run"]
    assert problems("Kx-abc1234") == ["run"] and problems("Kxabc789zyx") == []
    assert problems("Winter2026!", forbidden=["winter2026!"]) == ["forbidden"]
    assert problems("aaaa") == ["short", "case", "digit", "repeat"]
END_OF_FILE
cat > /app/tests/test_names.py <<'END_OF_FILE'
import pytest

from everyday.names import *


def test_names():
    assert is_host("localhost") and is_host("a.b.") and is_host("xn--bcher-kva.example") and is_host("1a.2b") and is_host("a" * 63 + ".b")
    for bad in ["", ".", "a..b", "-a.b", "a-.b", "a" * 64, "1.2.3.4", "a_b.c", "é.com", "a.b..", "a b", ".a", "a\n", ".".join(["a" * 49] * 6)]:
        assert not is_host(bad), bad
    assert is_host(".".join(["a" * 49] * 5) + ".abc") and is_host(".".join(["a" * 49] * 5) + ".abc.")
    for good in ["x@y.co", "a+b!#$%&'*/=?^_`{|}~-@y-z.example.org", "1@2b.c3", "a" * 64 + "@b.cc"]:
        assert is_email(good), good
    for bad in ["a@b", "a@@b.cc", ".a@b.cc", "a.@b.cc", "a..b@c.dd", "a b@c.dd", "@b.cc", "a@", "a@b.cc.", "ü@b.cc", "a" * 65 + "@b.cc", "a@-b.cc", "a@b.123", "a@b.cc\n"]:
        assert not is_email(bad), bad
    assert split_host("A.B.Example.CO.uk.") == ("a.b", "example.co.uk") and split_host("example.com") == ("", "example.com") and split_host("shop.com.au") == ("", "shop.com.au")
    for bad in ["localhost", "co.uk", "a..b"]:
        with pytest.raises(ValueError):
            split_host(bad)
END_OF_FILE
cat > /app/tests/test_splitting.py <<'END_OF_FILE'
import pytest

from everyday.splitting import *


def test_splitting():
    assert split(-100, 3) == [-34, -33, -33] and split(2, 4) == [1, 1, 0, 0] and split(0, 2) == [0, 0] and split(7, 1) == [7]
    assert by_weight(100, [3, 3, 1]) == [43, 43, 14] and by_weight(5, [1, 0, 1]) == [3, 0, 2] and by_weight(-5, [1, 0, 1]) == [-3, 0, -2]
    assert by_weight(10, [1, 2, 3]) == [2, 3, 5] and by_weight(1, [1, 2, 3]) == [0, 0, 1] and by_weight(10**20 + 1, [1, 1]) == [5 * 10**19 + 1, 5 * 10**19]
    assert by_weight(1000, (weight for weight in [1, 1, 1])) == [334, 333, 333]
    for bad in [[], [0, 0], [1, -1], [3, -1]]:
        with pytest.raises(ValueError):
            by_weight(10, bad)
    with pytest.raises(ValueError):
        split(10, 0)
END_OF_FILE
cat > /app/tests/test_writing.py <<'END_OF_FILE'
import pytest

from everyday.writing import *


def test_writing():
    assert format_money(-5) == "-$0.05" and format_money(500, "CHF") == "CHF 5.00" and format_money(1234567, "JPY") == "¥1,234,567"
    assert format_money(-123450, "EUR", "de") == "-1.234,50\u00a0€" and format_money(123456789, "EUR", "fr") == "1\u202f234\u202f567,89\u00a0€" and format_money(1000, "JPY", "de") == "1.000\u00a0¥" and format_money(0, "GBP") == "£0.00"
    for bad in [("XYZ", "en"), ("USD", "xx")]:
        with pytest.raises(ValueError):
            format_money(1, *bad)
    for text, cents in {"1.234,50": 123450, "5 €": 500, "-3.5": -350, "(12.00)": -1200, "1,234": 123400, "1.234": 123400, "1,234,567.8": 123456780, "0,07": 7, " CHF 5 ": 500, "-$5": -500, "$-5": -500, "1234,5": 123450, "1234.56": 123456}.items():
        assert parse_money(text) == cents, text
    for bad in ["", "abc", "1,23,456", "1.2.3", "1,234,5", "--5", "(-5)", "5,", ".5", "1 234", "$", "1,2345", "5€5"]:
        with pytest.raises(ValueError):
            parse_money(bad)
END_OF_FILE
cat > /app/tests/test_loans.py <<'END_OF_FILE'
import pytest

from everyday.loans import *


def test_loans():
    from decimal import Decimal
    assert payment(20000000, "6", 360) == 119911 and payment(20000000, Decimal("6"), 360) == 119911 and payment(100, 0, 3) == 34
    rows = schedule(1000000, "12", 3)
    assert payment(1000000, "12", 3) == 340023
    assert [row["interest"] for row in rows] == [10000, 6700, 3367] and [row["left"] for row in rows] == [669977, 336654, 0] and rows[-1]["payment"] == 340021
    assert [row["payment"] for row in schedule(100, 0, 3)] == [34, 34, 32]
    early = schedule(5, 0, 4)
    assert [row["payment"] for row in early] == [2, 2, 1] and early[-1]["left"] == 0
    long = schedule(20000000, "6.25", 360)
    assert len(long) in (359, 360) and long[-1]["left"] == 0 and sum(row["principal"] for row in long) == 20000000 and all(row["payment"] == row["interest"] + row["principal"] for row in long)
    assert schedule(50, "12", 2)[0]["interest"] == 1
    for bad in [(0, 1, 1), (1, 1, 0), (1, -1, 1)]:
        with pytest.raises(ValueError):
            payment(*bad)
    with pytest.raises(TypeError):
        payment(100, 5.5, 12)
END_OF_FILE
cat > /app/tests/test_taxes.py <<'END_OF_FILE'
import pytest

from everyday.taxes import *


def test_taxes():
    usual = [(4000000, 40), (1000000, "12.5"), (2000000, 25)]
    assert income_tax(500000, usual) == 0 and income_tax(1000000, usual) == 0 and income_tax(1000004, usual) == 1 and income_tax(1000003, usual) == 0
    assert income_tax(5000000, usual) == 125000 + 500000 + 400000 and income_tax(0, []) == 0 and income_tax(100, []) == 0
    assert income_tax(5, [(0, 10)]) == 1 and income_tax(15, [(0, 10)]) == 2
    for bad in [(-1, usual), (5, [(0, 1), (0, 2)])]:
        with pytest.raises(ValueError):
            income_tax(*bad)
    assert sales_tax([199, 199, 199], "7.25") == (597, 43, 640) and sales_tax([-50], 5) == (-50, -3, -53) and sales_tax([], 5) == (0, 0, 0)
    assert sales_tax([1190], 19, included=True) == (1000, 190, 1190) and sales_tax([100, 1], 7, included=True) == (94, 7, 101) and sales_tax([10], "0") == (10, 0, 10)
    assert per_line([199, 199, 199], "7.25") == [15, 14, 14] and per_line([10, 10], 5) == [1, 0] and per_line([], 5) == [] and per_line([30, 45, 0], 10) == [3, 5, 0] and per_line([15, 15], 10) == [2, 1]
END_OF_FILE
cat > /app/tests/test_ledger.py <<'END_OF_FILE'
import pytest

from everyday.ledger import *


def test_ledger():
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
END_OF_FILE
cat > /app/tests/test_ini.py <<'END_OF_FILE'
import pytest

from everyday.ini import *


def test_ini():
    assert parse("A=1\n[S One]\nb : x=y\n; no\n# no\n\nc=\n") == {"": {"a": "1"}, "S One": {"b": "x=y", "c": ""}}
    assert parse("[a]\nx = one\n  two\n\tthree\n") == {"a": {"x": "one\ntwo\nthree"}}
    assert parse('[a]\nx = "  a \\"b\\" \\\\ \\n "\n') == {"a": {"x": '  a "b" \\ \n '}}
    assert parse("[a]\nx=1\n[b]\n[a]\ny=2") == {"a": {"x": "1", "y": "2"}, "b": {}}
    assert parse("") == {}
    assert parse("url: http://x/?a=b") == {"": {"url": "http://x/?a=b"}}
    for text, line in [("[a]\nx=1\nX=2", 3), ("[a\n", 1), ("[a]\n\nwhat\n", 3), ("=1", 1)]:
        with pytest.raises(ValueError, match=f"line {line}"):
            parse(text)
END_OF_FILE
cat > /app/tests/test_rows.py <<'END_OF_FILE'
import pytest

from everyday.rows import *


def test_rows():
    assert read_rows('a,"b,c"\r\n"x ""y""","1\n2"') == [["a", "b,c"], ['x "y"', "1\n2"]]
    assert read_rows("") == [] and read_rows("\n") == [[""]] and read_rows("a\n\nb") == [["a"], [""], ["b"]]
    assert read_rows("a,\n") == [["a", ""]] and read_rows("a,") == [["a", ""]]
    assert read_rows("a;b,c", ";") == [["a", "b,c"]]
    assert read_rows('""') == [[""]] and read_rows("a\rb") == [["a"], ["b"]]
    for text, line in [('a\n"b"c', 2), ('a\nb"c', 2), ('a\n\n"b\nc', 3), ('"a\nb"\n"c', 3)]:
        with pytest.raises(ValueError, match=f"line {line}"):
            read_rows(text)
    assert write_rows([["a,b", 'q"q', " x", None, "l\nl", 1.5]]) == '"a,b","q""q"," x",,"l\nl",1.5\n'
    rows = [["a", "", 'x"'], ["\n", " ", ","]]
    assert read_rows(write_rows(rows)) == rows
    assert write_rows([["a,b", "c;d"]], ";") == 'a,b;"c;d"\n'
END_OF_FILE
cat > /app/tests/test_durations.py <<'END_OF_FILE'
import pytest

from everyday.durations import *


def test_durations():
    assert parse_duration("2D4h") == 187200 and parse_duration("1.5 h") == 5400 and parse_duration("90") == 90
    assert parse_duration("250ms") == 0.25 and parse_duration("-1m 1.5s") == -61.5 and parse_duration("1w") == 604800
    assert parse_duration(" 1m2ms ") == pytest.approx(60.002)
    for bad in ["", "h", "1x", "1m 1h", "1h 1h", "1.5h 3m", "1h x", "1 2", "--1s", "-", "1h,2m", "1e3s"]:
        with pytest.raises(ValueError):
            parse_duration(bad)
    assert format_duration(0) == "0s" and format_duration(93603) == "1d 2h 3s" and format_duration(-61.5) == "-1m 1s 500ms"
    assert format_duration(0.0004) == "0s" and format_duration(59.9996) == "1m" and format_duration(1209600) == "14d"
    assert format_duration(0.0005) == "1ms"
END_OF_FILE
cat > /app/tests/test_versions.py <<'END_OF_FILE'
import pytest

from everyday.versions import *


def test_versions():
    assert parse_version("v1.0.0-rc.1+build.5") == (1, 0, 0, ("rc", 1), "build.5")
    for bad in ["1.2", "01.2.3", "1.2.3-", "1.2.3-01", "1.2.3+", "a.b.c", "1.2.3 ", ""]:
        with pytest.raises(ValueError):
            parse_version(bad)
    order = ["1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0"]
    assert all(compare(a, b) == -1 and compare(b, a) == 1 for a, b in zip(order, order[1:]))
    assert compare("1.0.0+a", "1.0.0+b") == 0
    for version, wanted, fits in [
        ("1.9.9", "^1.2.3", True), ("2.0.0", "^1.2.3", False), ("0.2.9", "^0.2.3", True), ("0.3.0", "^0.2.3", False),
        ("0.0.3", "^0.0.3", True), ("0.0.4", "^0.0.3", False), ("1.2.9", "~1.2.3", True), ("1.3.0", "~1.2.3", False),
        ("1.5.0", ">=1.2.0 <2.0.0", True), ("2.0.0", ">=1.2.0 <2.0.0", False), ("1.2.3", "1.2.3", True),
        ("1.3.0-beta", "^1.2.3", False), ("1.2.3-beta.2", ">=1.2.3-beta.1", True), ("1.2.4-beta", ">=1.2.3-beta.1", False),
        ("3.0.0", "*", True), ("3.0.0-a", "*", False), ("1.2.2", "^1.2.3", False), ("2.0.0-a", "^1.2.3 >=2.0.0-a", False),
    ]:
        assert satisfies(version, wanted) is fits, (version, wanted)
    with pytest.raises(ValueError):
        satisfies("1.0.0", "")
END_OF_FILE
cat > /app/tests/test_queries.py <<'END_OF_FILE'
import pytest

from everyday.queries import *


def test_queries():
    assert parse_query("a=1&a=2&&c&d=") == {"a": "2", "c": "", "d": ""}
    assert parse_query("t[]=1&t[]=2&u[]=") == {"t": ["1", "2"], "u": [""]}
    assert parse_query("a[b]=1&a[c][d]=2") == {"a": {"b": "1", "c": {"d": "2"}}}
    assert parse_query("n=%C3%A9%2B%zz&x=%ff&y=a=b") == {"n": "é+%zz", "x": "\ufffd", "y": "a=b"}
    assert parse_query("") == {} and parse_query("?") == {}
    assert parse_query("a[b][]=1&a[b][]=2") == {"a": {"b": ["1", "2"]}}
    parse_query("a[1][2][3][4][5]=x")
    for bad in ["a[1][2][3][4][5][6]=x", "a=1&a[b]=2", "a[b]=1&a=2", "a[]=1&a[b]=2"]:
        with pytest.raises(ValueError):
            parse_query(bad)
    assert build_query({"a b": "é&", "n": None, "t": True, "l": [1, 2], "d": {"x y": {"z": 1}}}) == "a+b=%C3%A9%26&t=true&l[]=1&l[]=2&d[x+y][z]=1"
    data = {"q": "a/b?c", "l": ["", "~"], "d": {"k": "v"}}
    assert parse_query(build_query(data)) == data
END_OF_FILE
cat > /app/tests/test_workdays.py <<'END_OF_FILE'
import pytest

from everyday.workdays import *


def test_workdays():
    from datetime import date
    import time
    off = [date(2024, 5, 9), date(2024, 5, 9), date(2024, 5, 11), date(2024, 5, 20)]
    assert not is_workday(date(2024, 5, 4)) and is_workday(date(2024, 5, 9)) and not is_workday(date(2024, 5, 9), iter(off))
    assert add_workdays(date(2024, 5, 8), 1, iter(off)) == date(2024, 5, 10) and add_workdays(date(2024, 5, 8), 3, off) == date(2024, 5, 14)
    assert add_workdays(date(2024, 5, 4), 1) == date(2024, 5, 6) and add_workdays(date(2024, 5, 4), -1) == date(2024, 5, 3) and add_workdays(date(2024, 5, 6), -1) == date(2024, 5, 3)
    assert add_workdays(date(2024, 5, 4), 0) == date(2024, 5, 6) and add_workdays(date(2024, 5, 6), 0) == date(2024, 5, 6) and add_workdays(date(2024, 5, 18), 0, off) == date(2024, 5, 21)
    assert workdays_between(date(2024, 5, 6), date(2024, 5, 13), iter(off)) == 4 and workdays_between(date(2024, 5, 4), date(2024, 5, 6)) == 0
    assert workdays_between(date(2024, 5, 13), date(2024, 5, 6), off) == -4 and workdays_between(date(2024, 5, 6), date(2024, 5, 6)) == 0
    assert workdays_between(date(2024, 5, 9), date(2024, 5, 10), off) == 0 and workdays_between(date(2024, 5, 8), date(2024, 5, 9), off) == 1
    for start in range(1, 15):
        for size in range(0, 17):
            a = date(2024, 5, start)
            b = date.fromordinal(a.toordinal() + size)
            slow = sum(is_workday(date.fromordinal(n), off) for n in range(a.toordinal(), b.toordinal()))
            assert workdays_between(a, b, off) == slow
    begin = time.perf_counter()
    assert workdays_between(date(1950, 1, 1), date(2050, 1, 1)) == 26090
    assert time.perf_counter() - begin < 0.1
END_OF_FILE
cat > /app/tests/test_spans.py <<'END_OF_FILE'
import pytest

from everyday.spans import *


def test_spans():
    from datetime import date
    assert age(date(2000, 5, 5), date(2024, 5, 5)) == 24 and age(date(2000, 2, 29), date(2023, 2, 28)) == 22 and age(date(2000, 2, 29), date(2023, 3, 1)) == 23 and age(date(2000, 2, 29), date(2024, 2, 29)) == 24 and age(date(2024, 1, 1), date(2024, 1, 1)) == 0
    with pytest.raises(ValueError):
        age(date(2024, 1, 2), date(2024, 1, 1))
    assert add_months(date(2024, 3, 31), -1) == date(2024, 2, 29) and add_months(date(2024, 12, 15), 1) == date(2025, 1, 15) and add_months(date(2024, 1, 15), -13) == date(2022, 12, 15) and add_months(date(2024, 2, 29), 12) == date(2025, 2, 28)
    assert months_between(date(2024, 1, 31), date(2024, 2, 29)) == 1 and months_between(date(2024, 1, 31), date(2024, 2, 28)) == 0 and months_between(date(2023, 1, 31), date(2023, 2, 28)) == 1
    assert months_between(date(2024, 1, 15), date(2025, 1, 14)) == 11 and months_between(date(2025, 1, 15), date(2024, 1, 15)) == -12 and months_between(date(2024, 1, 15), date(2024, 1, 15)) == 0 and months_between(date(2024, 3, 1), date(2024, 2, 1)) == -1
    assert describe(date(2020, 1, 1), date(2021, 3, 4)) == "1 year, 2 months, 3 days" and describe(date(2020, 1, 1), date(2020, 1, 1)) == "0 days" and describe(date(2020, 1, 1), date(2022, 1, 2)) == "2 years, 1 day"
    assert describe(date(2024, 1, 31), date(2024, 3, 1)) == "1 month, 1 day" and describe(date(2024, 1, 31), date(2024, 3, 30)) == "1 month, 30 days"
    with pytest.raises(ValueError):
        describe(date(2024, 1, 2), date(2024, 1, 1))
END_OF_FILE
cat > /app/tests/test_sheets.py <<'END_OF_FILE'
import pytest

from everyday.sheets import *


def test_sheets():
    from datetime import date
    assert month_sheet(2021, 2) == "    February 2021\nMo Tu We Th Fr Sa Su\n 1  2  3  4  5  6  7\n 8  9 10 11 12 13 14\n15 16 17 18 19 20 21\n22 23 24 25 26 27 28"
    sunday = month_sheet(2024, 6, first=6).splitlines()
    assert sunday[0] == "      June 2024" and sunday[1] == "Su Mo Tu We Th Fr Sa" and sunday[2] == " " * 19 + "1" and sunday[3].startswith(" 2  3") and sunday[-1] == "30" and len(sunday) == 8
    assert month_sheet(2024, 9).splitlines()[0] == "   September 2024" and all(line == line.rstrip() for line in month_sheet(2024, 9).splitlines())
    assert week_number(date(2021, 1, 3)) == (2020, 53) and week_number(date(2024, 12, 30)) == (2025, 1) and week_number(date(2024, 5, 1)) == (2024, 18)
    assert week_days(2020, 53) == [date(2020, 12, 28 + at) for at in range(4)] + [date(2021, 1, at) for at in (1, 2, 3)]
    for bad in [(2021, 53), (2021, 0)]:
        with pytest.raises(ValueError):
            week_days(*bad)
    assert quarter(date(2024, 12, 31)) == (2024, 4) and quarter(date(2024, 9, 30), 10) == (2024, 4) and quarter(date(2024, 10, 1), 10) == (2025, 1) and quarter(date(2024, 4, 1), 4) == (2025, 1) and quarter(date(2024, 3, 31), 4) == (2024, 4)
END_OF_FILE
