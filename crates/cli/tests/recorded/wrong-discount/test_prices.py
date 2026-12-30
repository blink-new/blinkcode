import unittest

from prices import discounted, order_total


class Prices(unittest.TestCase):
    def test_no_discount(self):
        self.assertEqual(order_total([(20, 2)]), 40)

    def test_ten_percent_off(self):
        self.assertEqual(discounted(200, 10), 180)

    def test_an_order_with_a_discount(self):
        self.assertEqual(order_total([(20, 2), (5.5, 1)], percent=20), 36.4)


if __name__ == "__main__":
    unittest.main()
