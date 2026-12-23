import io, os, sys, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np
from PIL import Image

import books


class Band(unittest.TestCase):
    def shot(self, number, height):
        """Page `number` as a viewer shows it, `height` tall."""
        page = Image.open(io.BytesIO(books.page(number)))
        return page.resize((books.W * height // books.H, height), Image.LANCZOS)

    def screen(self, *placed):
        canvas = Image.new("RGB", (1920, 1080), (30, 30, 34))
        for page, x, y in placed:
            canvas.paste(page, (x, y))
        # bench.shot keeps every fourth pixel.
        return np.asarray(canvas)[::4, ::4]

    def test_the_number_is_read_at_any_size_and_place(self):
        for number in (1, 2, 85, 170, 199, 200, 255):
            for height, x, y in ((1080, 580, 0), (700, 13, 200), (1040, 1100, 40)):
                with self.subTest(number=number, height=height):
                    self.assertEqual(books.read_band(self.screen((self.shot(number, height), x, y))), [number])

    def test_two_pages_are_read_from_left_to_right(self):
        shot = self.screen((self.shot(7, 1000), 100, 30), (self.shot(6, 1000), 820, 30))
        self.assertEqual(books.read_band(shot), [7, 6])

    def test_a_thumbnail_beside_the_page_is_left_out(self):
        shot = self.screen((self.shot(3, 150), 10, 465), (self.shot(9, 1000), 600, 40))
        self.assertEqual(books.read_band(shot), [9])

    def test_no_page_has_no_number(self):
        self.assertEqual(books.read_band(self.screen()), [])

    def test_two_pages_blended_have_no_number(self):
        a, b = (self.shot(n, 1080) for n in (0b10101010, 0b01010101))
        self.assertEqual(books.read_band(self.screen((Image.blend(a, b, 0.5), 580, 0))), [])


if __name__ == "__main__":
    unittest.main()
