import unittest

from unittest.mock import Mock

from qemu import CHECKS, check_errors, validate, wait_for_boot


def normal():
    return ("ARM64 entry OK\nEL1 OK\nMMU OK\nTimer idle OK\n" +
            "CLOCK source=cntpct hz=62500000 bits=56 origin=42 max_ns=576460752303423472 masked_ns=16 irq_delta=0\n"
            "Immediate handoff OK switches=1026 elapsed_ns=12345\n"
            "PROGRESS ns=500000000 irqs=50 control_ms=500\n"
            "Reclaim 32 OK before=0 after=0\nIPC 1024 OK sender=94 receiver=96\n" +
            "\n".join(CHECKS) + "\nDEMO\nEE" + "S"*40 +
            "F.a1b2Task return OK\nPreempt OK\na3b4.\nREAPED count=3\n"
            "STATS ticks=10 switches=9 wakes=7 idles=2 sender=2 receiver=2\nFIFO 40 OK\n")


class SerialErrors(unittest.TestCase):
    def test_clock_and_stress_records(self):
        for old, new in (("CLOCK", "missing"), ("masked_ns=16", "masked_ns=0"),
                         ("irq_delta=0", "irq_delta=01"), ("hz=62500000", "hz=0"),
                         ("control_ms=500", "control_ms=501"), ("bits=56", "bits=99"),
                         ("after=0", "after=0123"), ("IPC 1024 OK", "IPC 1024 OKAY")):
            with self.subTest(old=old):
                self.assertTrue(validate(normal().replace(old, new), "arm"))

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

    def test_normal_markers(self):
        trace = normal()
        self.assertIsNone(validate(trace + "default settings\n", "arm"))
        for marker in (*CHECKS, "STATS", "Timer idle OK", "Preempt OK", "FIFO 40 OK", "S"*40):
            with self.subTest(marker=marker):
                self.assertTrue(validate(trace.replace(marker, ""), "arm"))
        for marker in ("FAIL", "FAILED", "PANIC", "EXCEPTION", "FAULT", "!"):
            with self.assertRaises(ValueError):
                validate(trace + marker, "arm")

    def test_fault_boot(self):
        trace = "ARM64 entry OK\nEL1 OK\nFAULT ESR=0xf200002a ELR=0x40081000 FAR=0x0\n"
        self.assertIsNone(validate(trace, "arm-fault"))
        self.assertTrue(validate(trace, "arm-page"))
        self.assertTrue(validate(trace.replace("EL1 OK", ""), "arm-fault"))
        with self.assertRaises(ValueError):
            validate(trace + "PANIC\n", "arm-fault")
        pc = "Rust entry OK\nEXCEPTION vector=6 ip=0x00101542 error=0x0\n"
        self.assertIsNone(validate(pc, "fault"))
        self.assertTrue(validate(pc, "page"))

    def test_exit_timeout_and_late_fault(self):
        vm, log = Mock(), Mock()
        vm.poll.return_value = 0
        log.read_text.return_value = normal()
        with self.assertRaisesRegex(ValueError, "premature"):
            wait_for_boot(vm, log, "arm")
        vm.poll.return_value = None
        log.read_text.return_value = ""
        with self.assertRaisesRegex(ValueError, "timeout"):
            wait_for_boot(vm, log, "arm", timeout=0)
        log.read_text.side_effect = [normal(), normal() + "FAULT ESR=0x1\n"]
        with self.assertRaisesRegex(ValueError, "FAULT"):
            wait_for_boot(vm, log, "arm")
