import unittest

from qemu import check_errors


class SerialErrors(unittest.TestCase):
    def test_error_after_success(self):
        for mode in ("arm", "normal"):
            for error in ("PANIC", "FAULT ESR=0x96000007", "EXCEPTION vector=14", "!"):
                with self.subTest(mode=mode, error=error), self.assertRaises(ValueError):
                    check_errors("FIFO 40 OK\n" + error, mode)

    def test_only_one_expected_failure(self):
        for mode, marker in (("arm-fault", "FAULT"), ("arm-page", "FAULT"),
                             ("panic", "PANIC"), ("page", "EXCEPTION")):
            check_errors(marker, mode)
            with self.assertRaises(ValueError):
                check_errors(marker + "\n" + marker, mode)
            with self.assertRaises(ValueError):
                check_errors(marker + "\n!", mode)
